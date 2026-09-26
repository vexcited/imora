use axum::{Json, Router, extract::State, routing::get};
use serde_json::Value;

use crate::{
    assets,
    auth::{Auth, perm},
    error::ApiResult,
    http::Id,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/{id}", get(get_one))
}

async fn get_one(State(state): State<AppState>, auth: Auth<perm::StackRead>, Id(id): Id) -> ApiResult<Json<Value>> {
    Ok(Json(assets::stack(&mut state.db(), &auth, id).await?))
}
