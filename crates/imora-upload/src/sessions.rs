use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, MutexGuard},
    time::{Duration, SystemTime},
};

use axum::{
    body::{Body, Bytes},
    http::StatusCode,
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use imora_core::{
    auth::AuthContext,
    error::{ApiError, ApiResult},
    http::validate::{self, Dto, Validator},
    state::AppState,
};
use imora_media as media;

use crate::{AssetMediaCreate, Uploaded, multer::UploadedFile};

/// a session nobody wrote to for this long is given up on.
const STALE_AFTER: Duration = Duration::from_secs(7 * 24 * 3600);

/// `POST /assets/uploads`: the fields of `POST /assets` as json, with the name, size and checksum of the file the
/// chunks will add up to.
pub struct SessionCreate {
    pub asset: AssetMediaCreate,
    pub filename: String,
    pub size: u64,
    pub checksum: String,
}

impl Dto for SessionCreate {
    fn validate(v: &mut Validator) -> Self {
        let asset = AssetMediaCreate::validate(v);
        let filename = v.string_min("filename", 1);
        let size = v.int_range("size", 1, 9_007_199_254_740_991).unwrap_or_default() as u64;
        let checksum = v.string_min("checksum", 1);
        Self { asset, filename, size, checksum }
    }
}

/// what this process knows about a session beyond its files: whether a request is writing to it, and the sha1 of
/// its bytes so far, so the last chunk does not rehash the whole file. a restart forgets it and the file is hashed.
#[derive(Default)]
struct Live {
    busy: bool,
    hash: Option<(u64, Sha1)>,
}

static LIVE: LazyLock<Mutex<HashMap<Uuid, Live>>> = LazyLock::new(Mutex::default);

fn live() -> MutexGuard<'static, HashMap<Uuid, Live>> {
    LIVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// one request's hold on a session. dropping it lets the next request in.
struct Claim(Uuid);

impl Claim {
    /// none while another request writes to the session.
    fn take(id: Uuid) -> Option<(Self, Option<(u64, Sha1)>)> {
        let mut live = live();
        let entry = live.entry(id).or_default();
        if entry.busy {
            return None;
        }
        entry.busy = true;
        Some((Self(id), entry.hash.take()))
    }

    fn keep(&self, offset: u64, hash: Option<Sha1>) {
        if let Some(entry) = live().get_mut(&self.0) {
            entry.hash = hash.map(|hash| (offset, hash));
        }
    }

    fn end(self) {
        live().remove(&self.0);
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Some(entry) = live().get_mut(&self.0) {
            entry.busy = false;
        }
    }
}

struct Session {
    dto: SessionCreate,
    part: PathBuf,
    meta: PathBuf,
}

impl Session {
    async fn discard(&self) {
        let _ = tokio::fs::remove_file(&self.part).await;
        let _ = tokio::fs::remove_file(&self.meta).await;
    }
}

/// kept apart from `upload`, whose folders only ever hold the files of assets.
fn directory(state: &AppState, user: Uuid) -> PathBuf {
    state.config.media_location.join("upload-sessions").join(user.to_string())
}

fn paths(directory: &Path, id: Uuid) -> (PathBuf, PathBuf) {
    (directory.join(format!("{id}.part")), directory.join(format!("{id}.json")))
}

async fn load(state: &AppState, user: Uuid, id: Uuid) -> ApiResult<Session> {
    let (part, meta) = paths(&directory(state, user), id);
    let text = match tokio::fs::read(&meta).await {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ApiError::not_found_message("Upload not found"));
        }
        Err(error) => return Err(ApiError::internal(error)),
    };
    let request: Value = serde_json::from_slice(&text).map_err(ApiError::internal)?;
    let dto = validate::parse::<SessionCreate>(Some(&request))?;
    Ok(Session { dto, part, meta })
}

async fn length(path: &Path) -> ApiResult<u64> {
    tokio::fs::metadata(path).await.map(|metadata| metadata.len()).map_err(ApiError::internal)
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|metadata| metadata.modified()).ok()
}

/// the sessions of one user, by id. stale ones are removed on the way.
async fn sessions(directory: &Path) -> Vec<(Uuid, Value)> {
    let Ok(mut entries) = tokio::fs::read_dir(directory).await else { return Vec::new() };
    let now = SystemTime::now();
    let mut found = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        let Some(id) = path
            .extension()
            .filter(|extension| *extension == "json")
            .and_then(|_| path.file_stem()?.to_str()?.parse::<Uuid>().ok())
        else {
            continue;
        };
        let (part, meta) = paths(directory, id);
        let last = modified(&part).max(modified(&meta));
        if last.is_none_or(|last| now.duration_since(last).unwrap_or_default() > STALE_AFTER) {
            if let Some((claim, _)) = Claim::take(id) {
                let _ = tokio::fs::remove_file(&part).await;
                let _ = tokio::fs::remove_file(&meta).await;
                claim.end();
            }
            continue;
        }
        if let Ok(request) = tokio::fs::read(&meta)
            .await
            .map_err(|_| ())
            .and_then(|text| serde_json::from_slice::<Value>(&text).map_err(|_| ()))
        {
            found.push((id, request));
        }
    }
    found
}

