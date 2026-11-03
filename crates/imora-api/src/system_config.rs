use axum::{Json, Router, extract::State, routing::get};
use serde_json::Value;

use imora_core::{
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
    Router::new()
        .route("/", get(get_config).put(update))
        .route("/defaults", get(defaults))
        .route("/storage-template-options", get(storage_template_options))
        .route("/machine-learning-servers", get(machine_learning_servers))
}

/// what each machine learning server is doing: whether it answers, its requests in flight and the
/// limit it runs under, its average answer time and what it served.
async fn machine_learning_servers(
    State(state): State<AppState>,
    _: Auth<perm::SystemConfigRead>,
) -> ApiResult<Json<Value>> {
    let servers = imora_core::ml::servers(&load_value(&mut state.db()).await?);
    Ok(Json(serde_json::to_value(state.machine_learning.status(&servers)).unwrap_or_default()))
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
    Ok(Json(imora_jobs::config_events::update(&state, config).await?))
}

/// `getStorageTemplateOptions`: gallery's `storageTokens` and `storagePresets`.
async fn storage_template_options(_: Auth<perm::SystemConfigRead>) -> Json<Value> {
    Json(serde_json::json!({
    "secondOptions": ["s", "ss", "SSS"],
    "minuteOptions": ["m", "mm"],
    "dayOptions": ["d", "dd"],
    "weekOptions": ["W", "WW"],
    "hourOptions": ["h", "hh", "H", "HH"],
    "yearOptions": ["y", "yy"],
    "monthOptions": ["M", "MM", "MMM", "MMMM"],
    "presetOptions": [
        "{{y}}/{{y}}-{{MM}}-{{dd}}/{{filename}}",
        "{{y}}/{{MM}}-{{dd}}/{{filename}}",
        "{{y}}/{{MMMM}}-{{dd}}/{{filename}}",
        "{{y}}/{{MM}}/{{filename}}",
        "{{y}}/{{#if album}}{{album}}{{else}}Other/{{MM}}{{/if}}/{{filename}}",
        "{{#if album}}{{album-startDate-y}}/{{album}}{{else}}{{y}}/Other/{{MM}}{{/if}}/{{filename}}",
        "{{y}}/{{MMM}}/{{filename}}",
        "{{y}}/{{MMMM}}/{{filename}}",
        "{{y}}/{{MM}}/{{dd}}/{{filename}}",
        "{{y}}/{{MMMM}}/{{dd}}/{{filename}}",
        "{{y}}/{{y}}-{{MM}}/{{y}}-{{MM}}-{{dd}}/{{filename}}",
        "{{y}}-{{MM}}-{{dd}}/{{filename}}",
        "{{y}}-{{MMM}}-{{dd}}/{{filename}}",
        "{{y}}-{{MMMM}}-{{dd}}/{{filename}}",
        "{{y}}/{{y}}-{{MM}}/{{filename}}",
        "{{y}}/{{y}}-{{WW}}/{{filename}}",
        "{{y}}/{{y}}-{{MM}}-{{dd}}/{{assetId}}",
        "{{y}}/{{y}}-{{MM}}/{{assetId}}",
        "{{y}}/{{y}}-{{WW}}/{{assetId}}",
        "{{album}}/{{filename}}",
        "{{make}}/{{model}}/{{lensModel}}/{{filename}}",
    ]}))
}
