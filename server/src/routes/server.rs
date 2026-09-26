use axum::{Json, Router, extract::State, routing::get};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    auth::{Auth, perm},
    db::SystemMetadata,
    error::{ApiResult, ok},
    state::AppState,
    system_config::SystemConfig,
    users,
};

/// the gallery release whose api imora implements, reported to clients so they
/// pick compatible behavior.
pub const COMPAT_VERSION: (u32, u32, u32) = (5, 7, 0);

const MEMORY_TYPES: [&str; 12] = [
    "on_this_day",
    "birthday",
    "recent_trip",
    "month_recap",
    "favorites_throwback",
    "on_this_day_place",
    "season_recap",
    "people_together",
    "video_moments",
    "trip_anniversary",
    "themed",
    "person_throwback",
];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/ping", get(ping))
        .route("/version", get(version))
        .route("/features", get(features))
        .route("/config", get(config))
        .route("/about", get(about))
}

async fn ping() -> Json<Value> {
    Json(json!({ "res": "pong" }))
}

#[derive(Serialize)]
struct Version {
    major: u32,
    minor: u32,
    patch: u32,
    prerelease: Option<String>,
}

async fn version() -> Json<Version> {
    let (major, minor, patch) = COMPAT_VERSION;
    Json(Version { major, minor, patch, prerelease: None })
}

async fn features(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let mut db = state.db();
    let config = SystemConfig::load(&mut db).await?;
    let ml = &config.machine_learning;

    ok(json!({
      "smartSearch": ml.smart_search(),
      "smartSearchHasCutoff": ml.smart_search() && ml.clip.max_distance > 0.0,
      "facialRecognition": ml.facial_recognition(),
      "duplicateDetection": ml.duplicate_detection(),
      "map": config.map.enabled,
      "reverseGeocoding": config.reverse_geocoding.enabled,
      "importFaces": config.metadata.faces.import,
      "sidecar": true,
      "search": true,
      "trash": config.trash.enabled,
      "oauth": config.oauth.enabled,
      "oauthAutoLaunch": config.oauth.auto_launch,
      "ocr": ml.ocr(),
      "passwordLogin": config.password_login.enabled,
      "configFile": false,
      "email": config.notifications.smtp.enabled,
      "realtimeTranscoding": config.ffmpeg.realtime.enabled,
      "peopleStatistics": false,
      "syncRequestTypes": [],
    }))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerConfig {
    login_page_message: String,
    trash_days: u32,
    user_delete_delay: u32,
    oauth_button_text: String,
    oauth_account_management_url: String,
    is_initialized: bool,
    is_onboarded: bool,
    external_domain: String,
    public_users: bool,
    map_dark_style_url: String,
    map_light_style_url: String,
    maintenance_mode: bool,
    min_faces: u32,
    available_memory_types: [&'static str; 12],
}

async fn config(State(state): State<AppState>) -> ApiResult<Json<ServerConfig>> {
    let mut db = state.db();
    let config = SystemConfig::load(&mut db).await?;
    let is_initialized = !state.config.allow_setup || users::has_admin(&mut db).await?;
    let onboarding = SystemMetadata::filter_by_key("admin-onboarding").first().exec(&mut db).await?;
    let is_onboarded =
        onboarding.and_then(|row| row.value.get("isOnboarded").and_then(Value::as_bool)).unwrap_or(false);

    ok(ServerConfig {
        login_page_message: config.server.login_page_message,
        trash_days: config.trash.days,
        user_delete_delay: config.user.delete_delay,
        oauth_button_text: config.oauth.button_text,
        oauth_account_management_url: config.oauth.account_management_url,
        is_initialized,
        is_onboarded,
        external_domain: config.server.external_domain,
        public_users: config.server.public_users,
        map_dark_style_url: config.map.dark_style,
        map_light_style_url: config.map.light_style,
        maintenance_mode: false,
        min_faces: config.machine_learning.facial_recognition.min_faces,
        available_memory_types: MEMORY_TYPES,
    })
}

async fn about(_: Auth<perm::ServerAbout>) -> Json<Value> {
    let (major, minor, patch) = COMPAT_VERSION;
    let version = format!("v{major}.{minor}.{patch}");

    Json(json!({
      "version": version,
      "versionUrl": format!("https://github.com/open-noodle/gallery/releases/tag/{version}"),
      "licensed": false,
      "build": env!("CARGO_PKG_VERSION"),
      "sourceRef": "imora",
      "sourceUrl": "https://github.com/Vexcited/imora",
    }))
}