/// `POST /assets/uploads`. the file is already there: gallery's duplicate answer. a session of the same file is
/// resumed with the fields just sent, so a client needs nothing but the checksum to pick up where it stopped.
pub async fn create(state: &AppState, auth: &AuthContext, request: Option<Value>) -> ApiResult<(StatusCode, Value)> {
    crate::require_upload_access(auth)?;
    let dto = validate::parse::<SessionCreate>(request.as_ref())?;
    if !media::is_asset(&dto.filename) {
        tracing::error!("Unsupported file type {}", dto.filename);
        return Err(ApiError::bad_request(format!("Unsupported file type {}", dto.filename)));
    }
    if let Some(duplicate) = crate::duplicate_by_header(state, auth, Some(&dto.checksum)).await? {
        return Ok((StatusCode::OK, duplicate));
    }
    if auth.user.quota_size_in_bytes.is_some_and(|quota| quota < auth.user.quota_usage_in_bytes + dto.size as i64) {
        return Err(ApiError::bad_request("Quota has been exceeded!"));
    }

    let directory = directory(state, auth.user.id);
    tokio::fs::create_dir_all(&directory).await.map_err(ApiError::internal)?;
    let text = serde_json::to_vec(&request).map_err(ApiError::internal)?;
    let checksum = crate::from_checksum(&dto.checksum);
    let resumed = sessions(&directory).await.into_iter().find_map(|(id, request)| {
        let existing = validate::parse::<SessionCreate>(Some(&request)).ok()?;
        (existing.size == dto.size && crate::from_checksum(&existing.checksum) == checksum).then_some(id)
    });
    if let Some(id) = resumed {
        let (part, meta) = paths(&directory, id);
        tokio::fs::write(&meta, &text).await.map_err(ApiError::internal)?;
        let offset = length(&part).await?;
        return Ok((StatusCode::OK, json!({ "uploadId": id, "offset": offset })));
    }

    let id = Uuid::new_v4();
    let (part, meta) = paths(&directory, id);
    tokio::fs::File::create(&part).await.map_err(ApiError::internal)?;
    tokio::fs::write(&meta, &text).await.map_err(ApiError::internal)?;
    Ok((StatusCode::CREATED, json!({ "uploadId": id, "offset": 0 })))
}

/// `PATCH /assets/uploads/{id}`: the raw bytes that go at `offset`. a chunk is kept whole or not at all, so a
/// client resends the same chunk after a failure. the chunk that completes the file answers like `POST /assets`.
pub async fn append(
    state: &AppState,
    auth: &AuthContext,
    id: Uuid,
    offset: Option<u64>,
    body: Body,
) -> ApiResult<(StatusCode, Value)> {
    crate::require_upload_access(auth)?;
    let session = load(state, auth.user.id, id).await?;
    let Some(offset) = offset else {
        return Err(ApiError::bad_request("Upload-Offset must be a non-negative integer"));
    };
    let Some((claim, hash)) = Claim::take(id) else {
        let current = length(&session.part).await?;
        return Ok((StatusCode::CONFLICT, json!({ "offset": current })));
    };
    let current = length(&session.part).await?;
    if offset != current {
        claim.keep(current, hash.filter(|(at, _)| *at == current).map(|(_, hash)| hash));
        return Ok((StatusCode::CONFLICT, json!({ "offset": current })));
    }
    let mut hash = match hash {
        Some((at, hash)) if at == current => Some(hash),
        _ if current == 0 => Some(Sha1::new()),
        _ => None,
    };

    let written = write_chunk(&session.part, current, session.dto.size, &mut hash, body.into_data_stream()).await?;

    let offset = current + written;
    if offset < session.dto.size {
        claim.keep(offset, hash);
        return Ok((StatusCode::OK, json!({ "offset": offset })));
    }
    let result = finish(state, auth, session, hash).await;
    claim.end();
    result
}

/// appends a request body at `current`, all of it or none of it, and returns how many bytes it added.
async fn write_chunk<E: std::fmt::Display>(
    part: &Path,
    current: u64,
    size: u64,
    hash: &mut Option<Sha1>,
    mut stream: impl futures_util::Stream<Item = Result<Bytes, E>> + Unpin,
) -> ApiResult<u64> {
    let mut file = tokio::fs::OpenOptions::new().append(true).open(part).await.map_err(ApiError::internal)?;
    let mut written = 0u64;
    let mut failure = loop {
        match stream.next().await {
            Some(Ok(bytes)) => {
                if current + written + bytes.len() as u64 > size {
                    break Some(ApiError::bad_request("Upload exceeds its declared size"));
                }
                if let Err(error) = file.write_all(&bytes).await {
                    break Some(ApiError::internal(error));
                }
                if let Some(hash) = hash.as_mut() {
                    hash.update(&bytes);
                }
                written += bytes.len() as u64;
            }
            Some(Err(error)) => break Some(ApiError::internal(format!("Request aborted: {error}"))),
            None => break None,
        }
    };
    if failure.is_none()
        && let Err(error) = file.flush().await
    {
        failure = Some(ApiError::internal(error));
    }
    if let Some(error) = failure {
        let _ = file.set_len(current).await;
        // the hash took bytes the file no longer has.
        *hash = None;
        return Err(error);
    }
    Ok(written)
}

