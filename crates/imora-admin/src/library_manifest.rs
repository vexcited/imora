//! `GET /admin/users/:id/library-manifest`, gallery's `LibraryManifestService`: a user's own, active
//! and untrashed originals, a thousand per page, with the albums they own.

use serde_json::{Map, Value, json};
use uuid::Uuid;

use imora_core::{
    db::raw::{Sql, iso_sql},
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
};

const PAGE_SIZE: usize = 1000;
const SCHEMA_VERSION: u32 = 1;

/// `LibraryManifestQueryDto`.
pub struct ManifestQuery {
    cursor: Option<Uuid>,
}

impl Dto for ManifestQuery {
    fn validate(v: &mut Validator) -> Self {
        Self { cursor: v.optional_uuid("cursor") }
    }
}

pub async fn manifest(db: &mut imora_core::db::Db, id: Uuid, query: ManifestQuery) -> ApiResult<Value> {
    let user =
        imora_core::db::User::find(db, id).await?.ok_or_else(|| ApiError::not_found_message("User not found"))?;

    // `getOwnedManifestAssets`, one row more than a page to tell whether another follows.
    let mut sql = Sql::default();
    let owner = sql.param(id);
    let after = query.cursor.map(|cursor| format!(r#" and "asset"."id" > {}::uuid"#, sql.param(cursor)));
    sql.push(&format!(
        r#"select "asset"."id", json_build_object(
            'assetId', "asset"."id",
            'objectKey', "asset"."originalPath",
            'originalFileName', "asset"."originalFileName",
            'checksum', encode("asset"."checksum", 'base64'),
            'checksumAlgorithm', "asset"."checksumAlgorithm",
            'size', "asset_exif"."fileSizeInByte",
            'type', "asset"."type",
            'fileCreatedAt', {created},
            'fileModifiedAt', {modified})::text
          from "asset" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id"
          where "asset"."ownerId" = {owner}::uuid and "asset"."deletedAt" is null and "asset"."status" = 'active'
            and "asset"."libraryId" is null and "asset"."isExternal" = false{after}
          order by "asset"."id" limit {limit}"#,
        created = iso_sql(r#""asset"."fileCreatedAt""#),
        modified = iso_sql(r#""asset"."fileModifiedAt""#),
        after = after.unwrap_or_default(),
        limit = PAGE_SIZE + 1,
    ));
    let mut rows = sql.text_rows(db).await?;
    let more = rows.len() > PAGE_SIZE;
    rows.truncate(PAGE_SIZE);
    let ids: Vec<Uuid> = rows.iter().filter_map(|row| row[0].as_deref()?.parse().ok()).collect();

    // `getOwnedNames`, without the statistics the manifest leaves out.
    let mut sql = Sql::default();
    let owner = sql.param(id);
    sql.push(&format!(
        r#"select json_build_object('id', "album"."id", 'name', "album"."albumName")::text from "album"
          where exists (select from "album_user" where "album_user"."albumId" = "album"."id"
              and "album_user"."userId" = {owner}::uuid and "album_user"."role" = 'owner')
            and "album"."deletedAt" is null"#
    ));
    let albums = sql.json_rows(db).await?;

    // `getOwnedAlbumIdsForAssets`.
    let mut album_ids: std::collections::HashMap<String, Value> = std::collections::HashMap::new();
    if !ids.is_empty() {
        let mut sql = Sql::default();
        let owner = sql.param(id);
        let assets = sql.uuids(&ids);
        sql.push(&format!(
            r#"select "album_asset"."assetId", array_to_json(array_agg("album_asset"."albumId"))::text
              from "album_asset" inner join "album" on "album"."id" = "album_asset"."albumId"
              where exists (select from "album_user" where "album_user"."albumId" = "album"."id"
                  and "album_user"."role" = 'owner' and "album_user"."userId" = {owner}::uuid)
                and "album"."deletedAt" is null and "album_asset"."assetId" = any({assets})
              group by "album_asset"."assetId""#
        ));
        for row in sql.text_rows(db).await? {
            if let [Some(asset), Some(albums)] = row.as_slice() {
                album_ids.insert(asset.clone(), serde_json::from_str(albums)?);
            }
        }
    }

    let mut assets = Vec::with_capacity(rows.len());
    for row in &rows {
        let (Some(asset_id), Some(text)) = (&row[0], &row[1]) else { continue };
        let mut asset: Map<String, Value> = serde_json::from_str(text)?;
        asset.insert("albumIds".into(), album_ids.remove(asset_id).unwrap_or_else(|| json!([])));
        assets.push(Value::Object(asset));
    }

    Ok(json!({
        "manifestSchemaVersion": SCHEMA_VERSION,
        "generatedAt": imora_js::iso(jiff::Timestamp::now()),
        "owner": { "id": user.id, "email": user.email },
        "albums": albums,
        "assets": assets,
        "nextCursor": if more { ids.last().map(Uuid::to_string) } else { None },
    }))
}
