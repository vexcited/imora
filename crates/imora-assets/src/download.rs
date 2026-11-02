//! gallery's downloads, `download.service.ts`: archives are planned by
//! `getDownloadInfo` and streamed as stored zips by `downloadArchive`.

use std::{collections::HashMap, path::Path};

use axum::body::Bytes;
use serde_json::{Value, json};
use tokio::{io::AsyncReadExt, sync::mpsc};
use uuid::Uuid;

use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    state::AppState,
};
use imora_media as media;

const GIB: i64 = 1024 * 1024 * 1024;

pub struct DownloadInfo {
    asset_ids: Option<Vec<Uuid>>,
    album_id: Option<Uuid>,
    user_id: Option<Uuid>,
    space_id: Option<Uuid>,
    archive_size: Option<i64>,
}

impl Dto for DownloadInfo {
    fn validate(v: &mut Validator) -> Self {
        Self {
            asset_ids: v.uuid_list("assetIds", true),
            album_id: v.optional_uuid("albumId"),
            user_id: v.optional_uuid("userId"),
            space_id: v.optional_uuid("spaceId"),
            archive_size: v.optional_int_min("archiveSize", 1),
        }
    }
}

pub struct DownloadArchive {
    pub asset_ids: Vec<Uuid>,
    pub edited: Option<bool>,
    pub archive_name: Option<String>,
}

impl Dto for DownloadArchive {
    fn validate(v: &mut Validator) -> Self {
        Self {
            asset_ids: v.split_uuid_list("assetIds").unwrap_or_default(),
            edited: v.preprocessed_bool("edited"),
            archive_name: v.optional_string("archiveName"),
        }
    }
}

struct Row {
    id: Uuid,
    live_photo_video_id: Option<Uuid>,
    size: i64,
    original_path: String,
}

const BUILDER: &str =
    r#"select "asset"."id", "asset"."livePhotoVideoId", "asset_exif"."fileSizeInByte"::text as "size""#;
const FROM: &str = r#" from "asset" inner join "asset_exif" on "assetId" = "id""#;

async fn rows(db: &mut imora_core::db::Db, sql: Sql) -> ApiResult<Vec<Row>> {
    Ok(sql
        .text_rows(db)
        .await?
        .into_iter()
        .filter_map(|row| {
            let mut columns = row.into_iter();
            Some(Row {
                id: columns.next().flatten()?.parse().ok()?,
                live_photo_video_id: columns.next().flatten().and_then(|id| id.parse().ok()),
                size: columns.next().flatten().and_then(|s| s.parse().ok()).unwrap_or(0),
                original_path: columns.next().flatten().unwrap_or_default(),
            })
        })
        .collect())
}

/// the spaces an album reads contributions from for this caller, `getAlbumSpaceIds`.
async fn album_has_spaces(db: &mut imora_core::db::Db, auth: &AuthContext, album: Uuid) -> ApiResult<bool> {
    if let Some(link) = &auth.shared_link {
        return Ok(link.space_id.is_some());
    }
    let mut sql = Sql::default();
    let (album, user) = (sql.param(album), sql.param(auth.user.id));
    sql.push(&format!(
        r#"select shared_space_album."spaceId" from shared_space_album
        inner join shared_space_member on shared_space_member."spaceId" = shared_space_album."spaceId"
        where shared_space_album."albumId" = {album}::uuid and shared_space_member."userId" = {user}::uuid"#
    ));
    Ok(!sql.uuids_column(db).await?.is_empty())
}

async fn include_embedded_videos(db: &mut imora_core::db::Db, user: Uuid) -> ApiResult<bool> {
    let mut sql = Sql::default();
    let user = sql.param(user);
    sql.push(&format!(
        r#"select (value -> 'download' ->> 'includeEmbeddedVideos') from user_metadata
        where "userId" = {user}::uuid and key = 'preferences'"#
    ));
    Ok(sql.text(db).await?.is_some_and(|value| value == "true"))
}

