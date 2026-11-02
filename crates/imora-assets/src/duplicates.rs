//! `/duplicates`, a port of gallery's `DuplicateService` and `DuplicateRepository`.

use std::collections::HashSet;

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
    jobs::JobItem,
    state::AppState,
    system_config::SystemConfig,
};
use imora_js as js;

use crate::{distinct_locked, queue, set_assets};

/// one group of `DuplicateResolveDto`.
pub struct ResolveGroup {
    duplicate_id: Uuid,
    keep: Vec<Uuid>,
    trash: Vec<Uuid>,
}

/// `DuplicateResolveDto`.
pub struct Resolve {
    groups: Vec<ResolveGroup>,
}

impl Dto for Resolve {
    fn validate(v: &mut Validator) -> Self {
        let groups = v
            .object_list("groups", false, 1, |item| ResolveGroup {
                duplicate_id: item.uuid("duplicateId"),
                keep: item.uuid_list("keepAssetIds", false).unwrap_or_default(),
                trash: item.uuid_list("trashAssetIds", false).unwrap_or_default(),
            })
            .unwrap_or_default();
        Self { groups }
    }
}

/// the asset of a duplicate group as `duplicateRepository.get` aggregates it, `favorite` is the asset's
/// [`favorites::column`].
fn group_assets(favorite: &str) -> String {
    format!(
        r#"json_agg("asset2" order by "asset"."localDateTime" asc) as "assets" from "asset" inner join lateral (select "asset".*, coalesce((select "asset_video_trim"."duration" from "asset_video_trim" where "asset_video_trim"."assetId" = "asset"."id"), "asset"."duration") as "projectedDuration", {favorite}, to_json("asset_exif") as "exifInfo", (select coalesce(json_agg(agg), '[]') from (select "tag"."id", "tag"."value", "tag"."createdAt", "tag"."updatedAt", "tag"."color", "tag"."parentId" from "tag" inner join "tag_asset" on "tag"."id" = "tag_asset"."tagId" where "tag_asset"."assetId" = "asset"."id") as agg) as "tags" from "asset_exif" where "asset_exif"."assetId" = "asset"."id") as "asset2" on true where "asset"."visibility" in ('archive', 'timeline')"#
    )
}

/// javascript truthiness of a json value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// `suggestDuplicateKeepAssetIds`: the largest file, the richest exif among equals.
fn suggest(assets: &[Value]) -> Vec<Value> {
    let size = |asset: &Value| asset["exifInfo"]["fileSizeInByte"].as_f64().unwrap_or(0.0);
    let exif_count =
        |asset: &Value| asset["exifInfo"].as_object().map_or(0, |exif| exif.values().filter(|v| truthy(v)).count());
    let mut sorted: Vec<&Value> = assets.iter().collect();
    sorted.sort_by(|a, b| size(a).total_cmp(&size(b)));
    let Some(largest) = sorted.last().map(|asset| size(asset)) else { return Vec::new() };
    let mut largest: Vec<&Value> = sorted.into_iter().filter(|asset| size(asset) == largest).collect();
    if largest.len() >= 2 {
        largest.sort_by_key(|asset| exif_count(asset));
    }
    largest.last().map(|asset| vec![asset["id"].clone()]).unwrap_or_default()
}

