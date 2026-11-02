use uuid::Uuid;

use crate::{
    auth::AuthContext,
    db::{Db, raw::Sql},
    error::{ApiError, ApiResult},
};

/// `isFavoriteForUser`, the only key `mapAsset` reads the favorite from.
pub const KEY: &str = "isFavoriteForUser";

/// `favoriteViewerId`: a link session's user is the link owner, whose favorites stay private.
pub fn viewer(auth: &AuthContext) -> Option<Uuid> {
    auth.shared_link.is_none().then_some(auth.user.id)
}

/// `favoriteExistsFor(eb, viewer).as('isFavoriteForUser')` over `"asset"`, false without a viewer like a
/// query that leaves it out.
pub fn column(sql: &mut Sql, viewer: Option<Uuid>) -> String {
    match viewer {
        Some(viewer) => {
            format!(r#"{} as "{KEY}""#, exists_for(&format!("{}::uuid", sql.param(viewer)), r#""asset"."id""#))
        }
        None => format!(r#"false as "{KEY}""#),
    }
}

/// `favoriteExistsFor`: whether `user` favorited the asset `asset`. both are sql expressions, `user`
/// a uuid one.
pub fn exists_for(user: &str, asset: &str) -> String {
    format!(
        r#"exists (select 1 as "exists" from "asset_favorite" where "asset_favorite"."assetId" = {asset} and "asset_favorite"."userId" = {user})"#
    )
}

/// the favorite filter of a query over `"asset"`, the caller's own favorites or the rest.
pub fn filter(sql: &mut Sql, user: Uuid, favorite: bool) -> String {
    let exists = exists_for(&format!("{}::uuid", sql.param(user)), r#""asset"."id""#);
    if favorite { exists } else { format!("not {exists}") }
}

/// `rejectSharedLinkFavoriteFilter`: a link session filtering by favorite would read the link owner's.
pub fn reject_shared_link_filter(shared_link: bool, favorite: Option<bool>) -> ApiResult<()> {
    if shared_link && favorite.is_some() {
        return Err(ApiError::bad_request("Shared link sessions cannot filter by favorite"));
    }
    Ok(())
}

/// `AssetFavoriteRepository.addAll` and `removeAll`: the user's own `asset_favorite` rows, which the
/// database projects onto `asset."isFavorite"` for the owner.
pub async fn set(db: &mut Db, user: Uuid, ids: &[Uuid], favorite: bool) -> ApiResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut sql = Sql::default();
    let (user, list) = (sql.param(user), sql.uuids(ids));
    sql.push(&if favorite {
        format!(
            r#"insert into "asset_favorite" ("userId", "assetId") select {user}::uuid, unnest({list}) on conflict do nothing"#
        )
    } else {
        format!(r#"delete from "asset_favorite" where "userId" = {user}::uuid and "assetId" = any({list})"#)
    });
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(())
}

/// `AssetFavoriteRepository.mergeOnto`: every user's favorite of the sources lands on the keeper.
pub async fn merge_onto(db: &mut Db, keeper: Uuid, sources: &[Uuid]) -> ApiResult<()> {
    if sources.is_empty() {
        return Ok(());
    }
    let mut sql = Sql::default();
    let (keeper, list) = (sql.param(keeper), sql.uuids(sources));
    sql.push(&format!(
        r#"insert into "asset_favorite" ("userId", "assetId") select distinct "asset_favorite"."userId", {keeper}::uuid as "assetId" from "asset_favorite" where "asset_favorite"."assetId" = any({list}) on conflict do nothing"#
    ));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(())
}
