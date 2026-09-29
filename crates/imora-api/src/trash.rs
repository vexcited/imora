use axum::{Json, Router, extract::State, routing::post};
use serde_json::{Value, json};

use imora_assets as assets;
use imora_core::{
    auth::{Auth, perm},
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::Body,
    jobs::JobItem,
    state::AppState,
};
use imora_sharing::albums::BulkIds;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/empty", post(empty))
        .route("/restore", post(restore))
        .route("/restore/assets", post(restore_assets))
}

/// `emptyTrash`: marks the user's trash deleted, the trash job then removes it.
async fn empty(State(state): State<AppState>, auth: Auth<perm::AssetDelete>) -> ApiResult<Json<Value>> {
    let mut sql = Sql::default();
    let user = sql.param(auth.user.id);
    sql.push(&format!(
        r#"update "asset" set "status" = 'deleted' where "ownerId" = {user}::uuid and "status" = 'trashed' returning "id""#
    ));
    // `try_execute` counts returned rows, the update returns one per asset it changed.
    let count = sql.try_execute(&mut state.db()).await.map_err(ApiError::internal)?;
    if count > 0 {
        state.jobs.queue(JobItem::new("AssetEmptyTrash", json!({}))).await.map_err(ApiError::internal)?;
    }
    Ok(Json(json!({ "count": count })))
}

/// `restoreTrash`: everything in the user's trash goes back, without the socket event `restoreAssets` sends.
async fn restore(State(state): State<AppState>, auth: Auth<perm::AssetDelete>) -> ApiResult<Json<Value>> {
    let db = &mut state.db();
    let mut sql = Sql::default();
    let user = sql.param(auth.user.id);
    sql.push(&format!(
        r#"update "asset" set "status" = 'active', "deletedAt" = null where "ownerId" = {user}::uuid and "status" = 'trashed' returning "id""#
    ));
    let count = sql.try_execute(db).await.map_err(ApiError::internal)?;
    if count > 0 {
        let mut sql = Sql::default();
        let (owner, user) = (sql.param(auth.user.id), sql.param(auth.user.id));
        sql.push(&format!(
            r#"delete from "asset_duplicate_checksum" where "ownerId" = {owner}::uuid and "checksum" in (select "checksum" from "asset" where "ownerId" = {user}::uuid and "status" = 'active')"#
        ));
        sql.try_execute(db).await.map_err(ApiError::internal)?;
    }
    Ok(Json(json!({ "count": count })))
}

/// `restoreAssets`, answered with 200 like gallery's `@HttpCode(HttpStatus.OK)`.
async fn restore_assets(
    State(state): State<AppState>,
    auth: Auth<perm::AssetDelete>,
    Body(dto): Body<BulkIds>,
) -> ApiResult<Json<Value>> {
    Ok(Json(assets::restore(&state, &auth, dto.ids).await?))
}
