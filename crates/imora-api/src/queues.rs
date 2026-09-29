//! gallery's `QueueController` and `JobController`.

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
    http::{Body, Params, Query},
    jobs::queues::{self, JobCreate, QueueCommand, QueueDelete, QueueJobSearch, QueueNameParam, QueueUpdate},
    state::AppState,
};

pub fn queues() -> Router<AppState> {
    Router::new()
        .route("/", get(get_all))
        .route("/{name}", get(get_one).put(update))
        .route("/{name}/jobs", get(search_jobs).delete(empty))
}

pub fn jobs() -> Router<AppState> {
    Router::new().route("/", get(get_all_legacy).post(create)).route("/{name}", put(run_command_legacy))
}

async fn get_all(State(state): State<AppState>, _auth: Auth<perm::QueueRead>) -> ApiResult<Json<Value>> {
    Ok(Json(queues::get_all(&state).await?))
}

async fn get_one(
    State(state): State<AppState>,
    _auth: Auth<perm::QueueRead>,
    Params(param): Params<QueueNameParam>,
) -> ApiResult<Json<Value>> {
    Ok(Json(queues::get(&state, &param.name).await?))
}

async fn update(
    State(state): State<AppState>,
    _auth: Auth<perm::QueueUpdate>,
    Params(param): Params<QueueNameParam>,
    Body(dto): Body<QueueUpdate>,
) -> ApiResult<Json<Value>> {
    Ok(Json(queues::update(&state, &param.name, dto).await?))
}

async fn search_jobs(
    State(state): State<AppState>,
    _auth: Auth<perm::QueueJobRead>,
    Params(param): Params<QueueNameParam>,
    Query(dto): Query<QueueJobSearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(queues::search_jobs(&state, &param.name, dto).await?))
}

async fn empty(
    State(state): State<AppState>,
    _auth: Auth<perm::QueueJobDelete>,
    Params(param): Params<QueueNameParam>,
    Body(dto): Body<QueueDelete>,
) -> ApiResult<StatusCode> {
    queues::empty(&state, &param.name, dto).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_all_legacy(State(state): State<AppState>, _auth: Auth<perm::JobRead>) -> ApiResult<Json<Value>> {
    Ok(Json(queues::get_all_legacy(&state).await?))
}

async fn create(
    State(state): State<AppState>,
    _auth: Auth<perm::JobCreate>,
    Body(dto): Body<JobCreate>,
) -> ApiResult<StatusCode> {
    queues::create(&state, dto).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn run_command_legacy(
    State(state): State<AppState>,
    _auth: Auth<perm::JobCreate>,
    Params(param): Params<QueueNameParam>,
    Body(dto): Body<QueueCommand>,
) -> ApiResult<Json<Value>> {
    Ok(Json(queues::run_command_legacy(&state, &param.name, dto).await?))
}
