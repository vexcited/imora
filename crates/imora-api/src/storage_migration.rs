use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde_json::Value;

use imora_admin::storage_migration::{self, BatchParam, EstimateQuery, Start};
use imora_core::{
    auth::{Auth, perm},
    error::ApiResult,
    http::{Body, Params, Query},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/estimate", get(estimate))
        .route("/start", post(start))
        .route("/status", get(status))
        .route("/rollback/{batchId}", post(rollback))
}

async fn estimate(
    State(state): State<AppState>,
    _: Auth<perm::JobRead>,
    Query(query): Query<EstimateQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(storage_migration::estimate(&mut state.db(), query).await?))
}

async fn start(_: Auth<perm::JobCreate>, Body(dto): Body<Start>) -> ApiResult<Json<Value>> {
    Ok(Json(storage_migration::start(dto)?))
}

async fn status(State(state): State<AppState>, _: Auth<perm::JobRead>) -> ApiResult<Json<Value>> {
    Ok(Json(storage_migration::status(&state).await?))
}

async fn rollback(
    State(state): State<AppState>,
    _: Auth<perm::JobCreate>,
    Params(params): Params<BatchParam>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    Ok((axum::http::StatusCode::CREATED, Json(storage_migration::rollback(&mut state.db(), params.batch_id).await?)))
}
