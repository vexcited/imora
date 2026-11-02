//! `/stacks`, a port of gallery's `StackService` and `StackRepository`.

use serde_json::{Value, json};
use uuid::Uuid;

use imora_core::{
    access::{self, Permission},
    asset_response::{MapOptions, map_asset},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    favorites,
    http::{Dto, Validator},
    socket,
    state::AppState,
};
use imora_js as js;

/// `StackSearchDto`.
pub struct StackSearch {
    pub primary_asset_id: Option<Uuid>,
}

impl Dto for StackSearch {
    fn validate(v: &mut Validator) -> Self {
        Self { primary_asset_id: v.optional_uuid("primaryAssetId") }
    }
}

/// `StackCreateDto`.
pub struct StackCreate {
    pub asset_ids: Vec<Uuid>,
}

impl Dto for StackCreate {
    fn validate(v: &mut Validator) -> Self {
        Self { asset_ids: v.uuid_list_min("assetIds", 2).unwrap_or_default() }
    }
}

/// `StackUpdateDto`.
pub struct StackUpdate {
    pub primary_asset_id: Option<Uuid>,
}

impl Dto for StackUpdate {
    fn validate(v: &mut Validator) -> Self {
        Self { primary_asset_id: v.optional_uuid("primaryAssetId") }
    }
}

/// `UUIDAssetIDParamDto`.
pub struct StackAssetParams {
    pub id: Uuid,
    pub asset_id: Uuid,
}

impl Dto for StackAssetParams {
    fn validate(v: &mut Validator) -> Self {
        Self { id: v.uuid("id"), asset_id: v.uuid("assetId") }
    }
}

/// the `withAssets` subquery, tags only when `with_tags`, `favorite` is the asset's [`favorites::column`].
fn with_assets(with_tags: bool, favorite: &str) -> String {
    let tags = if with_tags {
        r#"(select coalesce(json_agg(agg), '[]') from (select "tag"."id", "tag"."value", "tag"."createdAt", "tag"."updatedAt", "tag"."color", "tag"."parentId" from "tag" inner join "tag_asset" on "tag"."id" = "tag_asset"."tagId" where "tag_asset"."assetId" = "asset"."id") as agg) as "tags", "#
    } else {
        ""
    };
    format!(
        r#"(select coalesce(json_agg(agg), '[]') from (select "asset".*, coalesce((select "asset_video_trim"."duration" from "asset_video_trim" where "asset_video_trim"."assetId" = "asset"."id"), "asset"."duration") as "projectedDuration", {tags}to_json("exifInfo") as "exifInfo", {favorite} from "asset" inner join lateral (select "asset_exif"."assetId", "asset_exif"."autoStackId", "asset_exif"."bitsPerSample", "asset_exif"."city", "asset_exif"."colorspace", "asset_exif"."country", "asset_exif"."dateTimeOriginal", "asset_exif"."description", "asset_exif"."exifImageHeight", "asset_exif"."exifImageWidth", "asset_exif"."exposureTime", "asset_exif"."fileSizeInByte", "asset_exif"."fNumber", "asset_exif"."focalLength", "asset_exif"."fps", "asset_exif"."iso", "asset_exif"."latitude", "asset_exif"."lensModel", "asset_exif"."livePhotoCID", "asset_exif"."longitude", "asset_exif"."make", "asset_exif"."model", "asset_exif"."modifyDate", "asset_exif"."orientation", "asset_exif"."profileDescription", "asset_exif"."projectionType", "asset_exif"."rating", "asset_exif"."state", "asset_exif"."tags", "asset_exif"."timeZone" from "asset_exif" where "asset_exif"."assetId" = "asset"."id") as "exifInfo" on true where "asset"."deletedAt" is null and "asset"."stackId" = "stack"."id" and "asset"."visibility" in ('archive', 'timeline') order by "asset"."fileCreatedAt" asc) as agg) as "assets""#
    )
}

/// `mapStack`: the primary asset first, then the others.
fn map_stack(stack: &Value) -> Value {
    let primary = &stack["primaryAssetId"];
    let assets = stack["assets"].as_array().cloned().unwrap_or_default();
    let options = MapOptions::default();
    let ordered: Vec<Value> = assets
        .iter()
        .filter(|a| &a["id"] == primary)
        .chain(assets.iter().filter(|a| &a["id"] != primary))
        .map(|asset| map_asset(asset, &options))
        .collect();
    json!({ "id": stack["id"], "primaryAssetId": primary, "assets": ordered })
}

