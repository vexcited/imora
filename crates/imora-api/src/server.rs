use axum::{Json, Router, extract::State, routing::get};
use serde::Serialize;
use serde_json::{Value, json};

use imora_core::{
    auth::{Auth, perm},
    config::{FEATURE_LEVEL, REPOSITORY_URL, VERSION},
    error::{ApiResult, ok},
    state::AppState,
    system_config::SystemConfig,
    users,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/ping", get(ping))
        .route("/version", get(version))
        .route("/version-history", get(version_history))
        .route("/version-check", get(version_check))
        .route("/features", get(features))
        .route("/config", get(config))
        .route("/about", get(about))
        .route("/ml-health", get(ml_health))
        .route("/media-types", get(media_types))
        .route("/statistics", get(statistics))
        .route("/storage", get(storage))
}

/// the optional api areas imora serves. gallery and immich have more, and an area missing here is one imora does
/// not implement yet, so clients gate on this list rather than on a version. names join as areas land:
/// `partners`, `tags`, `sharedSpaces`, `userGroups`, `folders`, `libraries`, `workflows`.
pub(super) const FEATURES: &[&str] = &[
    "albums",
    "sharedLinks",
    "activities",
    "memories",
    "stacks",
    "duplicates",
    "people",
    "pets",
    "faceSuggestions",
    "edits",
    "lockedFolder",
    "trash",
    "map",
    "search",
    "sync",
    "hls",
    "passkeys",
    "assetFavorites",
    "adjust",
    "trim",
    "cleanup",
    "searchOptions",
    "peopleSharing",
    "clusterGroups",
    "spatialScene",
    // imora's own: `POST /assets/uploads` then `PATCH /assets/uploads/{id}` per chunk.
    "chunkedUploads",
    // imora's own: apps sign in through the web page `/auth/app`, then `POST /auth/app/token`.
    "appLogin",
];

async fn statistics(State(state): State<AppState>, _: Auth<perm::ServerStatistics>) -> ApiResult<Json<Value>> {
    Ok(Json(imora_admin::server_stats::statistics(&mut state.db()).await?))
}

async fn storage(State(state): State<AppState>, _: Auth<perm::ServerStorage>) -> ApiResult<Json<Value>> {
    Ok(Json(imora_admin::server_stats::storage(&state.config.media_location.join("library"))?))
}

async fn ping() -> Json<Value> {
    Json(json!({ "res": "pong" }))
}

/// gallery's `getServerVersion` with imora's identification after it. clients already read this route, signed in or
/// not, so they tell imora apart from gallery and immich, whose answer stops at `prerelease`, without a second request.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Version {
    major: u32,
    minor: u32,
    patch: u32,
    prerelease: Option<String>,
    feature_level: u32,
    product: &'static str,
    features: &'static [&'static str],
}

pub(super) async fn version() -> Json<Version> {
    let (major, minor, patch) = VERSION;
    Json(Version {
        major,
        minor,
        patch,
        prerelease: None,
        feature_level: FEATURE_LEVEL,
        product: "imora",
        features: FEATURES,
    })
}

/// `getVersionCheck`.
async fn version_check(State(state): State<AppState>, _: Auth<perm::ServerVersionCheck>) -> ApiResult<Json<Value>> {
    super::system_metadata::version_check(&state).await
}

/// `getVersionHistory`: every version this server has run, newest first, the rows as they are.
async fn version_history(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let mut sql = imora_core::db::raw::Sql::default();
    sql.push(
        r#"select "id"::text, to_char("createdAt" at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"'), "version"
        from "version_history" order by "createdAt" desc"#,
    );
    let rows = sql.text_rows(&mut state.db()).await?;
    let history = rows
        .into_iter()
        .map(|row| {
            let column = |index: usize| row.get(index).cloned().flatten().map_or(Value::Null, Value::from);
            json!({ "id": column(0), "createdAt": column(1), "version": column(2) })
        })
        .collect();
    ok(Value::Array(history))
}

async fn features(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let mut db = state.db();
    let config = SystemConfig::load_cached(&mut db).await?;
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
      "syncRequestTypes": imora_sync::REQUEST_TYPES.as_slice(),
      "localTakenRange": true,
      "searchOptions": true,
      "spatialScene": ml.spatial_scene()}))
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
    available_memory_types: Vec<&'static str>,
}

async fn config(State(state): State<AppState>) -> ApiResult<Json<ServerConfig>> {
    let mut db = state.db();
    let config = SystemConfig::load_cached(&mut db).await?;
    let is_initialized = !state.config.allow_setup || users::has_admin(&mut db).await?;
    let onboarding = imora_core::db::system_metadata(&mut db, "admin-onboarding").await?;
    let is_onboarded = onboarding.and_then(|value| value.get("isOnboarded").and_then(Value::as_bool)).unwrap_or(false);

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
        available_memory_types: imora_library::memories::available_type_list(&config.memories),
    })
}

