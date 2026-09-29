//! `/assets/jobs`, `/assets/copy` and the asset metadata routes of gallery's `AssetService`.

use std::collections::HashSet;

use serde_json::{Map, Value, json};
use uuid::Uuid;

use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    jobs::JobItem,
    state::AppState,
};

use crate::queue;

const JOB_NAMES: [&str; 4] = ["refresh-faces", "refresh-metadata", "regenerate-thumbnail", "transcode-video"];

/// `AssetJobsDto`.
pub struct AssetJobs {
    asset_ids: Vec<Uuid>,
    name: String,
}

impl Dto for AssetJobs {
    fn validate(v: &mut Validator) -> Self {
        Self { asset_ids: v.uuid_list("assetIds", false).unwrap_or_default(), name: v.enum_value("name", &JOB_NAMES) }
    }
}

/// `AssetCopyDto`, every part is copied unless turned off.
pub struct AssetCopy {
    source: Uuid,
    target: Uuid,
    shared_links: bool,
    albums: bool,
    sidecar: bool,
    stack: bool,
    favorite: bool,
}

impl Dto for AssetCopy {
    fn validate(v: &mut Validator) -> Self {
        Self {
            source: v.uuid("sourceId"),
            target: v.uuid("targetId"),
            shared_links: v.optional_bool("sharedLinks").unwrap_or(true),
            albums: v.optional_bool("albums").unwrap_or(true),
            sidecar: v.optional_bool("sidecar").unwrap_or(true),
            stack: v.optional_bool("stack").unwrap_or(true),
            favorite: v.optional_bool("favorite").unwrap_or(true),
        }
    }
}

/// `AssetMetadataUpsertDto`.
pub struct MetadataUpsert {
    items: Vec<(String, Map<String, Value>)>,
}

impl Dto for MetadataUpsert {
    fn validate(v: &mut Validator) -> Self {
        let items =
            v.object_list("items", false, 0, |item| (item.string("key"), item.record("value"))).unwrap_or_default();
        Self { items }
    }
}

/// `AssetMetadataBulkUpsertDto`.
pub struct MetadataBulkUpsert {
    items: Vec<(Uuid, String, Map<String, Value>)>,
}

impl Dto for MetadataBulkUpsert {
    fn validate(v: &mut Validator) -> Self {
        let items = v
            .object_list("items", false, 0, |item| (item.uuid("assetId"), item.string("key"), item.record("value")))
            .unwrap_or_default();
        Self { items }
    }
}

/// `AssetMetadataBulkDeleteDto`.
pub struct MetadataBulkDelete {
    items: Vec<(Uuid, String)>,
}

impl Dto for MetadataBulkDelete {
    fn validate(v: &mut Validator) -> Self {
        let items =
            v.object_list("items", false, 0, |item| (item.uuid("assetId"), item.string("key"))).unwrap_or_default();
        Self { items }
    }
}

/// `AssetMetadataRouteParams`.
pub struct MetadataParams {
    pub id: Uuid,
    pub key: String,
}

impl Dto for MetadataParams {
    fn validate(v: &mut Validator) -> Self {
        Self { id: v.uuid("id"), key: v.string("key") }
    }
}

const UPDATED_AT: &str = r#"to_char("updatedAt" at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') as "updatedAt""#;

/// `AssetService.run`: the asset jobs a user can start by hand.
pub async fn run_jobs(state: &AppState, auth: &AuthContext, dto: AssetJobs) -> ApiResult<()> {
    access::require(&mut state.db(), auth, Permission::AssetUpdate, &dto.asset_ids).await?;
    let name = match dto.name.as_str() {
        "refresh-faces" => "AssetDetectFaces",
        "refresh-metadata" => "AssetExtractMetadata",
        "regenerate-thumbnail" => "AssetGenerateThumbnails",
        _ => "AssetEncodeVideo",
    };
    queue(state, dto.asset_ids.iter().map(|id| JobItem::new(name, json!({ "id": id }))).collect()).await
}

/// `getForCopy`.
async fn for_copy(db: &mut imora_core::db::Db, id: Uuid) -> ApiResult<Option<Value>> {
    let mut sql = Sql::default();
    let asset = sql.param(id);
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select "id", "stackId", "originalPath", "isFavorite", (select coalesce(json_agg(agg), '[]') from (select "asset_file"."id", "asset_file"."path", "asset_file"."type", "asset_file"."isEdited" from "asset_file" where "asset_file"."assetId" = "asset"."id") as agg) as "files" from "asset" where "id" = {asset}::uuid limit 1) as t"#
    ));
    Ok(sql.json_rows(db).await?.into_iter().next())
}

