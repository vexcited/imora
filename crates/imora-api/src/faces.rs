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
    http::{Body, Id, Query},
    state::AppState,
};
use imora_people::edit::{self, FaceCreate, FaceDelete, FaceId};

pub fn router() -> Router<AppState> {
    Router::new().route("/", get(get_faces).post(create)).route("/{id}", put(reassign).delete(delete))
}

/// `createFace` answers 201 without a body.
async fn create(
    State(state): State<AppState>,
    auth: Auth<perm::FaceCreate>,
    Body(dto): Body<FaceCreate>,
) -> ApiResult<StatusCode> {
    edit::create_face(&mut state.db(), &state.jobs, &auth, dto).await?;
    Ok(StatusCode::CREATED)
}

async fn get_faces(
    State(state): State<AppState>,
    auth: Auth<perm::FaceRead>,
    Query(dto): Query<FaceId>,
) -> ApiResult<Json<Value>> {
    Ok(Json(edit::asset_faces(&mut state.db(), &auth, dto.id).await?))
}

async fn reassign(
    State(state): State<AppState>,
    auth: Auth<perm::FaceUpdate>,
    Id(id): Id,
    Body(dto): Body<FaceId>,
) -> ApiResult<Json<Value>> {
    Ok(Json(edit::reassign_by_id(&mut state.db(), &state.jobs, &auth, id, dto).await?))
}

async fn delete(
    State(state): State<AppState>,
    auth: Auth<perm::FaceDelete>,
    Id(id): Id,
    Body(dto): Body<FaceDelete>,
) -> ApiResult<StatusCode> {
    edit::delete_face(&mut state.db(), &auth, id, dto).await?;
    Ok(StatusCode::NO_CONTENT)
}
