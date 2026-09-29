use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{delete, get, post},
};
use serde_json::Value;

use imora_assets::duplicates::{self, Resolve};
use imora_core::{
    auth::{Auth, perm},
    error::ApiResult,
    http::{Body, Id},
    state::AppState,
};
use imora_sharing::albums::BulkIds;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list).delete(dismiss_all))
        .route("/resolve", post(resolve))
        .route("/{id}", delete(dismiss))
}

async fn list(State(state): State<AppState>, auth: Auth<perm::DuplicateRead>) -> ApiResult<Json<Value>> {
    Ok(Json(duplicates::list(&mut state.db(), &auth).await?))
}

async fn dismiss_all(
    State(state): State<AppState>,
    auth: Auth<perm::DuplicateDelete>,
    Body(dto): Body<BulkIds>,
) -> ApiResult<StatusCode> {
    duplicates::dismiss_all(&mut state.db(), &auth, dto.ids).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn dismiss(
    State(state): State<AppState>,
    auth: Auth<perm::DuplicateDelete>,
    Id(id): Id,
) -> ApiResult<StatusCode> {
    duplicates::dismiss(&mut state.db(), &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn resolve(
    State(state): State<AppState>,
    auth: Auth<perm::DuplicateDelete>,
    Body(dto): Body<Resolve>,
) -> ApiResult<Json<Value>> {
    Ok(Json(duplicates::resolve(&state, &auth, dto).await?))
}