/// `DELETE /assets/uploads/{id}`.
pub async fn cancel(state: &AppState, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    crate::require_upload_access(auth)?;
    let session = load(state, auth.user.id, id).await?;
    let Some((claim, _)) = Claim::take(id) else {
        return Err(ApiError::new(StatusCode::CONFLICT, "Upload is being written to"));
    };
    session.discard().await;
    claim.end();
    Ok(())
}

async fn hash_file(path: &Path) -> ApiResult<[u8; 20]> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let mut file = std::fs::File::open(path)?;
        let mut hash = Sha1::new();
        let mut buffer = vec![0; 1 << 20];
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                return Ok::<_, std::io::Error>(hash.finalize().into());
            }
            hash.update(&buffer[..read]);
        }
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)
}

/// the file moves where `POST /assets` would have written it and becomes an asset the same way.
async fn finish(
    state: &AppState,
    auth: &AuthContext,
    session: Session,
    hash: Option<Sha1>,
) -> ApiResult<(StatusCode, Value)> {
    let checksum: [u8; 20] = match hash {
        Some(hash) => hash.finalize().into(),
        None => hash_file(&session.part).await?,
    };
    if crate::from_checksum(&session.dto.checksum) != checksum {
        session.discard().await;
        return Err(ApiError::bad_request("Upload does not match its checksum"));
    }

    let uuid = Uuid::new_v4().to_string();
    let extension = media::extension(&session.dto.filename);
    let path = crate::upload_folder(state, auth.user.id, &uuid).join(crate::sanitize(&format!("{uuid}{extension}")));
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(ApiError::internal)?;
    }
    // the sessions folder may sit on another mount than `upload`.
    if tokio::fs::rename(&session.part, &path).await.is_err() {
        tokio::fs::copy(&session.part, &path).await.map_err(ApiError::internal)?;
    }
    session.discard().await;

    let SessionCreate { asset, filename, size, .. } = session.dto;
    let file = UploadedFile { original_name: filename, path, size, checksum: Some(checksum) };
    let (created, response) = crate::upload_asset(state, auth, asset, Uploaded { file: &file, sidecar: None }).await?;
    Ok((if created { StatusCode::CREATED } else { StatusCode::OK }, response))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(chunks: &[&'static [u8]]) -> impl futures_util::Stream<Item = Result<Bytes, String>> + Unpin {
        futures_util::stream::iter(chunks.iter().map(|chunk| Ok(Bytes::from_static(chunk))).collect::<Vec<_>>())
    }

    #[tokio::test]
    async fn chunks_append_whole_or_not_at_all() {
        let directory = std::env::temp_dir().join(format!("imora-sessions-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let part = directory.join("upload.part");
        std::fs::write(&part, b"").unwrap();

        let mut hash = Some(Sha1::new());
        assert_eq!(write_chunk(&part, 0, 10, &mut hash, body(&[b"abc", b"de"])).await.unwrap(), 5);
        assert_eq!(std::fs::read(&part).unwrap(), b"abcde");

        let mut overflowing = hash.clone();
        let error = write_chunk(&part, 5, 10, &mut overflowing, body(&[b"fgh", b"ijk"])).await.unwrap_err();
        assert_eq!(error.message, "Upload exceeds its declared size");
        assert_eq!(std::fs::read(&part).unwrap(), b"abcde");
        assert!(overflowing.is_none());

        let aborted = futures_util::stream::iter(vec![Ok(Bytes::from_static(b"fg")), Err("reset".to_string())]);
        let mut dropped = hash.clone();
        assert!(write_chunk(&part, 5, 10, &mut dropped, aborted).await.is_err());
        assert_eq!(std::fs::read(&part).unwrap(), b"abcde");

        assert_eq!(write_chunk(&part, 5, 10, &mut hash, body(&[b"fghij"])).await.unwrap(), 5);
        let expected: [u8; 20] = Sha1::digest(b"abcdefghij").into();
        let actual: [u8; 20] = hash.unwrap().finalize().into();
        assert_eq!(actual, expected);
        assert_eq!(hash_file(&part).await.unwrap(), expected);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn claims_keep_a_session_to_one_writer() {
        let id = Uuid::new_v4();
        let (claim, hash) = Claim::take(id).expect("free");
        assert!(hash.is_none());
        assert!(Claim::take(id).is_none());
        claim.keep(3, Some(Sha1::new()));
        drop(claim);
        let (claim, hash) = Claim::take(id).expect("released");
        assert_eq!(hash.map(|(offset, _)| offset), Some(3));
        claim.end();
        assert!(!live().contains_key(&id));
    }
}
