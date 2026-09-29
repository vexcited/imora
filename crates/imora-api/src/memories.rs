use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, put},
};
use serde_json::Value;

use imora_core::{
    auth::{Auth, perm},
    error::ApiResult,
    http::RawJson,
    http::{Body, Id, Query},
    state::AppState,
};
use imora_library::memories::{self, MemoryCreate, MemorySearch, MemoryUpdate};
use imora_sharing::albums::BulkIds;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(search).post(create))
        .route("/statistics", get(statistics))
        .route("/{id}", get(get_one).put(update).patch(update).delete(delete))
        .route("/{id}/assets", put(add_assets).delete(remove_assets))
}

async fn search(
    State(state): State<AppState>,
    auth: Auth<perm::MemoryRead>,
    Query(query): Query<MemorySearch>,
) -> ApiResult<RawJson> {
    memories::search(&state, &auth, query).await
}

async fn create(
    State(state): State<AppState>,
    auth: Auth<perm::MemoryCreate>,
    Body(dto): Body<MemoryCreate>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(memories::create(&mut state.db(), &auth, dto).await?)))
}

async fn statistics(
    State(state): State<AppState>,
    auth: Auth<perm::MemoryStatistics>,
    Query(query): Query<MemorySearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(memories::statistics(&mut state.db(), &auth, query).await?))
}

async fn get_one(State(state): State<AppState>, auth: Auth<perm::MemoryRead>, Id(id): Id) -> ApiResult<Json<Value>> {
    Ok(Json(memories::get(&mut state.db(), &auth, id).await?))
}

async fn update(
    State(state): State<AppState>,
    auth: Auth<perm::MemoryUpdate>,
    Id(id): Id,
    Body(dto): Body<MemoryUpdate>,
) -> ApiResult<Json<Value>> {
    Ok(Json(memories::update(&mut state.db(), &auth, id, dto).await?))
}

async fn delete(State(state): State<AppState>, auth: Auth<perm::MemoryDelete>, Id(id): Id) -> ApiResult<StatusCode> {
    memories::remove(&mut state.db(), &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn add_assets(
    State(state): State<AppState>,
    auth: Auth<perm::MemoryAssetCreate>,
    Id(id): Id,
    Body(dto): Body<BulkIds>,
) -> ApiResult<Json<Value>> {
    Ok(Json(memories::add_assets(&mut state.db(), &auth, id, dto.ids).await?))
}

async fn remove_assets(
    State(state): State<AppState>,
    auth: Auth<perm::MemoryAssetDelete>,
    Id(id): Id,
    Body(dto): Body<BulkIds>,
) -> ApiResult<Json<Value>> {
    Ok(Json(memories::remove_assets(&mut state.db(), &auth, id, dto.ids).await?))
}