/// `getDuplicates`, singleton groups are cleared first.
pub async fn list(db: &mut imora_core::db::Db, auth: &AuthContext) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let (user, one) = (sql.param(auth.user.id), sql.param(1));
    sql.push(&format!(
        r#"with "singletons" as (select "duplicateId" from "asset" where "ownerId" = {user}::uuid and "duplicateId" is not null and "deletedAt" is null and "stackId" is null group by "duplicateId" having count("id") = {one}::int8) update "asset" set "duplicateId" = null from "singletons" where "asset"."duplicateId" = "singletons"."duplicateId""#
    ));
    sql.execute(db).await?;

    let mut sql = Sql::default();
    let favorite = favorites::column(&mut sql, Some(auth.user.id));
    let (user, one) = (sql.param(auth.user.id), sql.param(1));
    sql.push(&format!(
        r#"select row_to_json(t)::text from (with "duplicates" as (select "asset"."duplicateId", {} and "asset"."ownerId" = {user}::uuid and "asset"."duplicateId" is not null and "asset"."deletedAt" is null and "asset"."stackId" is null group by "asset"."duplicateId") select * from "duplicates" where json_array_length("assets") > {one}::int4) as t"#,
        group_assets(&favorite)
    ));
    let options = MapOptions::default();
    let groups = sql.json_rows(db).await?;
    Ok(groups
        .iter()
        .map(|group| {
            let assets: Vec<Value> = group["assets"]
                .as_array()
                .map(|list| list.iter().map(|asset| map_asset(asset, &options)).collect())
                .unwrap_or_default();
            let suggested = suggest(&assets);
            json!({ "duplicateId": group["duplicateId"], "assets": assets, "suggestedKeepAssetIds": suggested })
        })
        .collect::<Vec<_>>()
        .into())
}

/// `DuplicateService.delete`: the group is dismissed, its photos stay.
pub async fn dismiss(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    access::require(db, auth, Permission::DuplicateDelete, &[id]).await?;
    let mut sql = Sql::default();
    let (user, duplicate) = (sql.param(auth.user.id), sql.param(id));
    sql.push(&format!(
        r#"update "asset" set "duplicateId" = null where "ownerId" = {user}::uuid and "duplicateId" = {duplicate}::uuid"#
    ));
    sql.execute(db).await?;
    Ok(())
}

pub async fn dismiss_all(db: &mut imora_core::db::Db, auth: &AuthContext, ids: Vec<Uuid>) -> ApiResult<()> {
    access::require(db, auth, Permission::DuplicateDelete, &ids).await?;
    if ids.is_empty() {
        return Ok(());
    }
    let mut sql = Sql::default();
    let (user, list) = (sql.param(auth.user.id), sql.uuids(&ids));
    sql.push(&format!(
        r#"update "asset" set "duplicateId" = null where "ownerId" = {user}::uuid and "duplicateId" = any({list})"#
    ));
    sql.execute(db).await?;
    Ok(())
}

/// `DuplicateService.resolve`, one result per group, a failed group does not stop the others.
pub async fn resolve(state: &AppState, auth: &AuthContext, dto: Resolve) -> ApiResult<Value> {
    let mut db = state.db();
    let ids: Vec<Uuid> = dto.groups.iter().map(|group| group.duplicate_id).collect();
    access::require(&mut db, auth, Permission::DuplicateDelete, &ids).await?;
    let mut results = Vec::new();
    for group in &dto.groups {
        match resolve_group(state, auth, group).await {
            Ok(result) => results.push(result),
            Err(error) => {
                tracing::error!("Error resolving duplicate group {}: {error:?}", group.duplicate_id);
                results.push(json!({ "id": group.duplicate_id, "success": false, "error": "unknown" }));
            }
        }
    }
    Ok(results.into())
}

fn failure(id: Uuid, error: &str, message: &str) -> Value {
    json!({ "id": id, "success": false, "error": error, "errorMessage": message })
}