/// gallery's build metadata comes from these variables, tool versions are left out
/// since imora does not run node or the media tools gallery reports.
const BUILD_METADATA: [(&str, &str); 13] = [
    ("build", "IMORA_BUILD"),
    ("buildUrl", "IMORA_BUILD_URL"),
    ("buildImage", "IMORA_BUILD_IMAGE"),
    ("buildImageUrl", "IMORA_BUILD_IMAGE_URL"),
    ("repository", "IMORA_REPOSITORY"),
    ("repositoryUrl", "IMORA_REPOSITORY_URL"),
    ("sourceRef", "IMORA_SOURCE_REF"),
    ("sourceCommit", "IMORA_SOURCE_COMMIT"),
    ("sourceUrl", "IMORA_SOURCE_URL"),
    ("thirdPartySourceUrl", "IMORA_THIRD_PARTY_SOURCE_URL"),
    ("thirdPartyBugFeatureUrl", "IMORA_THIRD_PARTY_BUG_FEATURE_URL"),
    ("thirdPartyDocumentationUrl", "IMORA_THIRD_PARTY_DOCUMENTATION_URL"),
    ("thirdPartySupportUrl", "IMORA_THIRD_PARTY_SUPPORT_URL"),
];

/// `getMlHealth`: whether the first machine learning server answers its ping.
async fn ml_health(State(state): State<AppState>, _: Auth<perm::ServerAbout>) -> ApiResult<Json<Value>> {
    let urls = imora_core::system_config::SystemConfig::load(&mut state.db()).await?.machine_learning.urls;
    let healthy = state.machine_learning.health(&urls).await;
    Ok(Json(serde_json::json!({ "smartSearchHealthy": healthy })))
}

async fn about(State(state): State<AppState>, _: Auth<perm::ServerAbout>) -> ApiResult<Json<Value>> {
    let (major, minor, patch) = VERSION;
    let version = format!("v{major}.{minor}.{patch}");

    let metadata: serde_json::Map<String, Value> = BUILD_METADATA
        .iter()
        .filter_map(|(key, var)| std::env::var(var).ok().filter(|v| !v.is_empty()).map(|v| (key.to_string(), v.into())))
        .collect();
    let repository_url = metadata.get("repositoryUrl").and_then(Value::as_str).unwrap_or(REPOSITORY_URL).to_string();

    let mut db = state.db();
    let licensed = imora_core::db::system_metadata(&mut db, "license").await?.is_some();

    let mut about = json!({
        "version": version,
        "versionUrl": format!("{repository_url}/releases/tag/{version}"),
        "licensed": licensed});
    about.as_object_mut().expect("object").extend(metadata);
    about.as_object_mut().expect("object").extend(build_versions().await.clone());
    ok(about)
}

/// `getBuildVersions`, read once: the tools imora really runs, node.js not among them. imagemagick is
/// the loader libvips falls back to for formats it cannot read itself.
async fn build_versions() -> &'static serde_json::Map<String, Value> {
    static VERSIONS: tokio::sync::OnceCell<serde_json::Map<String, Value>> = tokio::sync::OnceCell::const_new();
    VERSIONS
        .get_or_init(|| async {
            // `maybeFirstLine`: the first line of a command's output, empty when it fails.
            let first_line = |program: String, arg: &'static str| async move {
                let output = tokio::process::Command::new(program).arg(arg).output().await.ok();
                let text = output.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
                text.trim().split('\n').next().unwrap_or_default().to_string()
            };
            let (exiftool, ffmpeg, magick) = tokio::join!(
                first_line(imora_media::exiftool::exiftool_path(), "-ver"),
                first_line(imora_media::ffmpeg::ffmpeg_path(), "-version"),
                first_line("magick".into(), "--version"),
            );
            let mut versions = serde_json::Map::new();
            versions.insert("exiftool".into(), exiftool.into());
            versions.insert("ffmpeg".into(), ffmpeg.replace("ffmpeg version ", "").into());
            versions.insert("libvips".into(), imora_media::vips::version().unwrap_or_default().into());
            versions.insert("imagemagick".into(), magick.replace("Version: ImageMagick ", "").into());
            versions
        })
        .await
}

/// `getSupportedMediaTypes`.
async fn media_types() -> Json<Value> {
    Json(json!({
        "video": imora_media::VIDEO_EXTENSIONS,
        "image": imora_media::IMAGE_EXTENSIONS,
        "sidecar": imora_media::SIDECAR_EXTENSIONS}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn version_names_imora_with_its_features() {
        let info = serde_json::to_value(version().await.0).expect("serializes");
        let (major, minor, patch) = VERSION;
        assert_eq!(info["major"], major);
        assert_eq!(info["minor"], minor);
        assert_eq!(info["patch"], patch);
        assert_eq!(info["prerelease"], Value::Null);
        assert_eq!(info["featureLevel"], FEATURE_LEVEL);
        assert_eq!(info["product"], "imora");
        let features = info["features"].as_array().expect("features is a list");
        assert!(features.iter().any(|feature| feature == "albums"));
        assert!(!features.iter().any(|feature| feature == "sharedSpaces"));
    }
}
