//! the fork's storage backend migration between disk and s3. imora only has the disk backend, so
//! the estimate, status and rollback work and starting a migration is refused like gallery does
//! when s3 is not configured.

use serde_json::{Value, json};

use imora_core::{
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    state::AppState,
};

const DIRECTIONS: [&str; 2] = ["toS3", "toDisk"];
const QUEUE: &str = "storageBackendMigration";

/// `StorageMigrationEstimateQueryDto`.
pub struct EstimateQuery {
    direction: String,
}

impl Dto for EstimateQuery {
    fn validate(v: &mut Validator) -> Self {
        Self { direction: v.enum_value("direction", &DIRECTIONS) }
    }
}

/// `StorageMigrationStartDto`.
pub struct Start {
    direction: String,
}

impl Dto for Start {
    fn validate(v: &mut Validator) -> Self {
        let direction = v.enum_value("direction", &DIRECTIONS);
        v.optional_bool("deleteSource");
        v.object("fileTypes", |v| {
            for key in [
                "originals",
                "thumbnails",
                "previews",
                "fullsize",
                "encodedVideos",
                "sidecars",
                "personThumbnails",
                "profileImages",
            ] {
                v.optional_bool(key);
            }
        });
        v.optional_int_range("concurrency", 1, 20);
        Self { direction }
    }
}

/// `StorageMigrationBatchParamDto`.
pub struct BatchParam {
    pub batch_id: uuid::Uuid,
}

impl Dto for BatchParam {
    fn validate(v: &mut Validator) -> Self {
        Self { batch_id: v.uuid("batchId") }
    }
}

/// `getFileCounts` and `getOriginalsSizeEstimate`, s3 keys being the paths that don't start with `/`.
pub async fn estimate(db: &mut imora_core::db::Db, dto: EstimateQuery) -> ApiResult<Value> {
    let filter = if dto.direction == "toS3" { "like" } else { "not like" };
    let mut sql = Sql::default();
    sql.push(&format!(
        r#"select json_build_object(
            'originals', (select count(*) from "asset" where "originalPath" {filter} '/%'),
            'thumbnails', (select count(*) filter (where "type" = 'thumbnail') from "asset_file" where "path" {filter} '/%'),
            'previews', (select count(*) filter (where "type" = 'preview') from "asset_file" where "path" {filter} '/%')
              + (select count(*) from "asset_spatial_scene" where "path" {filter} '/%'),
            'fullsize', (select count(*) filter (where "type" = 'fullsize') from "asset_file" where "path" {filter} '/%'),
            'sidecars', (select count(*) filter (where "type" = 'sidecar') from "asset_file" where "path" {filter} '/%'),
            'encodedVideos', (select count(*) from "asset_file" where "type" = 'encoded_video' and "path" {filter} '/%'),
            'personThumbnails', (select count(*) from "person" where "thumbnailPath" != '' and "thumbnailPath" {filter} '/%'),
            'profileImages', (select count(*) from "user" where "profileImagePath" != '' and "profileImagePath" {filter} '/%'),
            'size', (select coalesce(sum("asset_exif"."fileSizeInByte"), 0)::bigint from "asset"
              inner join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where "asset"."originalPath" {filter} '/%'))::text"#
    ));
    let counts: Value = serde_json::from_str(&sql.text(db).await?.unwrap_or_default())?;
    let keys = [
        "originals",
        "thumbnails",
        "previews",
        "fullsize",
        "sidecars",
        "encodedVideos",
        "personThumbnails",
        "profileImages",
    ];
    let total: i64 = keys.iter().map(|k| counts[k].as_i64().unwrap_or(0)).sum();
    let mut file_counts = serde_json::Map::new();
    for key in keys {
        file_counts.insert(key.into(), counts[key].clone());
    }
    file_counts.insert("total".into(), total.into());
    Ok(json!({ "direction": dto.direction, "fileCounts": file_counts, "estimatedSizeBytes": counts["size"] }))
}

