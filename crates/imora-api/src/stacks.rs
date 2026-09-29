use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{delete, get},
};
use serde_json::Value;

use imora_assets::stacks::{self, StackAssetParams, StackCreate, StackSearch, StackUpdate};
use imora_core::{
    auth::{Auth, perm},
    error::ApiResult,
    http::{Body, Id, Params, Query},
    state::AppState,
};
use imora_sharing::albums::BulkIds;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(search).post(create).delete(delete_all))
        .route("/{id}", get(get_one).put(update).patch(update).delete(delete_one))
        .route("/{id}/assets/{assetId}", delete(remove_asset))
}

async fn search(
    State(state): State<AppState>,
    auth: Auth<perm::StackRead>,
    Query(query): Query<StackSearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(stacks::search(&mut state.db(), &auth, query).await?))
}

async fn create(
    State(state): State<AppState>,
    auth: Auth<perm::StackCreate>,
    Body(dto): Body<StackCreate>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(stacks::create(&state, &auth, dto).await?)))
}

async fn delete_all(
    State(state): State<AppState>,
    auth: Auth<perm::StackDelete>,
    Body(dto): Body<BulkIds>,
) -> ApiResult<StatusCode> {
    stacks::delete_all(&state, &auth, dto.ids).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_one(State(state): State<AppState>, auth: Auth<perm::StackRead>, Id(id): Id) -> ApiResult<Json<Value>> {
    Ok(Json(stacks::get(&mut state.db(), &auth, id).await?))
}

async fn update(
    State(state): State<AppState>,
    auth: Auth<perm::StackUpdate>,
    Id(id): Id,
    Body(dto): Body<StackUpdate>,
) -> ApiResult<Json<Value>> {
    Ok(Json(stacks::update(&state, &auth, id, dto).await?))
}

async fn delete_one(State(state): State<AppState>, auth: Auth<perm::StackDelete>, Id(id): Id) -> ApiResult<StatusCode> {
    stacks::delete(&state, &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_asset(
    State(state): State<AppState>,
    auth: Auth<perm::StackUpdate>,
    Params(params): Params<StackAssetParams>,
) -> ApiResult<StatusCode> {
    stacks::remove_asset(&state, &auth, params).await?;
    Ok(StatusCode::NO_CONTENT)
}
