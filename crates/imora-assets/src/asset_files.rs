//! `/asset-files`, a port of gallery's `AssetFileService`.

use std::collections::HashSet;

use serde_json::{Value, json};
use uuid::Uuid;

use imora_core::{
    access::{self, Permission, asset_owner},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    jobs::JobItem,
    state::AppState,
};

const FILE_TYPES: [&str; 5] = ["fullsize", "preview", "thumbnail", "sidecar", "encoded_video"];

/// `AssetFileSearchDto`.
pub struct AssetFileSearch {
    asset_id: Uuid,
    kind: Option<String>,
    is_edited: Option<bool>,
    is_progressive: Option<bool>,
    is_transparent: Option<bool>,
}

impl Dto for AssetFileSearch {
    fn validate(v: &mut Validator) -> Self {
        Self {
            asset_id: v.uuid("assetId"),
            kind: v.optional_enum("type", &FILE_TYPES),
            is_edited: v.optional_stringbool("isEdited"),
            is_progressive: v.optional_stringbool("isProgressive"),
            is_transparent: v.optional_stringbool("isTransparent"),
        }
    }
}

/// the row with its dates as javascript prints them.
const COLUMNS: &str = r#""id", "assetId", "path", "type", "isEdited", "isProgressive", "isTransparent", to_char("createdAt" at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') as "createdAt", to_char("updatedAt" at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') as "updatedAt""#;

/// `mapAssetFile`, the path only for the owner.
fn map_file(file: &Value, include_path: bool) -> Value {
    let mut out = serde_json::Map::new();
    out.insert("id".into(), file["id"].clone());
    out.insert("createdAt".into(), file["createdAt"].clone());
    out.insert("updatedAt".into(), file["updatedAt"].clone());
    out.insert("type".into(), file["type"].clone());
    if include_path {
        out.insert("path".into(), file["path"].clone());
    }
    out.insert("isEdited".into(), file["isEdited"].clone());
    out.insert("isProgressive".into(), file["isProgressive"].clone());
    out.insert("isTransparent".into(), file["isTransparent"].clone());
    Value::Object(out)
}

async fn find(db: &mut imora_core::db::Db, id: Uuid) -> ApiResult<Option<Value>> {
    let mut sql = Sql::default();
    let file = sql.param(id);
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select {COLUMNS} from "asset_file" where "id" = {file}::uuid) as t"#
    ));
    Ok(sql.json_rows(db).await?.into_iter().next())
}

/// `findOrFail(() => assetFileRepository.get(id), 'Asset file')`.
async fn find_or_fail(db: &mut imora_core::db::Db, id: Uuid) -> ApiResult<Value> {
    find(db, id).await?.ok_or_else(|| ApiError::bad_request("Asset file not found"))
}

pub async fn search(db: &mut imora_core::db::Db, auth: &AuthContext, dto: AssetFileSearch) -> ApiResult<Value> {
    access::require(db, auth, Permission::AssetRead, &[dto.asset_id]).await?;
    // shared viewers read the files without the owner's storage paths.
    let elevated = auth.session.as_ref().is_some_and(|s| s.has_elevated_permission);
    let owned = asset_owner(db, auth.user.id, &HashSet::from([dto.asset_id]), elevated).await?;
    let include_path = owned.contains(&dto.asset_id);

    let mut sql = Sql::default();
    let mut conditions = vec![format!(r#""assetId" = {}::uuid"#, sql.param(dto.asset_id))];
    if let Some(kind) = &dto.kind {
        conditions.push(format!(r#""type" = {}"#, sql.param(kind)));
    }
    for (column, value) in
        [("isEdited", dto.is_edited), ("isProgressive", dto.is_progressive), ("isTransparent", dto.is_transparent)]
    {
        if let Some(value) = value {
            conditions.push(format!(r#""{column}" = {}::bool"#, sql.param(value)));
        }
    }
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select {COLUMNS} from "asset_file" where {}) as t"#,
        conditions.join(" and ")
    ));
    let files = sql.json_rows(db).await?;
    Ok(files.iter().map(|file| map_file(file, include_path)).collect::<Vec<_>>().into())
}

pub async fn get(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Value> {
    access::require(db, auth, Permission::AssetFileRead, &[id]).await?;
    Ok(map_file(&find_or_fail(db, id).await?, true))
}

/// `AssetFileService.download`: the path of the file to send.
pub async fn download(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<String> {
    access::require(db, auth, Permission::AssetFileDownload, &[id]).await?;
    let file = find_or_fail(db, id).await?;
    Ok(file["path"].as_str().unwrap_or_default().to_string())
}

pub async fn delete(state: &AppState, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    let db = &mut state.db();
    access::require(db, auth, Permission::AssetFileDelete, &[id]).await?;
    let file = find_or_fail(db, id).await?;
    if file["type"] == "sidecar" {
        return Err(ApiError::bad_request("Sidecar files cannot be deleted"));
    }
    let mut sql = Sql::default();
    let file_id = sql.param(id);
    sql.push(&format!(r#"delete from "asset_file" where "id" = {file_id}::uuid"#));
    sql.execute(db).await?;
    crate::queue(state, vec![JobItem::new("FileDelete", json!({ "files": [file["path"]] }))]).await
}