async fn run(db: &mut imora_core::db::Db, text: String, params: Vec<String>) -> ApiResult<()> {
    let mut sql = Sql::default();
    let placeholders: Vec<String> = params.into_iter().map(|p| sql.param(p)).collect();
    let mut text = text;
    for (i, placeholder) in placeholders.iter().enumerate().rev() {
        text = text.replace(&format!("${}", i + 1), placeholder);
    }
    sql.push(&text);
    sql.execute(db).await?;
    Ok(())
}

/// `AssetService.copy`: albums, shared links, stack, favorite and sidecar move to another asset.
pub async fn copy(state: &AppState, auth: &AuthContext, dto: AssetCopy) -> ApiResult<()> {
    let db = &mut state.db();
    access::require(db, auth, Permission::AssetCopy, &[dto.source, dto.target]).await?;
    let (Some(source), Some(target)) = (for_copy(db, dto.source).await?, for_copy(db, dto.target).await?) else {
        return Err(ApiError::bad_request("Both assets must exist"));
    };
    if dto.source == dto.target {
        return Err(ApiError::bad_request("Source and target id must be distinct"));
    }
    let (source_id, target_id) = (dto.source.to_string(), dto.target.to_string());

    if dto.albums {
        run(
            db,
            r#"insert into "album_asset" select "album_asset"."albumId", $1::uuid as "assetId" from "album_asset" where "album_asset"."assetId" = $2::uuid on conflict do nothing"#.into(),
            vec![target_id.clone(), source_id.clone()],
        )
        .await?;
    }
    if dto.shared_links {
        run(
            db,
            r#"insert into "shared_link_asset" select $1::uuid as "assetId", "shared_link_asset"."sharedLinkId" from "shared_link_asset" where "shared_link_asset"."assetId" = $2::uuid on conflict do nothing"#.into(),
            vec![target_id.clone(), source_id.clone()],
        )
        .await?;
    }
    if dto.stack
        && let Some(source_stack) = source["stackId"].as_str()
    {
        match target["stackId"].as_str() {
            Some(target_stack) => {
                run(
                    db,
                    r#"update "asset" set "stackId" = $1::uuid where "asset"."stackId" = $2::uuid"#.into(),
                    vec![target_stack.into(), source_stack.into()],
                )
                .await?;
                run(db, r#"delete from "stack" where "id" = $1::uuid"#.into(), vec![source_stack.into()]).await?;
            }
            None => {
                run(
                    db,
                    r#"update "asset" set "stackId" = $1::uuid where "id" = $2::uuid"#.into(),
                    vec![source_stack.into(), target_id.clone()],
                )
                .await?;
            }
        }
    }
    if dto.favorite {
        run(
            db,
            r#"update "asset" set "isFavorite" = $1::bool where "id" = $2::uuid"#.into(),
            vec![source["isFavorite"].as_bool().unwrap_or(false).to_string(), target_id.clone()],
        )
        .await?;
    }
    if dto.sidecar {
        let sidecar = source["files"]
            .as_array()
            .and_then(|files| files.iter().find(|f| f["type"] == "sidecar" && f["isEdited"] != true))
            .and_then(|file| file["path"].as_str())
            .filter(|path| !path.is_empty());
        if let Some(path) = sidecar {
            let target_path = format!("{}.xmp", target["originalPath"].as_str().unwrap_or_default());
            if let Some(parent) = std::path::Path::new(&target_path).parent() {
                tokio::fs::create_dir_all(parent).await.map_err(ApiError::internal)?;
            }
            tokio::fs::copy(path, &target_path).await.map_err(ApiError::internal)?;
            run(
                db,
                r#"insert into "asset_file" ("assetId", "path", "type") values ($1::uuid, $2, 'sidecar') on conflict ("assetId", "type", "isEdited") do update set "path" = "excluded"."path""#.into(),
                vec![target_id.clone(), target_path],
            )
            .await?;
            queue(state, vec![JobItem::new("AssetExtractMetadata", json!({ "id": dto.target }))]).await?;
        }
    }
    Ok(())
}

pub async fn get(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Value> {
    access::require(db, auth, Permission::AssetRead, &[id]).await?;
    let mut sql = Sql::default();
    let asset = sql.param(id);
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select "key", "value", {UPDATED_AT} from "asset_metadata" where "assetId" = {asset}::uuid) as t"#
    ));
    Ok(sql.json_rows(db).await?.into())
}

