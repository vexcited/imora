//! gallery's `AssetMediaService` upload path: multipart parsing, duplicate checks by
//! checksum, the asset row and its first jobs.

pub mod busboy;
use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::validate::{Dto, Validator},
    jobs::JobItem,
    state::AppState,
};
use imora_js as js;
use imora_media as media;

pub mod multer;
pub mod sessions;

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use serde_json::{Map, Value, json};
use uuid::Uuid;

pub const ASSET_DATA: &str = "assetData";
pub const SIDECAR_DATA: &str = "sidecarData";
pub const PROFILE_DATA: &str = "file";

/// `Buffer.from(value, 'hex')`: pairs are read until one is not hexadecimal.
fn node_hex(value: &str) -> Vec<u8> {
    let bytes = value.as_bytes();
    let mut output = Vec::new();
    for pair in bytes.as_chunks::<2>().0 {
        let digit = |b: u8| char::from(b).to_digit(16);
        match (digit(pair[0]), digit(pair[1])) {
            (Some(high), Some(low)) => output.push((high * 16 + low) as u8),
            _ => break,
        }
    }
    output
}

/// `Buffer.from(value, 'base64')`: both alphabets, other characters skipped, `=` ends it.
fn node_base64(value: &str) -> Vec<u8> {
    let mut output = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0;
    for c in value.chars() {
        let digit = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '+' | '-' => 62,
            '/' | '_' => 63,
            '=' => break,
            _ => continue,
        };
        buffer = (buffer << 6) | digit;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    output
}

/// `fromChecksum`: base64 when 28 characters long, hex otherwise.
pub fn from_checksum(value: &str) -> Vec<u8> {
    if value.encode_utf16().count() == 28 { node_base64(value) } else { node_hex(value) }
}

/// sanitize-filename with an empty replacement, then truncated to 255 utf-8 bytes.
pub fn sanitize(input: &str) -> String {
    let cleaned: String = input
        .chars()
        .filter(|c| !matches!(c, '/' | '?' | '<' | '>' | '\\' | ':' | '*' | '|' | '"'))
        .filter(|c| !matches!(u32::from(*c), 0x00..=0x1f | 0x80..=0x9f))
        .collect();
    let mut cleaned = if !cleaned.is_empty() && cleaned.chars().all(|c| c == '.') { String::new() } else { cleaned };
    let lower = cleaned.to_lowercase();
    let stem = lower.split('.').next().unwrap_or_default();
    let reserved = matches!(stem, "con" | "prn" | "aux" | "nul")
        || ((stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        cleaned.clear();
    }
    let cleaned = cleaned.trim_end_matches(['.', ' ']).to_string();

    let mut length = 0;
    let mut output = String::new();
    for c in cleaned.chars() {
        length += c.len_utf8();
        if length > 255 {
            break;
        }
        output.push(c);
    }
    output
}

/// `StorageCore.getNestedFolder(StorageFolder.Upload, userId, uuid)`.
pub fn upload_folder(state: &AppState, user: Uuid, uuid: &str) -> PathBuf {
    state.config.media_location.join("upload").join(user.to_string()).join(&uuid[..2]).join(&uuid[2..4])
}

/// `requireUploadAccess`.
pub fn require_upload_access(auth: &AuthContext) -> ApiResult<()> {
    match &auth.shared_link {
        Some(link) if !link.allow_upload => Err(ApiError::unauthorized("Unauthorized")),
        _ => Ok(()),
    }
}

/// `body.filename || file.originalName`, where a filename that is not a string makes node throw.
pub fn upload_name(body: &Map<String, Value>, original: &str) -> ApiResult<String> {
    match body.get("filename") {
        None | Some(Value::Null) => Ok(original.to_string()),
        Some(Value::String(name)) if name.is_empty() => Ok(original.to_string()),
        Some(Value::String(name)) => Ok(name.clone()),
        Some(_) => Err(ApiError::internal("The \"path\" argument must be of type string")),
    }
}

/// the storage of `POST /assets`, `canUploadFile` then `getUploadFolder` and `getUploadFilename`.
pub struct AssetStorage<'a> {
    pub state: &'a AppState,
    pub auth: &'a AuthContext,
}

