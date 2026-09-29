//! gallery's newer config routes: the admin view under `/admin/config`, and the narrowed views for
//! signed in users under `/config` and for everyone under `/public/config`. also the two admin
//! actions that sit beside them, unlinking every oauth account and rescanning for classification.

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use serde_json::{Value, json};

use imora_core::{
    auth::{Auth, perm},
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::Body,
    jobs::JobItem,
    state::AppState,
    system_config::{
        self,
        admin::{self, AdminConfig},
        load_value,
    },
};

pub fn admin_config() -> Router<AppState> {
    Router::new().route("/", get(get_admin).put(update_admin)).route("/defaults", get(admin_defaults))
}

pub fn user_config() -> Router<AppState> {
    Router::new().route("/", get(get_user)).route("/defaults", get(user_defaults))
}

pub fn public_config() -> Router<AppState> {
    Router::new().route("/", get(get_public)).route("/defaults", get(public_defaults))
}

pub fn admin_auth() -> Router<AppState> {
    Router::new().route("/unlink-all", post(unlink_all))
}

pub fn classification() -> Router<AppState> {
    Router::new().route("/scan", post(scan))
}

async fn get_admin(State(state): State<AppState>, _: Auth<perm::AdminConfigRead>) -> ApiResult<Json<Value>> {
    Ok(Json(load_value(&mut state.db()).await?))
}

async fn admin_defaults(_: Auth<perm::AdminConfigRead>) -> Json<Value> {
    Json(admin::defaults_value())
}

async fn update_admin(
    State(state): State<AppState>,
    _: Auth<perm::AdminConfigUpdate>,
    Body(config): Body<AdminConfig>,
) -> ApiResult<Json<Value>> {
    Ok(Json(imora_jobs::config_events::update(&state, config).await?))
}

async fn get_user(State(state): State<AppState>, _: Auth<perm::UserConfigRead>) -> ApiResult<Json<Value>> {
    Ok(Json(system_config::user_view(&load_value(&mut state.db()).await?)?))
}

async fn user_defaults(_: Auth<perm::UserConfigRead>) -> ApiResult<Json<Value>> {
    Ok(Json(system_config::user_view(&admin::defaults_value())?))
}

async fn get_public(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(system_config::public_view(&load_value(&mut state.db()).await?)?))
}

async fn public_defaults() -> ApiResult<Json<Value>> {
    Ok(Json(system_config::public_view(&admin::defaults_value())?))
}

/// `AuthAdminService.unlinkAll`, gallery clears the ids to an empty string rather than null.
async fn unlink_all(State(state): State<AppState>, _: Auth<perm::AdminAuthUnlinkAll>) -> ApiResult<StatusCode> {
    let mut sql = Sql::default();
    let empty = sql.param("");
    sql.push(&format!(r#"update "user" set "oauthId" = {empty}"#));
    sql.execute(&mut state.db()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `ClassificationService.scanLibrary`.
async fn scan(State(state): State<AppState>, _: Auth<perm::AdminAll>) -> ApiResult<StatusCode> {
    state
        .jobs
        .queue(JobItem::new("AssetClassifyQueueAll", json!({ "force": true })))
        .await
        .map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}