pub async fn get_key(db: &mut imora_core::db::Db, auth: &AuthContext, params: MetadataParams) -> ApiResult<Value> {
    access::require(db, auth, Permission::AssetRead, &[params.id]).await?;
    let mut sql = Sql::default();
    let (asset, key) = (sql.param(params.id), sql.param(&params.key));
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select "key", "value", {UPDATED_AT} from "asset_metadata" where "assetId" = {asset}::uuid and "key" = {key}) as t"#
    ));
    sql.json_rows(db).await?.into_iter().next().ok_or_else(|| {
        ApiError::bad_request(format!(
            "Metadata with key \"{}\" not found for asset with id \"{}\"",
            params.key, params.id
        ))
    })
}

/// the insert of `upsertMetadata` and `upsertBulkMetadata`, kysely refuses an empty list.
async fn upsert(
    db: &mut imora_core::db::Db,
    rows: &[(Uuid, &str, &Map<String, Value>)],
    bulk: bool,
) -> ApiResult<Value> {
    if rows.is_empty() {
        return Ok(json!([]));
    }
    let mut sql = Sql::default();
    let values: Vec<String> = rows
        .iter()
        .map(|(asset, key, value)| {
            format!(
                "({}::uuid, {}, {}::jsonb)",
                sql.param(asset),
                sql.param(key),
                sql.param(Value::Object((*value).clone()))
            )
        })
        .collect();
    let returning = if bulk { r#""assetId", "key", "value", "updatedAt""# } else { r#""key", "value", "updatedAt""# };
    let columns = if bulk {
        format!(r#""assetId", "key", "value", {UPDATED_AT}"#)
    } else {
        format!(r#""key", "value", {UPDATED_AT}"#)
    };
    sql.push(&format!(
        r#"with "upserted" as (insert into "asset_metadata" ("assetId", "key", "value") values {} on conflict ("assetId", "key") do update set "key" = "excluded"."key", "value" = "excluded"."value" returning {returning}) select row_to_json(t)::text from (select {columns} from "upserted") as t"#,
        values.join(", ")
    ));
    Ok(sql.json_rows(db).await?.into())
}

pub async fn upsert_one(
    db: &mut imora_core::db::Db,
    auth: &AuthContext,
    id: Uuid,
    dto: MetadataUpsert,
) -> ApiResult<Value> {
    access::require(db, auth, Permission::AssetUpdate, &[id]).await?;
    let mut seen = HashSet::new();
    for (key, _) in &dto.items {
        if !seen.insert(key.clone()) {
            return Err(ApiError::bad_request(format!("Duplicate items are not allowed: \"{key}\"")));
        }
    }
    let rows: Vec<(Uuid, &str, &Map<String, Value>)> = dto.items.iter().map(|(k, v)| (id, k.as_str(), v)).collect();
    upsert(db, &rows, false).await
}

pub async fn upsert_bulk(db: &mut imora_core::db::Db, auth: &AuthContext, dto: MetadataBulkUpsert) -> ApiResult<Value> {
    let ids: Vec<Uuid> = dto.items.iter().map(|(asset, _, _)| *asset).collect();
    access::require(db, auth, Permission::AssetUpdate, &ids).await?;
    let mut seen = HashSet::new();
    for (asset, key, _) in &dto.items {
        let unique = format!("({asset}, {key})");
        if !seen.insert(unique.clone()) {
            return Err(ApiError::bad_request(format!("Duplicate items are not allowed: \"{unique}\"")));
        }
    }
    let rows: Vec<(Uuid, &str, &Map<String, Value>)> = dto.items.iter().map(|(a, k, v)| (*a, k.as_str(), v)).collect();
    upsert(db, &rows, true).await
}

pub async fn delete_key(db: &mut imora_core::db::Db, auth: &AuthContext, params: MetadataParams) -> ApiResult<()> {
    access::require(db, auth, Permission::AssetUpdate, &[params.id]).await?;
    run(
        db,
        r#"delete from "asset_metadata" where "assetId" = $1::uuid and "key" = $2"#.into(),
        vec![params.id.to_string(), params.key],
    )
    .await
}

pub async fn delete_bulk(db: &mut imora_core::db::Db, auth: &AuthContext, dto: MetadataBulkDelete) -> ApiResult<()> {
    let ids: Vec<Uuid> = dto.items.iter().map(|(asset, _)| *asset).collect();
    access::require(db, auth, Permission::AssetUpdate, &ids).await?;
    for (asset, key) in dto.items {
        run(
            db,
            r#"delete from "asset_metadata" where "assetId" = $1::uuid and "key" = $2"#.into(),
            vec![asset.to_string(), key],
        )
        .await?;
    }
    Ok(())
}
