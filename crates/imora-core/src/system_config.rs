//! the `system-config` row stores only the values an admin changed, so we merge it
//! on top of the defaults before reading anything out of it.

pub mod admin;
use imora_js::lodash;

use crate::error::ApiResult;

pub mod cron;
pub mod zod;

use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::{Value, json};

pub const SYSTEM_CONFIG_KEY: &str = "system-config";

/// gallery's admin config schema and defaults, dumped from its compiled dto.
static GALLERY: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("system_config/gallery.json")).unwrap());

pub fn schema() -> &'static Value {
    &GALLERY["schema"]
}

/// the config schemas gallery narrows to the properties users and visitors may see, its
/// `UserConfigDto` and `PublicConfigDto`, dumped the same way.
static USER_SCHEMA: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("system_config/gallery-user.json")).unwrap());
static PUBLIC_SCHEMA: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("system_config/gallery-public.json")).unwrap());

/// `schema.parse(config)`: only the visible properties, in the schema's order.
fn narrow(schema: &Value, config: &Value) -> ApiResult<Value> {
    let mut parser = zod::Parser::default();
    let parsed = parser.parse(schema, Some(config), &[]);
    match parsed {
        Some(value) if !parser.has_issues() => Ok(value),
        _ => Err(crate::error::ApiError::internal(format!("{:?}", parser.into_issues()))),
    }
}

/// `mapUserConfig`.
pub fn user_view(config: &Value) -> ApiResult<Value> {
    narrow(&USER_SCHEMA, config)
}

/// `mapPublicConfig`.
pub fn public_view(config: &Value) -> ApiResult<Value> {
    narrow(&PUBLIC_SCHEMA, config)
}

/// gallery's `defaults`, whose machine learning switch and url come from the environment.
pub fn defaults() -> Value {
    let mut defaults = GALLERY["defaults"].clone();
    defaults["machineLearning"]["enabled"] =
        std::env::var("IMORA_MACHINE_LEARNING_ENABLED").map_or(true, |v| v != "false").into();
    defaults["machineLearning"]["urls"] = json!([std::env::var("IMORA_MACHINE_LEARNING_URL")
        .ok()
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| "http://imora-machine-learning:3003".into())]);
    defaults
}

/// `foldLegacyFaceSuggestionConfig`: the renamed `suggestionMaxDistance` becomes the `suggestions` block.
fn fold_legacy_suggestions(partial: &Value) -> Value {
    let legacy_path = "machineLearning.facialRecognition.suggestionMaxDistance";
    let Some(legacy) = lodash::get(partial, legacy_path).cloned() else { return partial.clone() };
    let mut folded = partial.clone();
    if let Some(recognition) = folded["machineLearning"]["facialRecognition"].as_object_mut() {
        recognition.remove("suggestionMaxDistance");
        if recognition.is_empty() {
            folded["machineLearning"].as_object_mut().map(|ml| ml.remove("facialRecognition"));
        }
    }
    if lodash::get(&folded, "machineLearning.facialRecognition.suggestions").is_none() {
        let legacy = legacy.as_f64().unwrap_or(0.0);
        let max_distance = lodash::get(&folded, "machineLearning.facialRecognition.maxDistance")
            .and_then(Value::as_f64)
            .unwrap_or(0.5);
        let fallback =
            GALLERY["defaults"]["machineLearning"]["facialRecognition"]["suggestions"]["maxDistance"].clone();
        lodash::set(
            &mut folded,
            "machineLearning.facialRecognition.suggestions",
            json!({ "enabled": legacy > max_distance, "maxDistance": if legacy >= 0.1 { zod::js_value(legacy) } else { fallback } }),
        );
    }
    folded
}

/// `deriveSuggestionBand`: an unset suggestion band follows a raised recognition distance.
fn derive_suggestion_band(partial: &Value, config: &mut Value) {
    if lodash::get(partial, "machineLearning.facialRecognition.suggestions.maxDistance").is_some() {
        return;
    }
    let recognition = &mut config["machineLearning"]["facialRecognition"];
    let (Some(max_distance), Some(suggestion)) =
        (recognition["maxDistance"].as_f64(), recognition["suggestions"]["maxDistance"].as_f64())
    else {
        return;
    };
    if suggestion > max_distance {
        return;
    }
    let derived = (((max_distance + 0.2) * 100.0).round() / 100.0).min(2.0);
    recognition["suggestions"]["maxDistance"] = zod::js_value(derived);
    if derived <= max_distance {
        recognition["suggestions"]["enabled"] = false.into();
    }
}