impl multer::Storage for AssetStorage<'_> {
    fn filter(&mut self, body: &Map<String, Value>, file: &multer::FileInfo) -> Result<(), ApiError> {
        require_upload_access(self.auth)?;
        let name = upload_name(body, &file.original_name)?;
        let accepted = match file.field.as_str() {
            ASSET_DATA => media::is_asset(&name),
            SIDECAR_DATA => media::is_sidecar(&name),
            _ => false,
        };
        if accepted {
            return Ok(());
        }
        tracing::error!("Unsupported file type {name}");
        Err(ApiError::bad_request(format!("Unsupported file type {name}")))
    }

    fn destination(&mut self, body: &Map<String, Value>, file: &multer::FileInfo) -> Result<PathBuf, ApiError> {
        require_upload_access(self.auth)?;
        let uuid = Uuid::new_v4().to_string();
        let extension = match file.field.as_str() {
            SIDECAR_DATA => ".xmp".to_string(),
            _ => media::extension(&upload_name(body, &file.original_name)?).to_string(),
        };
        Ok(upload_folder(self.state, self.auth.user.id, &uuid).join(sanitize(&format!("{uuid}{extension}"))))
    }

    fn hashes(&self, file: &multer::FileInfo) -> bool {
        file.field == ASSET_DATA
    }
}

/// the storage of `POST /users/profile-image`.
pub struct ProfileStorage<'a> {
    pub state: &'a AppState,
    pub auth: &'a AuthContext,
}

impl multer::Storage for ProfileStorage<'_> {
    fn filter(&mut self, body: &Map<String, Value>, file: &multer::FileInfo) -> Result<(), ApiError> {
        require_upload_access(self.auth)?;
        let name = upload_name(body, &file.original_name)?;
        if media::is_profile(&name) {
            return Ok(());
        }
        tracing::error!("Unsupported file type {name}");
        Err(ApiError::bad_request(format!("Unsupported file type {name}")))
    }

    fn destination(&mut self, body: &Map<String, Value>, file: &multer::FileInfo) -> Result<PathBuf, ApiError> {
        require_upload_access(self.auth)?;
        let uuid = Uuid::new_v4().to_string();
        let extension = media::extension(&upload_name(body, &file.original_name)?).to_string();
        let folder = self.state.config.media_location.join("profile").join(self.auth.user.id.to_string());
        Ok(folder.join(sanitize(&format!("{uuid}{extension}"))))
    }

    fn hashes(&self, _: &multer::FileInfo) -> bool {
        false
    }
}

/// `AssetMediaCreateDto`, the dates kept as javascript iso strings.
pub struct AssetMediaCreate {
    pub file_created_at: String,
    pub file_modified_at: String,
    pub duration: Option<i64>,
    pub filename: Option<String>,
    pub is_favorite: Option<bool>,
    pub visibility: Option<String>,
    pub live_photo_video_id: Option<Uuid>,
    pub metadata: Option<Vec<(String, Map<String, Value>)>>,
}

impl Dto for AssetMediaCreate {
    fn validate(v: &mut Validator) -> Self {
        let file_created_at = v.iso_datetime("fileCreatedAt");
        let file_modified_at = v.iso_datetime("fileModifiedAt");
        let duration = v.optional_coerced_int("duration", 0, 9_007_199_254_740_991);
        let filename = v.optional_string("filename");
        let is_favorite = v.optional_stringbool("isFavorite");
        let visibility = v.optional_enum("visibility", &["archive", "timeline", "hidden", "locked"]);
        let live_photo_video_id = v.optional_uuid("livePhotoVideoId");
        let metadata = v.optional_json_object_list("metadata", |item| (item.string("key"), item.record("value")));
        Self {
            file_created_at,
            file_modified_at,
            duration,
            filename,
            is_favorite,
            visibility,
            live_photo_video_id,
            metadata,
        }
    }
}

