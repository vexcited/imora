use axum::{Json, Router, extract::State, routing::get};
use serde_json::Value;

use crate::{
    auth::{Auth, perm},
    error::ApiResult,
    http::Body,
    state::AppState,
    system_config::{
        admin::{self, AdminConfig},
        load_value,
    },
};

pub fn router() -> Router<AppState> {
    Router::new().route("/", get(get_config).put(update)).route("/defaults", get(defaults))
}

async fn get_config(State(state): State<AppState>, _: Auth<perm::SystemConfigRead>) -> ApiResult<Json<Value>> {
    Ok(Json(load_value(&mut state.db()).await?))
}

async fn defaults(_: Auth<perm::SystemConfigRead>) -> Json<Value> {
    Json(admin::defaults_value())
}

async fn update(
    State(state): State<AppState>,
    _: Auth<perm::SystemConfigUpdate>,
    Body(config): Body<AdminConfig>,
) -> ApiResult<Json<Value>> {
    Ok(Json(admin::update(&state, config).await?))
}