/// `buildConfig`: the stored partial over the defaults, parsed by the schema, then normalized.
pub fn build(partial: Option<&Value>) -> Value {
    let partial = partial.map(fold_legacy_suggestions).unwrap_or_else(|| json!({}));
    let mut raw = lodash::merge(&defaults(), &partial);

    // retired yolo pet models become the current default.
    if let Some(model) = raw["machineLearning"]["petDetection"]["modelName"].as_str()
        && model.to_lowercase().starts_with("yolo")
    {
        raw["machineLearning"]["petDetection"]["modelName"] = "rfdetr-nano".into();
    }

    let mut parser = zod::Parser::default();
    let parsed = parser.parse(schema(), Some(&raw), &[]);
    let mut config = if parser.has_issues() {
        tracing::error!("invalid system config: {:?}", parser.into_issues());
        raw
    } else {
        parsed.unwrap_or(raw)
    };
    derive_suggestion_band(&partial, &mut config);

    if let Some(domain) = config["server"]["externalDomain"].as_str().filter(|d| !d.is_empty())
        && let Ok(url) = url::Url::parse(domain)
    {
        config["server"]["externalDomain"] = if !url.username().is_empty()
            && url.password().is_some_and(|p| !p.is_empty())
        {
            let host = url.host_str().unwrap_or_default();
            let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
            format!("{}//{}:{}@{host}{port}", url.scheme().to_owned() + ":", url.username(), url.password().unwrap())
        } else {
            url.origin().ascii_serialization()
        }
        .into();
    }

    for (accepted, target) in [("acceptedVideoCodecs", "targetVideoCodec"), ("acceptedAudioCodecs", "targetAudioCodec")]
    {
        let target = config["ffmpeg"][target].clone();
        if let Some(list) = config["ffmpeg"][accepted].as_array_mut()
            && !list.contains(&target)
        {
            list.push(target);
        }
    }
    config
}

/// the stored partial of the `system-config` row.
pub async fn stored(db: &mut crate::db::Db) -> ApiResult<Option<Value>> {
    Ok(crate::db::system_metadata(db, SYSTEM_CONFIG_KEY).await?)
}

/// gallery's process wide config: `getConfig({ withCache: false })` rebuilds it from the stored row
/// and keeps the result, `{ withCache: true }` answers from it once there is one.
struct Cache {
    config: std::sync::RwLock<Option<std::sync::Arc<Value>>>,
    /// `lastUpdated`, bumped by every rebuild, so a caller that waited on the lock does not rebuild
    /// again right after another did.
    generation: std::sync::atomic::AtomicU64,
    lock: tokio::sync::Mutex<()>,
}

static CACHE: std::sync::LazyLock<Cache> = std::sync::LazyLock::new(|| Cache {
    config: std::sync::RwLock::new(None),
    generation: std::sync::atomic::AtomicU64::new(0),
    lock: tokio::sync::Mutex::new(()),
});

async fn get_config(db: &mut crate::db::Db, with_cache: bool) -> ApiResult<std::sync::Arc<Value>> {
    use std::sync::atomic::Ordering;
    let cached = || CACHE.config.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    if with_cache && let Some(config) = cached() {
        return Ok(config);
    }
    let generation = CACHE.generation.load(Ordering::Acquire);
    let _guard = CACHE.lock.lock().await;
    if generation != CACHE.generation.load(Ordering::Acquire)
        && let Some(config) = cached()
    {
        return Ok(config);
    }
    let before = CACHE.generation.load(Ordering::Acquire);
    let config = std::sync::Arc::new(build(stored(db).await?.as_ref()));
    // an invalidation while the row was being read may mean the row read is already stale: answer
    // it, but leave the cache empty so the next read loads the saved one.
    let mut slot = CACHE.config.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    if CACHE.generation.load(Ordering::Acquire) == before {
        *slot = Some(config.clone());
        CACHE.generation.fetch_add(1, Ordering::AcqRel);
    }
    Ok(config)
}

/// drops the cached config after another node saved one, like gallery's nodes on `ConfigUpdate`:
/// the next read rebuilds it from the stored row.
pub fn invalidate_cache() {
    let mut slot = CACHE.config.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    CACHE.generation.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    *slot = None;
}

/// `getConfig({ withCache: false })`, the whole config as gallery's admin settings read it, freshly
/// built from the stored row, which also refreshes the cache.
pub async fn load_value(db: &mut crate::db::Db) -> ApiResult<Value> {
    Ok((*get_config(db, false).await?).clone())
}