async fn resolve_group(state: &AppState, auth: &AuthContext, group: &ResolveGroup) -> ApiResult<Value> {
    let db = &mut state.db();
    let id = group.duplicate_id;
    let mut sql = Sql::default();
    let favorite = favorites::column(&mut sql, Some(auth.user.id));
    let (owner, duplicate) = (sql.param(auth.user.id), sql.param(id));
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select "asset"."duplicateId", {} and "asset"."ownerId" = {owner}::uuid and "asset"."duplicateId" = {duplicate}::uuid and "asset"."deletedAt" is null and "asset"."stackId" is null group by "asset"."duplicateId") as t"#,
        group_assets(&favorite)
    ));
    let Some(found) = sql.json_rows(db).await?.into_iter().next() else {
        return Ok(json!({ "id": id, "success": false, "error": "not_found" }));
    };
    let assets = found["assets"].as_array().cloned().unwrap_or_default();
    let in_group: Vec<Uuid> = assets.iter().filter_map(|a| a["id"].as_str()?.parse().ok()).collect();
    let members: HashSet<Uuid> = in_group.iter().copied().collect();
    let keep: Vec<Uuid> = group.keep.iter().copied().filter(|id| members.contains(id)).collect();
    let trash: Vec<Uuid> = group.trash.iter().copied().filter(|id| members.contains(id)).collect();
    for asset in &in_group {
        if keep.contains(asset) && trash.contains(asset) {
            return Ok(failure(id, "validation", "An asset cannot be in both keepAssetIds and trashAssetIds"));
        }
        if !keep.contains(asset) && !trash.contains(asset) {
            return Ok(failure(id, "validation", "Every asset must be in either keepAssetIds or trashAssetIds"));
        }
    }
    if !trash.is_empty() {
        let allowed = access::check(db, auth, Permission::AssetDelete, &trash.iter().copied().collect()).await?;
        if allowed.len() != trash.len() {
            return Ok(failure(id, "no_permission", "No permission to delete assets"));
        }
    }

    // the keeper follows the group into spaces the user edits, which imora does not have.
    if !keep.is_empty() {
        let mut sql = Sql::default();
        let (list, user) = (sql.uuids(&in_group), sql.param(auth.user.id));
        sql.push(&format!(
            r#"select distinct "shared_space_asset"."spaceId" from "shared_space_asset" inner join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_asset"."spaceId" where "shared_space_asset"."assetId" = any({list}) and "shared_space_member"."userId" = {user}::uuid and "shared_space_member"."role" in ('owner', 'editor')"#
        ));
        if !sql.uuids_column(db).await?.is_empty() {
            return Err(ApiError::internal("resolving duplicates in shared spaces is not implemented"));
        }
    }

    if keep.len() == 1 && !trash.is_empty() {
        // other users' favorites of the trashed copies, the owner's rides on the keeper's column.
        favorites::merge_onto(db, keep[0], &trash).await?;
        merge_into_keeper(state, db, auth, &assets, &in_group, &keep).await?;
    } else if !keep.is_empty() {
        set_assets(db, &keep, &[("duplicateId", None, "::uuid")]).await?;
    }

    if !trash.is_empty() {
        let force = !SystemConfig::load_cached(db).await?.trash.enabled;
        set_assets(
            db,
            &trash,
            &[
                ("deletedAt", Some(js::iso(jiff::Timestamp::now())), "::timestamptz"),
                ("status", Some(if force { "deleted" } else { "trashed" }.into()), "::assets_status_enum"),
                ("duplicateId", None, "::uuid"),
            ],
        )
        .await?;
        if force {
            queue(state, vec![JobItem::new("AssetEmptyTrash", json!({}))]).await?;
        } else {
            imora_core::socket::events::assets_trashed(state, auth.user.id, &trash);
            imora_core::stacks::promote_trashed_covers(db, &trash).await?;
        }
    }

    // checksum tombstones keep the mobile app from uploading the trashed copies again.
    if !trash.is_empty() && !keep.is_empty() {
        let mut sql = Sql::default();
        let (keeper, user, list) = (sql.param(keep[0]), sql.param(auth.user.id), sql.uuids(&trash));
        sql.push(&format!(
            r#"insert into "asset_duplicate_checksum" ("assetId", "ownerId", "checksum") select {keeper}::uuid, {user}::uuid, "checksum" from "asset" where "id" = any({list}) on conflict ("ownerId", "checksum") do update set "assetId" = "excluded"."assetId""#
        ));
        if let Err(error) = sql.try_execute(db).await {
            tracing::error!("Failed to create checksum tombstones for duplicate group {id}: {error}");
        }
    }
    Ok(json!({ "id": id, "success": true }))
}