async fn by_id(
    db: &mut dyn imora_core::db::Executor,
    id: Uuid,
    with_tags: bool,
    viewer: Uuid,
) -> ApiResult<Option<Value>> {
    let mut sql = Sql::default();
    let favorite = favorites::column(&mut sql, Some(viewer));
    let stack = sql.param(id);
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select "stack".*, {} from "stack" where "id" = {stack}::uuid) as t"#,
        with_assets(with_tags, &favorite)
    ));
    Ok(sql.text(db).await?.map(|text| serde_json::from_str(&text)).transpose()?)
}

/// `findOrFail(() => stackRepository.getById(id), 'Asset stack')`.
async fn find_or_fail(db: &mut imora_core::db::Db, id: Uuid, viewer: Uuid) -> ApiResult<Value> {
    by_id(db, id, true, viewer).await?.ok_or_else(|| ApiError::bad_request("Asset stack not found"))
}

pub async fn search(db: &mut imora_core::db::Db, auth: &AuthContext, dto: StackSearch) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let favorite = favorites::column(&mut sql, Some(auth.user.id));
    let owner = sql.param(auth.user.id);
    let primary = match dto.primary_asset_id {
        Some(id) => format!(r#" and "stack"."primaryAssetId" = {}::uuid"#, sql.param(id)),
        None => String::new(),
    };
    sql.push(&format!(
        r#"select coalesce(json_agg(t), '[]')::text from (select "stack".*, {} from "stack" where "stack"."ownerId" = {owner}::uuid{primary}) as t"#,
        with_assets(false, &favorite)
    ));
    let stacks: Vec<Value> = serde_json::from_str(&sql.text(db).await?.unwrap_or_else(|| "[]".into()))?;
    Ok(stacks.iter().map(map_stack).collect::<Vec<_>>().into())
}

