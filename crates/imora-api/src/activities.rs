use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{delete, get},
};
use serde_json::Value;

use imora_core::{
    auth::{Auth, perm},
    error::ApiResult,
    http::{Body, Id, Query},
    state::AppState,
};
use imora_sharing::activities::{self, ActivityCreate, ActivityQuery, ActivitySearch};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(get_all).post(create))
        .route("/statistics", get(statistics))
        .route("/{id}", delete(remove))
}

async fn get_all(
    State(state): State<AppState>,
    auth: Auth<perm::ActivityRead>,
    Query(query): Query<ActivitySearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(activities::get_all(&mut state.db(), &auth, query).await?))
}

/// a like that already exists is answered with 200 instead of 201.
async fn create(
    State(state): State<AppState>,
    auth: Auth<perm::ActivityCreate>,
    Body(dto): Body<ActivityCreate>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (duplicate, activity) = activities::create(&mut state.db(), &auth, dto).await?;
    Ok((if duplicate { StatusCode::OK } else { StatusCode::CREATED }, Json(activity)))
}

async fn statistics(
    State(state): State<AppState>,
    auth: Auth<perm::ActivityStatistics>,
    Query(query): Query<ActivityQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(activities::statistics(&mut state.db(), &auth, query).await?))
}

async fn remove(State(state): State<AppState>, auth: Auth<perm::ActivityDelete>, Id(id): Id) -> ApiResult<StatusCode> {
    activities::delete(&mut state.db(), &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