/// `getDownloadInfo`.
pub async fn info(state: &AppState, auth: &AuthContext, dto: DownloadInfo) -> ApiResult<Value> {
    let db = &mut state.db();
    let mut sql = Sql::default();

    if let Some(ids) = &dto.asset_ids {
        access::require(db, auth, Permission::AssetDownload, ids).await?;
        let list = sql.uuids(ids);
        sql.push(&format!(r#"{BUILDER}{FROM} where "asset"."deletedAt" is null and "asset"."id" = any({list})"#));
    } else if let Some(album) = dto.album_id {
        access::require(db, auth, Permission::AlbumDownload, &[album]).await?;
        if album_has_spaces(db, auth, album).await? {
            return Err(ApiError::internal("downloading albums linked to shared spaces is not implemented"));
        }
        let album = sql.param(album);
        sql.push(&format!(
            r#"{BUILDER}{FROM} inner join "album_asset" on "asset"."id" = "album_asset"."assetId"
            where "asset"."deletedAt" is null and "album_asset"."albumId" = {album}::uuid
              and "asset"."visibility" in ('archive', 'timeline') and "asset"."isOffline" = false"#
        ));
    } else if let Some(user) = dto.user_id {
        access::require(db, auth, Permission::TimelineDownload, &[user]).await?;
        let user = sql.param(user);
        sql.push(&format!(
            r#"{BUILDER}{FROM} where "asset"."deletedAt" is null and "asset"."ownerId" = {user}::uuid
              and "asset"."visibility" != 'hidden'"#
        ));
    } else if let Some(space) = dto.space_id {
        access::require(db, auth, Permission::SharedSpaceRead, &[space]).await?;
        return Err(ApiError::internal("downloading shared spaces is not implemented"));
    } else {
        return Err(ApiError::bad_request("assetIds, albumId, userId, or spaceId is required"));
    }

    let target = dto.archive_size.filter(|size| *size != 0).unwrap_or(4 * GIB);
    let embedded = include_embedded_videos(db, auth.user.id).await?;

    let mut archives: Vec<(i64, Vec<Uuid>)> = Vec::new();
    let mut current: (i64, Vec<Uuid>) = (0, Vec::new());
    let mut add = |id: Uuid, size: i64, archives: &mut Vec<(i64, Vec<Uuid>)>| {
        current.1.push(id);
        current.0 += size;
        if current.0 > target {
            archives.push(std::mem::take(&mut current));
        }
    };

    let mut motion: Vec<Uuid> = Vec::new();
    for row in rows(db, sql).await? {
        if let Some(video) = row.live_photo_video_id
            && !motion.contains(&video)
        {
            motion.push(video);
        }
        add(row.id, row.size, &mut archives);
    }

    if !motion.is_empty() {
        let mut sql = Sql::default();
        let list = sql.uuids(&motion);
        sql.push(&format!(
            r#"{BUILDER}, "asset"."originalPath"{FROM} where "asset"."deletedAt" is null and "asset"."id" = any({list})"#
        ));
        let android = state.config.media_location.join("encoded-video");
        for row in rows(db, sql).await? {
            if row.original_path.starts_with(&*android.to_string_lossy()) && !embedded {
                continue;
            }
            add(row.id, row.size, &mut archives);
        }
    }
    drop(add);
    if !current.1.is_empty() {
        archives.push(current);
    }

    let total: i64 = archives.iter().map(|(size, _)| size).sum();
    let archives: Vec<Value> =
        archives.into_iter().map(|(size, ids)| json!({ "size": size, "assetIds": ids })).collect();
    Ok(json!({ "totalSize": total, "archives": archives }))
}

/// the `sanitize-filename` package with an empty replacement.
pub fn sanitize(input: &str) -> String {
    let cleaned: String = input
        .chars()
        .filter(|c| !matches!(c, '/' | '?' | '<' | '>' | '\\' | ':' | '*' | '|' | '"'))
        .filter(|c| !matches!(*c as u32, 0x00..=0x1f | 0x80..=0x9f))
        .collect();
    let cleaned = if !cleaned.is_empty() && cleaned.chars().all(|c| c == '.') { String::new() } else { cleaned };

    let lower = cleaned.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or_default();
    let reserved = matches!(stem, "con" | "prn" | "aux" | "nul")
        || ((stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    let cleaned = if reserved { String::new() } else { cleaned };
    let cleaned = cleaned.trim_end_matches(['.', ' ']).to_string();

    // truncated to 255 utf-8 bytes without splitting a character.
    let mut end = cleaned.len().min(255);
    while !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    cleaned[..end].to_string()
}

/// the names archive entries get, `+n` added to repeated names like gallery.
fn entry_names(names: &[String]) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    names
        .iter()
        .map(|name| {
            let name = Some(sanitize(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "unnamed".into());
            let count = seen.entry(name.clone()).or_insert(0);
            let result = if *count == 0 {
                name.clone()
            } else {
                format!("{}+{count}{}", media::file_stem(&name), media::extension(&name))
            };
            *count += 1;
            result
        })
        .collect()
}

pub struct Archive {
    pub body: mpsc::Receiver<Result<Bytes, std::io::Error>>,
    pub disposition: Option<String>,
}

/// `downloadArchive`: checks access, then streams the files as they are read.
pub async fn archive(state: &AppState, auth: &AuthContext, dto: DownloadArchive) -> ApiResult<Archive> {
    let db = &mut state.db();
    access::require(db, auth, Permission::AssetDownload, &dto.asset_ids).await?;

    // kysely renders an empty `in ()` for no ids, which postgres rejects.
    if dto.asset_ids.is_empty() {
        return Err(ApiError::internal("syntax error at or near \")\""));
    }

    let edited = dto.edited.unwrap_or(false) || auth.shared_link.is_some();
    let found: HashMap<Uuid, (String, String, Option<String>)> =
        imora_core::db::assets::find_originals(db, &dto.asset_ids, edited)
            .await?
            .into_iter()
            .map(|(id, name, path, edited_path)| (id, (name, path, edited_path)))
            .collect();

    let assets: Vec<&(String, String, Option<String>)> = dto.asset_ids.iter().filter_map(|id| found.get(id)).collect();
    let names = entry_names(&assets.iter().map(|(name, _, _)| name.clone()).collect::<Vec<_>>());
    let files: Vec<(String, String)> = assets
        .iter()
        .zip(names)
        .map(|((_, path, edited_path), name)| {
            let path = if edited { edited_path.clone().unwrap_or_else(|| path.clone()) } else { path.clone() };
            (name, path)
        })
        .collect();

    let (tx, rx) = mpsc::channel(8);
    tokio::spawn(async move {
        if let Err(error) = write_zip(files, &tx).await {
            tracing::warn!("archive stopped: {error}");
            let _ = tx.send(Err(error)).await;
        }
    });

    let disposition = dto
        .archive_name
        .filter(|name| !name.is_empty())
        .map(|name| format!("attachment; filename*=UTF-8''{}.zip", imora_js::encode_uri_component(&name)));
    Ok(Archive { body: rx, disposition })
}

type Sender = mpsc::Sender<Result<Bytes, std::io::Error>>;

struct Entry {
    name: Vec<u8>,
    crc: u32,
    size: u64,
    offset: u64,
}

/// the current local time in ms-dos format, which is what archiver stamps entries with.
fn dos_now() -> (u16, u16) {
    let now = jiff::Zoned::now();
    let time = ((now.hour() as u16) << 11) | ((now.minute() as u16) << 5) | (now.second() as u16 / 2);
    let date = (((now.year() - 1980).max(0) as u16) << 9) | ((now.month() as u16) << 5) | now.day() as u16;
    (time, date)
}

async fn emit(tx: &Sender, bytes: Vec<u8>, offset: &mut u64) -> std::io::Result<()> {
    *offset += bytes.len() as u64;
    tx.send(Ok(Bytes::from(bytes))).await.map_err(|_| std::io::Error::other("client went away"))
}

/// writes a stored zip, zip64 records are added once sizes or offsets need them.
async fn write_zip(files: Vec<(String, String)>, tx: &Sender) -> std::io::Result<()> {
    const FLAGS: u16 = 0x0808;
    let (time, date) = dos_now();
    let mut offset = 0u64;
    let mut entries = Vec::new();

    for (name, path) in files {
        if !Path::new(&path).is_absolute() {
            tracing::warn!("failed to add '{name}' to archive: object storage is not supported");
            continue;
        }
        let path = tokio::fs::canonicalize(&path).await.unwrap_or_else(|_| path.into());
        let mut file = match tokio::fs::File::open(&path).await {
            Ok(file) => file,
            Err(error) => {
                tracing::warn!("failed to add '{name}' to archive: {error}");
                continue;
            }
        };
        let zip64 = file.metadata().await?.len() >= 0xffff_ffff;

        let start = offset;
        let mut header = Vec::with_capacity(30 + name.len() + 20);
        header.extend(0x0403_4b50u32.to_le_bytes());
        header.extend((if zip64 { 45u16 } else { 20u16 }).to_le_bytes());
        header.extend(FLAGS.to_le_bytes());
        header.extend(0u16.to_le_bytes());
        header.extend(time.to_le_bytes());
        header.extend(date.to_le_bytes());
        header.extend(0u32.to_le_bytes());
        let sizes = if zip64 { 0xffff_ffffu32 } else { 0 };
        header.extend(sizes.to_le_bytes());
        header.extend(sizes.to_le_bytes());
        header.extend((name.len() as u16).to_le_bytes());
        header.extend((if zip64 { 20u16 } else { 0 }).to_le_bytes());
        header.extend(name.as_bytes());
        if zip64 {
            header.extend(1u16.to_le_bytes());
            header.extend(16u16.to_le_bytes());
            header.extend([0u8; 16]);
        }
        emit(tx, header, &mut offset).await?;

        let mut hasher = crc32fast::Hasher::new();
        let mut size = 0u64;
        let mut buffer = vec![0u8; 256 * 1024];
        loop {
            let read = file.read(&mut buffer).await?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
            size += read as u64;
            emit(tx, buffer[..read].to_vec(), &mut offset).await?;
        }
        let crc = hasher.finalize();

        let mut descriptor = Vec::with_capacity(24);
        descriptor.extend(0x0807_4b50u32.to_le_bytes());
        descriptor.extend(crc.to_le_bytes());
        if zip64 {
            descriptor.extend(size.to_le_bytes());
            descriptor.extend(size.to_le_bytes());
        } else {
            descriptor.extend((size as u32).to_le_bytes());
            descriptor.extend((size as u32).to_le_bytes());
        }
        emit(tx, descriptor, &mut offset).await?;
        entries.push(Entry { name: name.into_bytes(), crc, size, offset: start });
    }

    let directory_start = offset;
    for entry in &entries {
        let large_size = entry.size >= 0xffff_ffff;
        let large_offset = entry.offset >= 0xffff_ffff;
        let mut extra = Vec::new();
        if large_size || large_offset {
            let mut data = Vec::new();
            if large_size {
                data.extend(entry.size.to_le_bytes());
                data.extend(entry.size.to_le_bytes());
            }
            if large_offset {
                data.extend(entry.offset.to_le_bytes());
            }
            extra.extend(1u16.to_le_bytes());
            extra.extend((data.len() as u16).to_le_bytes());
            extra.extend(data);
        }
        let version: u16 = if extra.is_empty() { 20 } else { 45 };
        let size32 = if large_size { 0xffff_ffff } else { entry.size as u32 };
        let offset32 = if large_offset { 0xffff_ffff } else { entry.offset as u32 };

        let mut record = Vec::with_capacity(46 + entry.name.len() + extra.len());
        record.extend(0x0201_4b50u32.to_le_bytes());
        record.extend((0x0300 | version).to_le_bytes());
        record.extend(version.to_le_bytes());
        record.extend(FLAGS.to_le_bytes());
        record.extend(0u16.to_le_bytes());
        record.extend(time.to_le_bytes());
        record.extend(date.to_le_bytes());
        record.extend(entry.crc.to_le_bytes());
        record.extend(size32.to_le_bytes());
        record.extend(size32.to_le_bytes());
        record.extend((entry.name.len() as u16).to_le_bytes());
        record.extend((extra.len() as u16).to_le_bytes());
        record.extend(0u16.to_le_bytes());
        record.extend(0u16.to_le_bytes());
        record.extend(0u16.to_le_bytes());
        record.extend((0o100644u32 << 16).to_le_bytes());
        record.extend(offset32.to_le_bytes());
        record.extend(&entry.name);
        record.extend(extra);
        emit(tx, record, &mut offset).await?;
    }

    let directory_size = offset - directory_start;
    let count = entries.len() as u64;
    let mut end = Vec::new();
    if count >= 0xffff || directory_start >= 0xffff_ffff || directory_size >= 0xffff_ffff {
        let zip64_end = offset;
        end.extend(0x0606_4b50u32.to_le_bytes());
        end.extend(44u64.to_le_bytes());
        end.extend(0x032du16.to_le_bytes());
        end.extend(45u16.to_le_bytes());
        end.extend(0u32.to_le_bytes());
        end.extend(0u32.to_le_bytes());
        end.extend(count.to_le_bytes());
        end.extend(count.to_le_bytes());
        end.extend(directory_size.to_le_bytes());
        end.extend(directory_start.to_le_bytes());
        end.extend(0x0706_4b50u32.to_le_bytes());
        end.extend(0u32.to_le_bytes());
        end.extend(zip64_end.to_le_bytes());
        end.extend(1u32.to_le_bytes());
    }
    end.extend(0x0605_4b50u32.to_le_bytes());
    end.extend(0u16.to_le_bytes());
    end.extend(0u16.to_le_bytes());
    end.extend((count.min(0xffff) as u16).to_le_bytes());
    end.extend((count.min(0xffff) as u16).to_le_bytes());
    end.extend((directory_size.min(0xffff_ffff) as u32).to_le_bytes());
    end.extend((directory_start.min(0xffff_ffff) as u32).to_le_bytes());
    end.extend(0u16.to_le_bytes());
    emit(tx, end, &mut offset).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_like_the_npm_package() {
        assert_eq!(sanitize("a/b:c*?.jpg"), "abc.jpg");
        assert_eq!(sanitize(".."), "");
        assert_eq!(sanitize("CON.txt"), "");
        assert_eq!(sanitize("com1"), "");
        assert_eq!(sanitize("photo. "), "photo");
    }

    #[test]
    fn numbers_repeated_names() {
        let names = ["a.jpg", "a.jpg", "b", "a.jpg", "", "?"].map(String::from);
        assert_eq!(entry_names(&names), ["a.jpg", "a+1.jpg", "b", "a+2.jpg", "unnamed", "unnamed+1"]);
    }

    #[tokio::test]
    async fn writes_a_readable_zip() {
        let dir = std::env::temp_dir().join(format!("imora-zip-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("one.txt");
        std::fs::write(&path, b"hello zip").unwrap();

        let (tx, mut rx) = mpsc::channel(64);
        let files =
            vec![("one.txt".into(), path.to_string_lossy().into()), ("two.txt".into(), path.to_string_lossy().into())];
        write_zip(files, &tx).await.unwrap();
        drop(tx);
        let mut bytes = Vec::new();
        while let Some(chunk) = rx.recv().await {
            bytes.extend(chunk.unwrap());
        }
        let zip = dir.join("out.zip");
        std::fs::write(&zip, &bytes).unwrap();
        let listing = std::process::Command::new("unzip").arg("-t").arg(&zip).output().unwrap();
        let text = String::from_utf8_lossy(&listing.stdout);
        assert!(text.contains("No errors detected"), "{text}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