pub async fn create(state: &AppState, auth: &AuthContext, dto: StackCreate) -> ApiResult<Value> {
    let mut db = state.db();
    access::require(&mut db, auth, Permission::AssetUpdate, &dto.asset_ids).await?;
    let owner = auth.user.id;

    let mut tx = db.transaction().await?;
    // stacks whose primary asset is joining are merged into the new one, children included.
    let mut sql = Sql::default();
    let (user, ids) = (sql.param(owner), sql.uuids(&dto.asset_ids));
    sql.push(&format!(
        r#"select "stack"."id", (select coalesce(json_agg(agg), '[]') from (select "asset"."id" from "asset" where "asset"."stackId" = "stack"."id" and "asset"."deletedAt" is null) as agg)::text as "assets" from "stack" where "stack"."ownerId" = {user}::uuid and "stack"."primaryAssetId" = any({ids})"#
    ));
    let merged = sql.text_rows(&mut tx).await?;
    let mut unique: Vec<Uuid> = Vec::new();
    for id in &dto.asset_ids {
        if !unique.contains(id) {
            unique.push(*id);
        }
    }
    let mut stack_ids = Vec::new();
    for row in &merged {
        let Some(Ok(id)) = row.first().cloned().flatten().map(|id| id.parse::<Uuid>()) else { continue };
        stack_ids.push(id);
        let children: Vec<Value> = serde_json::from_str(row.get(1).cloned().flatten().as_deref().unwrap_or("[]"))?;
        for child in children {
            if let Some(Ok(child)) = child["id"].as_str().map(str::parse::<Uuid>)
                && !unique.contains(&child)
            {
                unique.push(child);
            }
        }
    }
    if !stack_ids.is_empty() {
        let mut sql = Sql::default();
        let ids = sql.uuids(&stack_ids);
        sql.push(&format!(r#"delete from "stack" where "id" = any({ids})"#));
        sql.execute(&mut tx).await?;
    }

    let mut sql = Sql::default();
    let (user, primary) = (sql.param(owner), sql.param(dto.asset_ids[0]));
    sql.push(&format!(
        r#"insert into "stack" ("ownerId", "primaryAssetId") values ({user}::uuid, {primary}::uuid) returning "id"::text"#
    ));
    let id: Uuid = sql
        .text(&mut tx)
        .await?
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| ApiError::internal("stack insert returned no id"))?;

    let mut sql = Sql::default();
    let (stack, now, ids) = (sql.param(id), sql.param(js::iso(jiff::Timestamp::now())), sql.uuids(&unique));
    sql.push(&format!(
        r#"update "asset" set "stackId" = {stack}::uuid, "updatedAt" = {now}::timestamptz where "id" = any({ids})"#
    ));
    sql.execute(&mut tx).await?;

    let stack = by_id(&mut tx, id, false, owner).await?.ok_or_else(|| ApiError::internal("stack vanished"))?;
    tx.commit().await?;

    socket::events::stack_updated(state, owner);
    Ok(map_stack(&stack))
}

pub async fn get(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Value> {
    access::require(db, auth, Permission::StackRead, &[id]).await?;
    let stack = find_or_fail(db, id, auth.user.id).await?;
    Ok(map_stack(&stack))
}

pub async fn update(state: &AppState, auth: &AuthContext, id: Uuid, dto: StackUpdate) -> ApiResult<Value> {
    let mut db = state.db();
    access::require(&mut db, auth, Permission::StackUpdate, &[id]).await?;
    let stack = find_or_fail(&mut db, id, auth.user.id).await?;
    if let Some(primary) = dto.primary_asset_id {
        let primary = primary.to_string();
        let assets = stack["assets"].as_array().cloned().unwrap_or_default();
        if assets.iter().all(|asset| asset["id"].as_str() != Some(&primary)) {
            return Err(ApiError::bad_request("Primary asset must be in the stack"));
        }
    }

    let mut sql = Sql::default();
    let favorite = favorites::column(&mut sql, Some(auth.user.id));
    let set_id = sql.param(id);
    let primary = match dto.primary_asset_id {
        Some(primary) => format!(r#", "primaryAssetId" = {}::uuid"#, sql.param(primary)),
        None => String::new(),
    };
    let target = sql.param(id);
    sql.push(&format!(
        r#"with "updated" as (update "stack" set "id" = {set_id}::uuid{primary} where "id" = {target}::uuid returning "stack".*, {}) select row_to_json("updated")::text from "updated""#,
        with_assets(true, &favorite)
    ));
    let updated: Value =
        serde_json::from_str(&sql.text(&mut db).await?.ok_or_else(|| ApiError::internal("no result"))?)?;

    socket::events::stack_updated(state, auth.user.id);
    Ok(map_stack(&updated))
}

pub async fn delete(state: &AppState, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    let mut db = state.db();
    access::require(&mut db, auth, Permission::StackDelete, &[id]).await?;
    let mut sql = Sql::default();
    let stack = sql.param(id);
    sql.push(&format!(r#"delete from "stack" where "id" = {stack}::uuid"#));
    sql.execute(&mut db).await?;
    socket::events::stack_updated(state, auth.user.id);
    Ok(())
}

pub async fn delete_all(state: &AppState, auth: &AuthContext, ids: Vec<Uuid>) -> ApiResult<()> {
    let mut db = state.db();
    access::require(&mut db, auth, Permission::StackDelete, &ids).await?;
    // kysely renders an empty `in ()` for no ids, which postgres rejects.
    if ids.is_empty() {
        return Err(ApiError::internal("syntax error at or near \")\""));
    }
    let mut sql = Sql::default();
    let list = sql.uuids(&ids);
    sql.push(&format!(r#"delete from "stack" where "id" = any({list})"#));
    sql.execute(&mut db).await?;
    socket::events::stack_updated(state, auth.user.id);
    Ok(())
}

pub async fn remove_asset(state: &AppState, auth: &AuthContext, params: StackAssetParams) -> ApiResult<()> {
    let mut db = state.db();
    access::require(&mut db, auth, Permission::StackUpdate, &[params.id]).await?;

    let mut sql = Sql::default();
    let asset = sql.param(params.asset_id);
    sql.push(&format!(
        r#"select "stackId"::text, "stack"."primaryAssetId"::text from "asset" left join "stack" on "stack"."id" = "asset"."stackId" where "asset"."id" = {asset}::uuid"#
    ));
    let row = sql.text_rows(&mut db).await?.into_iter().next();
    let (stack_id, primary) = match row {
        Some(row) => (row.first().cloned().flatten(), row.get(1).cloned().flatten()),
        None => (None, None),
    };
    if stack_id.as_deref() != Some(params.id.to_string().as_str()) {
        return Err(ApiError::bad_request("Asset not in stack"));
    }
    if primary.as_deref() == Some(params.asset_id.to_string().as_str()) {
        return Err(ApiError::bad_request("Cannot remove stack's primary asset"));
    }

    let mut sql = Sql::default();
    let asset = sql.param(params.asset_id);
    sql.push(&format!(r#"update "asset" set "stackId" = null where "id" = {asset}::uuid"#));
    sql.execute(&mut db).await?;
    socket::events::stack_updated(state, auth.user.id);
    Ok(())
}
