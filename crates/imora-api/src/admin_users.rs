use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use serde_json::Value;

use imora_admin::admin_users::{self, AssetStats, UserCreate, UserDelete, UserSearch, UserUpdate};
use imora_core::{
    auth::{Auth, perm},
    error::ApiResult,
    http::{Body, Id, Query},
    preferences::{self, PreferencesUpdate, require_user},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(search).post(create))
        .route("/{id}", get(get_one).put(update).patch(update).delete(delete))
        .route("/{id}/sessions", get(sessions))
        .route("/{id}/statistics", get(statistics))
        .route("/{id}/calendar-heatmap", get(calendar_heatmap))
        .route("/{id}/library-manifest", get(library_manifest))
        .route("/{id}/preferences", get(get_preferences).put(update_preferences).patch(update_preferences))
        .route("/{id}/restore", post(restore))
}

async fn search(
    State(state): State<AppState>,
    _: Auth<perm::AdminUserRead>,
    Query(query): Query<UserSearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(admin_users::search(&mut state.db(), query).await?))
}

async fn create(
    State(state): State<AppState>,
    _: Auth<perm::AdminUserCreate>,
    Body(dto): Body<UserCreate>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(admin_users::create(&state, dto).await?)))
}

async fn get_one(State(state): State<AppState>, _: Auth<perm::AdminUserRead>, Id(id): Id) -> ApiResult<Json<Value>> {
    Ok(Json(admin_users::get(&mut state.db(), id).await?))
}

async fn update(
    State(state): State<AppState>,
    auth: Auth<perm::AdminUserUpdate>,
    Id(id): Id,
    Body(dto): Body<UserUpdate>,
) -> ApiResult<Json<Value>> {
    Ok(Json(admin_users::update(&mut state.db(), &auth, id, dto).await?))
}

async fn delete(
    State(state): State<AppState>,
    auth: Auth<perm::AdminUserDelete>,
    Id(id): Id,
    Body(dto): Body<UserDelete>,
) -> ApiResult<Json<Value>> {
    let force = dto.force == Some(true);
    let user = admin_users::delete(&mut state.db(), &auth, id, dto).await?;
    if force {
        let job = imora_core::jobs::JobItem::new("UserDelete", serde_json::json!({ "id": user["id"], "force": true }));
        state.jobs.queue(job).await.map_err(|e| imora_core::error::ApiError::internal(e.to_string()))?;
    }
    Ok(Json(user))
}

async fn restore(State(state): State<AppState>, _: Auth<perm::AdminUserDelete>, Id(id): Id) -> ApiResult<Json<Value>> {
    Ok(Json(admin_users::restore(&mut state.db(), id).await?))
}

async fn sessions(
    State(state): State<AppState>,
    _: Auth<perm::AdminSessionRead>,
    Id(id): Id,
) -> ApiResult<Json<Value>> {
    Ok(Json(admin_users::sessions(&mut state.db(), id).await?))
}

async fn statistics(
    State(state): State<AppState>,
    _: Auth<perm::AdminUserRead>,
    Id(id): Id,
    Query(query): Query<AssetStats>,
) -> ApiResult<Json<Value>> {
    Ok(Json(admin_users::statistics(&mut state.db(), id, query).await?))
}

async fn get_preferences(
    State(state): State<AppState>,
    _: Auth<perm::AdminUserRead>,
    Id(id): Id,
) -> ApiResult<Json<Value>> {
    let mut db = state.db();
    require_user(&mut db, id, true).await?;
    Ok(Json(preferences::get(&mut db, id).await?))
}

async fn update_preferences(
    State(state): State<AppState>,
    _: Auth<perm::AdminUserUpdate>,
    Id(id): Id,
    Body(dto): Body<PreferencesUpdate>,
) -> ApiResult<Json<Value>> {
    let mut db = state.db();
    require_user(&mut db, id, false).await?;
    Ok(Json(preferences::update(&mut db, id, dto).await?))
}

async fn calendar_heatmap(
    State(state): State<AppState>,
    _: Auth<perm::AdminUserRead>,
    Id(id): Id,
    Query(query): Query<imora_admin::server_stats::CalendarHeatmap>,
) -> ApiResult<Json<Value>> {
    let mut db = state.db();
    require_user(&mut db, id, false).await?;
    Ok(Json(imora_admin::server_stats::calendar_heatmap(&mut db, id, query).await?))
}

async fn library_manifest(
    State(state): State<AppState>,
    _: Auth<perm::AdminUserRead>,
    Id(id): Id,
    Query(query): Query<imora_admin::library_manifest::ManifestQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(imora_admin::library_manifest::manifest(&mut state.db(), id, query).await?))
}