/// `start`: gallery checks the configured backend, then the s3 connection. imora has no s3 backend.
pub fn start(dto: Start) -> ApiResult<Value> {
    let backend =
        std::env::var("IMORA_STORAGE_BACKEND").ok().filter(|b| !b.is_empty()).unwrap_or_else(|| "disk".into());
    if dto.direction == "toS3" && backend != "s3" {
        return Err(ApiError::bad_request(
            "Storage backend must be set to \"s3\" (IMORA_STORAGE_BACKEND=s3) to migrate to S3",
        ));
    }
    if dto.direction == "toDisk" && backend != "disk" {
        return Err(ApiError::bad_request(
            "Storage backend must be set to \"disk\" (IMORA_STORAGE_BACKEND=disk) to migrate to disk",
        ));
    }
    Err(ApiError::bad_request("S3 storage backend is not configured"))
}

/// `getStatus`: whether the migration queue works, and its counts.
pub async fn status(state: &AppState) -> ApiResult<Value> {
    let queue = state.jobs.queue_handle(QUEUE).await.map_err(|e| ApiError::internal(e.to_string()))?;
    let counts = queue
        .counts(&["active", "completed", "failed", "delayed", "waiting", "paused"])
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let mut out = serde_json::Map::new();
    let active = counts.iter().find(|(k, _)| k == "active").map_or(0, |(_, v)| *v);
    out.insert("isActive".into(), (active > 0).into());
    for (key, value) in counts {
        out.insert(key, value.into());
    }
    Ok(Value::Object(out))
}

/// `rollback`: every logged move of the batch put back, when the path is still the migrated one.
pub async fn rollback(db: &mut imora_core::db::Db, batch: uuid::Uuid) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let id = sql.param(batch);
    sql.push(&format!(
        r#"select coalesce(json_agg(to_json("storage_migration_log")), '[]')::text from "storage_migration_log" where "batchId" = {id}::uuid"#
    ));
    let entries: Vec<Value> = serde_json::from_str(&sql.text(db).await?.unwrap_or_else(|| "[]".into()))?;
    let (mut rolled_back, mut failed) = (0, 0);
    for entry in &entries {
        let text = |key: &str| entry[key].as_str().unwrap_or_default().to_string();
        let statement = match (text("entityType").as_str(), text("fileType").as_str()) {
            ("asset", "encodedVideo") => Some(
                r#"update "asset_file" set "path" = {new} where "assetId" = {id}::uuid and "type" = 'encoded_video' and "path" = {old} returning 1"#,
            ),
            ("asset", _) => Some(
                r#"update "asset" set "originalPath" = {new} where "id" = {id}::uuid and "originalPath" = {old} returning 1"#,
            ),
            ("assetFile", _) => {
                Some(r#"update "asset_file" set "path" = {new} where "id" = {id}::uuid and "path" = {old} returning 1"#)
            }
            ("person", _) => Some(
                r#"update "person" set "thumbnailPath" = {new} where "personGroupId" = {id}::uuid and "thumbnailPath" = {old} returning 1"#,
            ),
            ("user", _) => Some(
                r#"update "user" set "profileImagePath" = {new} where "id" = {id}::uuid and "profileImagePath" = {old} returning 1"#,
            ),
            (other, _) => {
                tracing::warn!("Unknown entity type: {other}");
                None
            }
        };
        let Some(statement) = statement else {
            failed += 1;
            continue;
        };
        let mut sql = Sql::default();
        let new = sql.param(text("oldPath"));
        let entity = sql.param(text("entityId"));
        let old = sql.param(text("newPath"));
        sql.push(&statement.replace("{new}", &new).replace("{id}", &entity).replace("{old}", &old));
        match sql.try_execute(db).await {
            Ok(n) if n > 0 => rolled_back += 1,
            Ok(_) => {
                tracing::warn!(
                    "Rollback: path was concurrently modified for {}/{}, skipping",
                    text("entityType"),
                    text("entityId")
                );
                failed += 1;
            }
            Err(error) => {
                tracing::error!("Rollback failed for {}/{}: {error}", text("entityType"), text("entityId"));
                failed += 1;
            }
        }
    }
    if failed == 0 {
        let mut sql = Sql::default();
        let id = sql.param(batch);
        sql.push(&format!(r#"delete from "storage_migration_log" where "batchId" = {id}::uuid"#));
        sql.try_execute(db).await.map_err(ApiError::internal)?;
    }
    Ok(json!({ "rolledBack": rolled_back, "failed": failed, "total": entries.len() }))
}