/// `getConfig({ withCache: true })`, where gallery reads the config on busy paths.
pub async fn load_value_cached(db: &mut crate::db::Db) -> ApiResult<std::sync::Arc<Value>> {
    get_config(db, true).await
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemConfig {
    pub oauth: OAuthConfig,
    pub passkey: PasskeyConfig,
    pub password_login: Toggle,
    pub server: ServerConfig,
    pub trash: TrashConfig,
    pub user: UserConfig,
    pub map: MapConfig,
    pub reverse_geocoding: Toggle,
    pub metadata: MetadataConfig,
    pub notifications: NotificationsConfig,
    pub ffmpeg: FfmpegConfig,
    pub machine_learning: MachineLearningConfig,
    pub memories: MemoriesConfig,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Toggle {
    pub enabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthConfig {
    pub enabled: bool,
    pub auto_launch: bool,
    pub auto_register: bool,
    pub button_text: String,
    pub client_id: String,
    pub client_secret: String,
    pub default_storage_quota: Option<f64>,
    pub issuer_url: String,
    pub account_management_url: String,
    pub end_session_endpoint: String,
    pub mobile_override_enabled: bool,
    pub mobile_redirect_uri: String,
    pub prompt: String,
    pub scope: String,
    pub signing_algorithm: String,
    pub profile_signing_algorithm: String,
    pub storage_label_claim: String,
    pub storage_quota_claim: String,
    pub role_claim: String,
    pub token_endpoint_auth_method: String,
    pub timeout: u64,
    pub allow_insecure_requests: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyConfig {
    pub enabled: bool,
    pub domain: Option<String>,
    pub additional_domains: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfig {
    pub external_domain: String,
    pub login_page_message: String,
    pub public_users: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TrashConfig {
    pub enabled: bool,
    pub days: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserConfig {
    pub delete_delay: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapConfig {
    pub enabled: bool,
    pub light_style: String,
    pub dark_style: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MetadataConfig {
    pub faces: FacesImport,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FacesImport {
    pub import: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NotificationsConfig {
    pub smtp: Toggle,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FfmpegConfig {
    pub realtime: Toggle,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineLearningConfig {
    pub enabled: bool,
    pub urls: Vec<String>,
    #[serde(default)]
    pub servers: Vec<crate::ml::Server>,
    pub availability_checks: AvailabilityChecks,
    pub clip: ClipConfig,
    pub duplicate_detection: Toggle,
    pub facial_recognition: FacialRecognitionConfig,
    pub ocr: Toggle,
    pub spatial_scene: Toggle,
}

/// `machineLearning.availabilityChecks`, times in milliseconds.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailabilityChecks {
    pub enabled: bool,
    pub timeout: u64,
    pub interval: u64,
}

/// the memory type switches, `types` wins over the legacy `birthday` and `recentTrips`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoriesConfig {
    pub birthday: Option<bool>,
    pub recent_trips: Option<bool>,
    #[serde(default)]
    pub types: std::collections::HashMap<String, bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipConfig {
    pub enabled: bool,
    pub model_name: String,
    pub max_distance: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacialRecognitionConfig {
    pub enabled: bool,
    pub max_distance: f64,
    pub min_faces: u32,
    pub suggestions: SuggestionsConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionsConfig {
    pub enabled: bool,
    pub max_distance: f64,
}

impl FacialRecognitionConfig {
    /// `isFaceSuggestionEnabled`, which reads the recognition toggle but not the machine learning one.
    pub fn suggestions_enabled(&self) -> bool {
        self.enabled && self.suggestions.enabled && self.suggestions.max_distance > self.max_distance
    }
}

impl MachineLearningConfig {
    pub fn smart_search(&self) -> bool {
        self.enabled && self.clip.enabled
    }

    pub fn facial_recognition(&self) -> bool {
        self.enabled && self.facial_recognition.enabled
    }

    pub fn duplicate_detection(&self) -> bool {
        self.smart_search() && self.duplicate_detection.enabled
    }

    pub fn ocr(&self) -> bool {
        self.enabled && self.ocr.enabled
    }

    /// `servers` when there are any, else one plain server per `urls` entry.
    pub fn pool(&self) -> Vec<crate::ml::Server> {
        if self.servers.is_empty() {
            self.urls.iter().map(|url| crate::ml::Server::from_url(url)).collect()
        } else {
            self.servers.clone()
        }
    }

    /// `isSpatialSceneEnabled`.
    pub fn spatial_scene(&self) -> bool {
        self.enabled && self.spatial_scene.enabled
    }
}

impl SystemConfig {
    pub fn from_overrides(overrides: Option<Value>) -> Result<Self, serde_json::Error> {
        serde_json::from_value(build(overrides.as_ref()))
    }

    /// `getConfig({ withCache: false })`.
    pub async fn load(db: &mut crate::db::Db) -> ApiResult<Self> {
        Ok(Self::deserialize(&*get_config(db, false).await?)?)
    }

    /// `getConfig({ withCache: true })`.
    pub async fn load_cached(db: &mut crate::db::Db) -> ApiResult<Self> {
        Ok(Self::deserialize(&*get_config(db, true).await?)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_overrides_onto_defaults() {
        let config = SystemConfig::from_overrides(Some(json!({
          "oauth": { "enabled": true, "clientId": "abc" },
          "passwordLogin": { "enabled": false }
        })))
        .unwrap();

        assert!(config.oauth.enabled);
        assert_eq!(config.oauth.client_id, "abc");
        assert_eq!(config.oauth.scope, "openid email profile");
        assert!(!config.password_login.enabled);
        assert_eq!(config.trash.days, 30);
    }
}