/// `getSyncMergeResult` and its writes: the keeper takes the group's favorite, visibility, best
/// rating, description lines, a shared location, albums and tags.
async fn merge_into_keeper(
    state: &AppState,
    db: &mut imora_core::db::Db,
    auth: &AuthContext,
    assets: &[Value],
    in_group: &[Uuid],
    keep: &[Uuid],
) -> ApiResult<()> {
    let favorite = assets.iter().any(|asset| asset["isFavorite"] == true);
    let visibility = ["archive", "timeline"].into_iter().find(|level| assets.iter().any(|a| a["visibility"] == *level));
    let rating = assets.iter().filter_map(|a| a["exifInfo"]["rating"].as_i64()).max().filter(|r| *r > 0);

    let mut seen = HashSet::new();
    let mut lines = Vec::new();
    for asset in assets {
        let Some(text) = asset["exifInfo"]["description"].as_str() else { continue };
        for line in text.split('\n') {
            let line = js::trim(line.strip_suffix('\r').unwrap_or(line));
            if !line.is_empty() && seen.insert(line.to_string()) {
                lines.push(line.to_string());
            }
        }
    }
    let description = (!lines.is_empty()).then(|| lines.join("\n"));

    let unique = |key: &str| {
        let values: Vec<f64> =
            assets.iter().filter_map(|a| a["exifInfo"][key].as_f64()).filter(|v| v.is_finite()).collect();
        let first = *values.first()?;
        values.iter().all(|v| *v == first).then_some(first)
    };
    let location = unique("latitude").zip(unique("longitude"));

    // albums the group's photos are in, among the user's albums.
    let mut sql = Sql::default();
    let (user, list) = (sql.param(auth.user.id), sql.uuids(in_group));
    sql.push(&format!(
        r#"select "album"."id"::text from "album" inner join "album_asset" on "album_asset"."albumId" = "album"."id" where exists (select from "album_user" where "album_user"."albumId" = "album"."id" and "album_user"."userId" = {user}::uuid) and "album_asset"."assetId" = any({list}) and "album"."deletedAt" is null"#
    ));
    let mut albums: Vec<Uuid> = Vec::new();
    for row in sql.text_rows(db).await? {
        if let Some(Ok(album)) = row.into_iter().next().flatten().map(|id| id.parse::<Uuid>())
            && !albums.contains(&album)
        {
            albums.push(album);
        }
    }

    let mut tag_ids: Vec<Uuid> = Vec::new();
    let mut tag_values: Vec<String> = Vec::new();
    for tag in assets.iter().flat_map(|asset| asset["tags"].as_array().cloned().unwrap_or_default()) {
        if let Some(Ok(id)) = tag["id"].as_str().map(str::parse::<Uuid>)
            && !tag_ids.contains(&id)
        {
            tag_ids.push(id);
        }
        if let Some(value) = tag["value"].as_str().filter(|v| !v.is_empty())
            && !tag_values.iter().any(|v| v == value)
        {
            tag_values.push(value.to_string());
        }
    }

    if !albums.is_empty() {
        let allowed_albums =
            access::check(db, auth, Permission::AlbumAssetCreate, &albums.iter().copied().collect()).await?;
        let allowed_assets = access::check(db, auth, Permission::AssetShare, &keep.iter().copied().collect()).await?;
        if !allowed_albums.is_empty() && !allowed_assets.is_empty() {
            for album in albums.iter().filter(|a| allowed_albums.contains(a)) {
                for asset in keep.iter().filter(|a| allowed_assets.contains(a)) {
                    let mut sql = Sql::default();
                    let (album_param, asset_param) = (sql.param(album), sql.param(asset));
                    sql.push(&format!(
                        r#"insert into "album_asset" ("albumId", "assetId") values ({album_param}::uuid, {asset_param}::uuid) on conflict ("albumId", "assetId") do nothing"#
                    ));
                    sql.execute(db).await?;
                    let mut sql = Sql::default();
                    let (album_param, asset_param) = (sql.param(album), sql.param(asset));
                    sql.push(&format!(
                        r#"delete from "album_space_asset" where "album_space_asset"."albumId" = {album_param}::uuid and "album_space_asset"."assetId" = {asset_param}::uuid"#
                    ));
                    sql.execute(db).await?;
                }
            }
        }
    }

    // `hasTagUpdate` counts the group's tags, allowed or not.
    let tagged = !tag_ids.is_empty();
    if !tag_ids.is_empty() {
        let allowed = access::check(db, auth, Permission::TagAsset, &tag_ids.iter().copied().collect()).await?;
        if !allowed.is_empty() {
            let allowed: Vec<Uuid> = tag_ids.iter().copied().filter(|t| allowed.contains(t)).collect();
            for asset in keep {
                let mut sql = Sql::default();
                let asset_param = sql.param(asset);
                sql.push(&format!(r#"delete from "tag_asset" where "assetId" = {asset_param}::uuid"#));
                sql.execute(db).await?;
                for tag in &allowed {
                    let mut sql = Sql::default();
                    let (tag_param, asset_param) = (sql.param(tag), sql.param(asset));
                    sql.push(&format!(
                        r#"insert into "tag_asset" ("tagId", "assetId") values ({tag_param}::uuid, {asset_param}::uuid) on conflict do nothing"#
                    ));
                    sql.execute(db).await?;
                }
            }
            let mut sql = Sql::default();
            let values = sql.param(format!(
                "{{{}}}",
                tag_values
                    .iter()
                    .map(|v| format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\"")))
                    .collect::<Vec<_>>()
                    .join(",")
            ));
            let locked = distinct_locked(&mut sql, &["tags"]);
            let list = sql.uuids(keep);
            sql.push(&format!(
                r#"update "asset_exif" set "tags" = {values}::character varying[], "lockedProperties" = {locked} where "assetId" = any({list})"#
            ));
            sql.execute(db).await?;
        }
    }

    // `updateAllExif` with its keys sorted, as they end up in `lockedProperties`.
    let mut writes: Vec<(&str, String, &str)> = Vec::new();
    if let Some(rating) = rating {
        writes.push(("rating", rating.to_string(), "::integer"));
    }
    if let Some(description) = &description {
        writes.push(("description", description.clone(), ""));
    }
    if let Some((latitude, longitude)) = location {
        writes.push(("latitude", latitude.to_string(), "::float8"));
        writes.push(("longitude", longitude.to_string(), "::float8"));
    }
    let exif_changed = !writes.is_empty();
    if exif_changed {
        let mut locked: Vec<&str> = writes.iter().map(|(column, _, _)| *column).collect();
        locked.sort_unstable();
        let mut sql = Sql::default();
        let mut sets: Vec<String> =
            writes.iter().map(|(column, value, cast)| format!(r#""{column}" = {}{cast}"#, sql.param(value))).collect();
        sets.push(format!(r#""lockedProperties" = {}"#, distinct_locked(&mut sql, &locked)));
        let list = sql.uuids(keep);
        sql.push(&format!(r#"update "asset_exif" set {} where "assetId" = any({list})"#, sets.join(", ")));
        sql.execute(db).await?;
    }
    if exif_changed || tagged {
        queue(state, keep.iter().map(|id| JobItem::new("SidecarWrite", json!({ "id": id }))).collect()).await?;
    }

    let mut sets = vec![("duplicateId", None, "::uuid"), ("isFavorite", Some(favorite.to_string()), "::boolean")];
    if let Some(visibility) = visibility {
        sets.push(("visibility", Some(visibility.to_string()), "::asset_visibility_enum"));
    }
    set_assets(db, keep, &sets).await
}
