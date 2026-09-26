use axum::{Json, Router, extract::State, routing::post};
use serde_json::Value;

use crate::{
    albums::BulkIds,
    assets,
    auth::{Auth, perm},
    error::ApiResult,
    http::Body,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/restore/assets", post(restore_assets))
}

/// `restoreAssets`, answered with 200 like gallery's `@HttpCode(HttpStatus.OK)`.
async fn restore_assets(
    State(state): State<AppState>,
    auth: Auth<perm::AssetDelete>,
    Body(dto): Body<BulkIds>,
) -> ApiResult<Json<Value>> {
    Ok(Json(assets::restore(&mut state.db(), &auth, dto.ids).await?))
}
