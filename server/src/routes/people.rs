use axum::{
    Router,
    extract::{Request, State},
    response::Response,
    routing::get,
};

use crate::{
    auth::{Auth, perm},
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::Id,
    media::{self, PRIVATE_WITHOUT_CACHE, SendFile, send_file},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/{id}/thumbnail", get(thumbnail))
}

const DENIED: &str = "Not found or no person.read access";

/// `getThumbnail`: owners and viewers through a space, never a crop of a locked photo
/// unless the owner unlocked their session.
async fn thumbnail(
    State(state): State<AppState>,
    auth: Auth<perm::PersonRead>,
    Id(id): Id,
    request: Request,
) -> ApiResult<Response> {
    let mut db = state.db();
    let user = auth.user.id;

    let mut sql = Sql::default();
    let (group, owner) = (sql.param(id), sql.param(user));
    sql.push(&format!(
        r#"select "person"."personGroupId" from "person" where "person"."personGroupId" = {group}::uuid and "person"."ownerId" = {owner}::uuid"#
    ));
    let is_owner = !sql.uuids_column(&mut db).await?.is_empty();

    if !is_owner {
        let mut sql = Sql::default();
        let group = sql.param(id);
        let user = sql.param(user);
        sql.push(&format!(
            r#"select "person"."personGroupId" from "person" where "person"."personGroupId" = {group}::uuid and exists (
              select from "asset_face"
              inner join "asset" on "asset"."id" = "asset_face"."assetId" and "asset"."deletedAt" is null
                and "asset"."visibility" in ('archive', 'timeline')
              where "asset_face"."personGroupId" = "person"."personGroupId" and "asset_face"."deletedAt" is null
                and "asset_face"."isVisible" is true
                and (
                  exists (select 1 from "shared_space_asset"
                    inner join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_asset"."spaceId"
                    where "shared_space_member"."userId" = {user}::uuid and "shared_space_asset"."assetId" = "asset"."id")
                  or exists (select 1 from "shared_space_library"
                    inner join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_library"."spaceId"
                    where "shared_space_member"."userId" = {user}::uuid and "shared_space_library"."libraryId" = "asset"."libraryId")
                  or exists (select 1 from "shared_space_album"
                    inner join "album_asset" on "album_asset"."albumId" = "shared_space_album"."albumId"
                    inner join "album" on "album"."id" = "shared_space_album"."albumId" and "album"."deletedAt" is null
                    inner join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_album"."spaceId"
                    where "shared_space_member"."userId" = {user}::uuid and "album_asset"."assetId" = "asset"."id")
                  or exists (select 1 from "shared_space_album"
                    inner join "album_space_asset" on "album_space_asset"."albumId" = "shared_space_album"."albumId"
                      and "album_space_asset"."spaceId" = "shared_space_album"."spaceId"
                    inner join "album" on "album"."id" = "shared_space_album"."albumId" and "album"."deletedAt" is null
                    inner join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_album"."spaceId"
                    where "shared_space_member"."userId" = {user}::uuid and "album_space_asset"."assetId" = "asset"."id")
                )
            )"#
        ));
        if sql.uuids_column(&mut db).await?.is_empty() {
            return Err(ApiError::bad_request(DENIED));
        }
    }

    let elevated = auth.session.as_ref().is_some_and(|s| s.has_elevated_permission);
    if !(is_owner && elevated) {
        let mut sql = Sql::default();
        let group = sql.param(id);
        sql.push(&format!(
            r#"select "person"."personGroupId" from "person"
            left join "asset_face" on "asset_face"."id" = "person"."faceAssetId"
            left join "asset" on "asset"."id" = "asset_face"."assetId"
            where "person"."personGroupId" = {group}::uuid and ("asset"."visibility" is null or "asset"."visibility" != 'locked')"#
        ));
        if sql.uuids_column(&mut db).await?.is_empty() {
            return Err(ApiError::bad_request(DENIED));
        }
    }

    let mut sql = Sql::default();
    let group = sql.param(id);
    sql.push(&format!(
        r#"select "thumbnailPath" from "person" where "person"."personGroupId" = {group}::uuid limit 1"#
    ));
    let path = sql.text(&mut db).await?.filter(|p| !p.is_empty()).ok_or_else(ApiError::not_found)?;
    let options = SendFile {
        content_type: Some(media::lookup(&path)),
        cache_control: PRIVATE_WITHOUT_CACHE,
        file_name: None,
        disposition: "inline",
    };
    send_file(std::path::Path::new(&path), request, options).await
}