/// `AssetBulkUploadCheckDto`.
pub struct BulkUploadCheck {
    pub assets: Vec<(String, String)>,
}

impl Dto for BulkUploadCheck {
    fn validate(v: &mut Validator) -> Self {
        let assets = v.object_list("assets", false, 0, |item| (item.string("id"), item.string("checksum")));
        Self { assets: assets.unwrap_or_default() }
    }
}

/// `getUploadAssetIdByChecksum`, falling back to the checksums of merged duplicates.
pub async fn asset_id_by_checksum(
    db: &mut imora_core::db::Db,
    owner: Uuid,
    checksum: &[u8],
) -> ApiResult<Option<Uuid>> {
    let mut sql = Sql::default();
    let (owner_param, checksum_param) = (sql.param(owner), sql.param(const_hex::encode(checksum)));
    sql.push(&format!(
        r#"select "id" from "asset" where "ownerId" = {owner_param}::uuid and "checksum" = decode({checksum_param}, 'hex') and "libraryId" is null limit 1"#
    ));
    if let Some(id) = sql.uuids_column(db).await?.into_iter().next() {
        return Ok(Some(id));
    }

    let mut sql = Sql::default();
    let (owner_param, checksum_param) = (sql.param(owner), sql.param(const_hex::encode(checksum)));
    sql.push(&format!(
        r#"select "assetId" from "asset_duplicate_checksum" where "ownerId" = {owner_param}::uuid and "checksum" = decode({checksum_param}, 'hex') limit 1"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().next())
}

/// `bulkUploadCheck`.
pub async fn bulk_upload_check(state: &AppState, auth: &AuthContext, dto: BulkUploadCheck) -> ApiResult<Value> {
    let checksums: Vec<Vec<u8>> = dto.assets.iter().map(|(_, checksum)| from_checksum(checksum)).collect();
    let mut found: std::collections::HashMap<String, (String, bool)> = std::collections::HashMap::new();

    if !checksums.is_empty() {
        let mut db = state.db();
        let list = format!(
            "{{{}}}",
            checksums.iter().map(|c| format!("\"\\\\x{}\"", const_hex::encode(c))).collect::<Vec<_>>().join(",")
        );

        let mut sql = Sql::default();
        let (owner, values) = (sql.param(auth.user.id), sql.param(&list));
        sql.push(&format!(
            r#"select "id"::text, encode("checksum", 'hex'), ("deletedAt" is not null)::text from "asset" where "ownerId" = {owner}::uuid and "checksum" = any({values}::bytea[])"#
        ));
        let rows = sql.text_rows(&mut db).await?;
        let mut seen = std::collections::HashSet::new();
        for row in &rows {
            let (Some(id), Some(checksum), trashed) = (&row[0], &row[1], &row[2]) else { continue };
            seen.insert(checksum.clone());
            found.insert(checksum.clone(), (id.clone(), trashed.as_deref() == Some("true")));
        }

        let mut sql = Sql::default();
        let (owner, values) = (sql.param(auth.user.id), sql.param(&list));
        sql.push(&format!(
            r#"select "assetId"::text, encode("checksum", 'hex') from "asset_duplicate_checksum" where "ownerId" = {owner}::uuid and "checksum" = any({values}::bytea[])"#
        ));
        for row in sql.text_rows(&mut db).await? {
            let (Some(id), Some(checksum)) = (&row[0], &row[1]) else { continue };
            if !seen.contains(checksum) {
                found.insert(checksum.clone(), (id.clone(), false));
            }
        }
    }

    let results: Vec<Value> = dto
        .assets
        .iter()
        .zip(&checksums)
        .map(|((id, _), checksum)| match found.get(&const_hex::encode(checksum)) {
            Some((asset, trashed)) => json!({
                "id": id,
                "action": "reject",
                "reason": "duplicate",
                "assetId": asset,
                "isTrashed": trashed}),
            None => json!({ "id": id, "action": "accept" }),
        })
        .collect();
    Ok(json!({ "results": results }))
}

/// `getUploadAssetIdByChecksum` answered by `AssetUploadInterceptor` before the body is read.
pub async fn duplicate_by_header(
    state: &AppState,
    auth: &AuthContext,
    header: Option<&str>,
) -> ApiResult<Option<Value>> {
    let Some(checksum) = header.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    // `requireAccess(AssetUpload, [auth.user.id])`, which only a shared link without uploads fails.
    if auth.shared_link.as_ref().is_some_and(|link| !link.allow_upload) {
        return Err(ApiError::bad_request("Not found or no asset.upload access"));
    }
    let id = asset_id_by_checksum(&mut state.db(), auth.user.id, &from_checksum(checksum)).await?;
    Ok(id.map(|id| json!({ "status": "duplicate", "id": id })))
}

pub struct Uploaded<'a> {
    pub file: &'a multer::UploadedFile,
    pub sidecar: Option<&'a multer::UploadedFile>,
}

async fn queue(state: &AppState, name: &'static str, data: Value) -> ApiResult<()> {
    state.jobs.queue(JobItem::new(name, data)).await.map_err(ApiError::internal)
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// update access on the motion video, which a shared link only has on its own videos of its owner.
async fn require_motion_access(state: &AppState, auth: &AuthContext, motion: Uuid) -> ApiResult<()> {
    let mut db = state.db();
    if auth.shared_link.is_none() {
        return access::require(&mut db, auth, Permission::AssetUpdate, &[motion]).await;
    }
    let ids = HashSet::from([motion]);
    let shown = access::check(&mut db, auth, Permission::AssetRead, &ids).await?;
    let owned = access::asset_owner(&mut db, auth.user.id, &ids, false).await?;
    if shown.contains(&motion) && owned.contains(&motion) {
        Ok(())
    } else {
        Err(ApiError::bad_request("Not found or no asset.update permission"))
    }
}

/// `onBeforeLink`: the motion part of a live photo is hidden from the timeline.
async fn before_link(state: &AppState, user: Uuid, motion: Uuid) -> ApiResult<()> {
    let mut db = state.db();
    let mut sql = Sql::default();
    let id = sql.param(motion);
    sql.push(&format!(r#"select "type", "ownerId"::text, "visibility"::text from "asset" where "id" = {id}::uuid"#));
    let Some(row) = sql.text_rows(&mut db).await?.into_iter().next() else {
        return Err(ApiError::bad_request("Live photo video not found"));
    };
    if row[0].as_deref() != Some("VIDEO") {
        return Err(ApiError::bad_request("Live photo video must be a video"));
    }
    if row[1].as_deref() != Some(user.to_string().as_str()) {
        return Err(ApiError::bad_request("Live photo video does not belong to the user"));
    }
    if row[2].as_deref() == Some("timeline") {
        let motion = motion.to_string();
        imora_assets::set_visibility_hidden(state, &motion).await.map_err(ApiError::internal)?;
        imora_assets::asset_hidden(state, &motion, &user.to_string()).await.map_err(ApiError::internal)?;
    }
    Ok(())
}

/// `addToSharedLink`: individual links list the asset, album links add it to their album.
async fn add_to_shared_link(state: &AppState, auth: &AuthContext, asset: Uuid) -> ApiResult<()> {
    let Some(link) = &auth.shared_link else { return Ok(()) };
    let mut db = state.db();

    let mut sql = Sql::default();
    let id = sql.param(link.id);
    sql.push(&format!(r#"select "albumId" from "shared_link" where "id" = {id}::uuid"#));
    let album = sql.uuids_column(&mut db).await?.into_iter().next();

    let Some(album) = album else {
        let mut sql = Sql::default();
        let (asset, link) = (sql.param(asset), sql.param(link.id));
        sql.push(&format!(
            r#"insert into "shared_link_asset" ("assetId", "sharedLinkId") values ({asset}::uuid, {link}::uuid) on conflict do nothing returning "shared_link_asset"."assetId""#
        ));
        sql.uuids_column(&mut db).await?;
        return Ok(());
    };

    let mut sql = Sql::default();
    let id = sql.param(album);
    sql.push(&format!(r#"select "id" from "album" where "id" = {id}::uuid and "deletedAt" is null"#));
    if sql.uuids_column(&mut db).await?.is_empty() {
        return Ok(());
    }

    let mut sql = Sql::default();
    let (album_param, assets) = (sql.param(album), sql.uuids(&[asset]));
    sql.push(&format!(
        r#"insert into "album_asset" select {album_param}::uuid as "albumId", unnest({assets}) as "assetId" from (select 1) as "dummy" on conflict do nothing"#
    ));
    sql.try_execute(&mut db).await.map_err(ApiError::internal)?;
    let mut sql = Sql::default();
    let (album_param, asset_param) = (sql.param(album), sql.param(asset));
    sql.push(&format!(
        r#"delete from "album_space_asset" where "album_space_asset"."albumId" = {album_param}::uuid and "album_space_asset"."assetId" in ({asset_param}::uuid)"#
    ));
    sql.try_execute(&mut db).await.map_err(ApiError::internal)?;

    let mut sql = Sql::default();
    let id = sql.param(album);
    sql.push(&format!(r#"select "userId" from "album_user" where "albumId" = {id}::uuid"#));
    let members = sql.uuids_column(&mut db).await?;
    imora_core::socket::events::album_updated(state, album, &members);
    imora_sharing::notifications::album_update(state, album, &members);
    Ok(())
}

/// `create`: the asset row, its metadata, sidecar and exif rows, then the metadata job.
async fn create(
    state: &AppState,
    owner: Uuid,
    dto: &AssetMediaCreate,
    upload: &Uploaded<'_>,
) -> Result<Uuid, CreateError> {
    let file = upload.file;
    let original_path = path_text(&file.path);
    let mut db = state.db();

    let mut sql = Sql::default();
    let mut columns =
        vec![r#""ownerId""#, r#""libraryId""#, r#""checksum""#, r#""checksumAlgorithm""#, r#""originalPath""#];
    let mut values = vec![
        format!("{}::uuid", sql.param(owner)),
        "null".to_string(),
        format!("decode({}, 'hex')", sql.param(const_hex::encode(file.checksum.unwrap_or_default()))),
        "'sha1'".to_string(),
        sql.param(&original_path),
    ];
    columns.extend([r#""fileCreatedAt""#, r#""fileModifiedAt""#, r#""localDateTime""#, r#""type""#]);
    values.extend([
        format!("{}::timestamptz", sql.param(&dto.file_created_at)),
        format!("{}::timestamptz", sql.param(&dto.file_modified_at)),
        format!("{}::timestamptz", sql.param(&dto.file_created_at)),
        sql.param(media::asset_type(&original_path)),
    ]);
    if let Some(favorite) = dto.is_favorite {
        columns.push(r#""isFavorite""#);
        values.push(format!("{}::boolean", sql.param(favorite)));
    }
    columns.push(r#""duration""#);
    values.push(match dto.duration.filter(|d| *d != 0) {
        Some(duration) => format!("{}::integer", sql.param(duration)),
        None => "null".to_string(),
    });
    columns.push(r#""visibility""#);
    values.push(format!("{}::asset_visibility_enum", sql.param(dto.visibility.as_deref().unwrap_or("timeline"))));
    if let Some(motion) = dto.live_photo_video_id {
        columns.push(r#""livePhotoVideoId""#);
        values.push(format!("{}::uuid", sql.param(motion)));
    }
    columns.push(r#""originalFileName""#);
    values.push(sql.param(dto.filename.as_deref().filter(|f| !f.is_empty()).unwrap_or(&file.original_name)));
    sql.push(&format!(r#"insert into "asset" ({}) values ({}) returning "id""#, columns.join(", "), values.join(", ")));

    let id = match sql.try_text_rows(&mut db).await {
        Ok(rows) => rows
            .into_iter()
            .next()
            .and_then(|row| row.into_iter().next().flatten())
            .and_then(|id| id.parse::<Uuid>().ok())
            .ok_or_else(|| CreateError::Other(ApiError::internal("the asset insert returned no row")))?,
        Err(error) if error.contains("UQ_assets_owner_checksum") => return Err(CreateError::Duplicate),
        Err(error) => return Err(CreateError::Other(ApiError::internal(error))),
    };

    if let Err(error) = finish_create(state, &mut db, id, owner, dto, upload).await {
        let mut sql = Sql::default();
        let param = sql.param(id);
        sql.push(&format!(r#"delete from "asset" where "id" = {param}::uuid"#));
        if let Err(delete_error) = sql.try_execute(&mut db).await {
            tracing::error!("Failed to remove incomplete upload asset {id}: {delete_error}");
            return Err(CreateError::KeepFiles(error));
        }
        return Err(CreateError::Other(error));
    }
    Ok(id)
}

async fn finish_create(
    state: &AppState,
    db: &mut imora_core::db::Db,
    id: Uuid,
    owner: Uuid,
    dto: &AssetMediaCreate,
    upload: &Uploaded<'_>,
) -> ApiResult<()> {
    if let Some(items) = dto.metadata.as_ref().filter(|items| !items.is_empty()) {
        let mut sql = Sql::default();
        let rows: Vec<String> = items
            .iter()
            .map(|(key, value)| {
                format!(
                    "({}::uuid, {}, {}::jsonb)",
                    sql.param(id),
                    sql.param(key),
                    sql.param(Value::Object(value.clone()).to_string())
                )
            })
            .collect();
        sql.push(&format!(
            r#"insert into "asset_metadata" ("assetId", "key", "value") values {} on conflict ("assetId", "key") do update set "key" = "excluded"."key", "value" = "excluded"."value" returning "key""#,
            rows.join(", ")
        ));
        sql.text_rows(db).await?;
    }

    let modified: jiff::Timestamp = dto.file_modified_at.parse().map_err(ApiError::internal)?;
    let modified = std::time::SystemTime::from(modified);
    if let Some(sidecar) = upload.sidecar {
        let mut sql = Sql::default();
        let (asset, path) = (sql.param(id), sql.param(path_text(&sidecar.path)));
        sql.push(&format!(
            r#"insert into "asset_file" ("assetId", "path", "type") values ({asset}::uuid, {path}, 'sidecar') on conflict ("assetId", "type", "isEdited") do update set "path" = "excluded"."path""#
        ));
        sql.try_execute(db).await.map_err(ApiError::internal)?;
        set_times(&sidecar.path, modified)?;
    }
    set_times(&upload.file.path, modified)?;

    let mut sql = Sql::default();
    let (asset, size) = (sql.param(id), sql.param(upload.file.size));
    sql.push(&format!(
        r#"insert into "asset_exif" ("assetId", "fileSizeInByte") values ({asset}::uuid, {size}::bigint) on conflict ("assetId") do update set "fileSizeInByte" = "excluded"."fileSizeInByte""#
    ));
    sql.try_execute(db).await.map_err(ApiError::internal)?;

    // `AssetCreate`: the owner's usage grows by the file size.
    let mut sql = Sql::default();
    let (size, user) = (sql.param(upload.file.size), sql.param(owner));
    sql.push(&format!(
        r#"update "user" set "quotaUsageInBytes" = "quotaUsageInBytes" + {size}::bigint, "updatedAt" = now() where "id" = {user}::uuid and "user"."deletedAt" is null"#
    ));
    sql.try_execute(db).await.map_err(ApiError::internal)?;

    queue(state, "AssetExtractMetadata", json!({ "id": id, "source": "upload" })).await
}

/// `fs.utimes(path, new Date(), mtime)`.
fn set_times(path: &Path, modified: std::time::SystemTime) -> ApiResult<()> {
    let file = std::fs::File::options().write(true).open(path).map_err(ApiError::internal)?;
    let times = std::fs::FileTimes::new().set_accessed(std::time::SystemTime::now()).set_modified(modified);
    file.set_times(times).map_err(ApiError::internal)
}

enum CreateError {
    Duplicate,
    /// the asset row could not be removed, so its files stay.
    KeepFiles(ApiError),
    Other(ApiError),
}

/// `uploadAsset`.
pub async fn upload_asset(
    state: &AppState,
    auth: &AuthContext,
    mut dto: AssetMediaCreate,
    upload: Uploaded<'_>,
) -> ApiResult<(bool, Value)> {
    let file = upload.file;
    // the codec hands the service `new Date(value)`.
    for date in [&mut dto.file_created_at, &mut dto.file_modified_at] {
        *date = js::parse_date(date).ok_or_else(|| ApiError::internal(format!("invalid date {date}")))?;
    }
    let cleanup = || json!({ "files": [path_text(&file.path), upload.sidecar.map(|s| path_text(&s.path))] });

    let attempt: Result<Uuid, CreateError> = async {
        if matches!(&auth.shared_link, Some(link) if !link.allow_upload) {
            return Err(CreateError::Other(ApiError::bad_request("Not found or no asset.upload access")));
        }
        if auth.user.quota_size_in_bytes.is_some_and(|quota| quota < auth.user.quota_usage_in_bytes + file.size as i64)
        {
            return Err(CreateError::Other(ApiError::bad_request("Quota has been exceeded!")));
        }
        if let Some(motion) = dto.live_photo_video_id {
            require_motion_access(state, auth, motion).await.map_err(CreateError::Other)?;
            before_link(state, auth.user.id, motion).await.map_err(CreateError::Other)?;
        }
        let id = create(state, auth.user.id, &dto, &upload).await?;
        if let Err(error) = add_to_shared_link(state, auth, id).await {
            let mut sql = Sql::default();
            let param = sql.param(id);
            sql.push(&format!(r#"delete from "asset" where "id" = {param}::uuid"#));
            sql.try_execute(&mut state.db()).await.map_err(|e| CreateError::Other(ApiError::internal(e)))?;
            return Err(CreateError::Other(error));
        }
        Ok(id)
    }
    .await;

    match attempt {
        Ok(id) => Ok((true, json!({ "id": id, "status": "created" }))),
        Err(CreateError::Duplicate) => {
            queue(state, "FileDelete", cleanup()).await?;
            let checksum = file.checksum.unwrap_or_default();
            let Some(duplicate) = asset_id_by_checksum(&mut state.db(), auth.user.id, &checksum).await? else {
                tracing::error!("Error locating duplicate for checksum constraint");
                return Err(ApiError::server_error("Internal Server Error"));
            };
            if auth.shared_link.is_some() {
                add_to_shared_link(state, auth, duplicate).await?;
            }
            tracing::debug!("Duplicate asset upload rejected: existing asset {duplicate}");
            Ok((false, json!({ "status": "duplicate", "id": duplicate })))
        }
        Err(CreateError::KeepFiles(error)) => Err(error),
        Err(CreateError::Other(error)) => {
            queue(state, "FileDelete", cleanup()).await?;
            tracing::error!("Error uploading file {}", error.message);
            Err(error)
        }
    }
}
