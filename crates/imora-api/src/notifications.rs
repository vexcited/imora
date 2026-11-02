use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use serde_json::Value;

use imora_core::{
    auth::{Auth, perm},
    error::ApiResult,
    http::{Body, Id, Query},
    state::AppState,
};
use imora_sharing::notifications::{
    self, NotificationCreate, NotificationDeleteAll, NotificationSearch, NotificationUpdate, NotificationUpdateAll,
    SmtpBody, TemplateBody,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(search).put(update_all).delete(delete_all))
        .route("/{id}", get(get_one).put(update).delete(delete))
}

pub fn admin_router() -> Router<AppState> {
    Router::new()
        .route("/", post(create))
        .route("/test-email", post(test_email))
        .route("/templates/{name}", post(template))
}

async fn search(
    State(state): State<AppState>,
    auth: Auth<perm::NotificationRead>,
    Query(query): Query<NotificationSearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(notifications::search(&mut state.db(), &auth, query).await?))
}

async fn update_all(
    State(state): State<AppState>,
    auth: Auth<perm::NotificationUpdate>,
    Body(dto): Body<NotificationUpdateAll>,
) -> ApiResult<StatusCode> {
    notifications::update_all(&mut state.db(), &auth, dto).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_all(
    State(state): State<AppState>,
    auth: Auth<perm::NotificationDelete>,
    Body(dto): Body<NotificationDeleteAll>,
) -> ApiResult<StatusCode> {
    notifications::delete_all(&mut state.db(), &auth, dto).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_one(
    State(state): State<AppState>,
    auth: Auth<perm::NotificationRead>,
    Id(id): Id,
) -> ApiResult<Json<Value>> {
    Ok(Json(notifications::get(&mut state.db(), &auth, id).await?))
}

async fn update(
    State(state): State<AppState>,
    auth: Auth<perm::NotificationUpdate>,
    Id(id): Id,
    Body(dto): Body<NotificationUpdate>,
) -> ApiResult<Json<Value>> {
    Ok(Json(notifications::update(&mut state.db(), &auth, id, dto).await?))
}

async fn delete(
    State(state): State<AppState>,
    auth: Auth<perm::NotificationDelete>,
    Id(id): Id,
) -> ApiResult<StatusCode> {
    notifications::delete(&mut state.db(), &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn create(
    State(state): State<AppState>,
    _auth: Auth<perm::NotificationCreate>,
    Body(dto): Body<NotificationCreate>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(notifications::create(&mut state.db(), dto).await?)))
}

async fn test_email(
    State(state): State<AppState>,
    auth: Auth<perm::NotificationCreate>,
    Body(dto): Body<SmtpBody>,
) -> ApiResult<Json<Value>> {
    Ok(Json(notifications::send_test_email(&state, &auth, dto).await?))
}

async fn template(
    State(state): State<AppState>,
    _auth: Auth<perm::NotificationCreate>,
    Path(name): Path<String>,
    Body(dto): Body<TemplateBody>,
) -> ApiResult<Json<Value>> {
    Ok(Json(notifications::template(&mut state.db(), &name, dto, &state.config.local_url()).await?))
}
