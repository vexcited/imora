//! the `system-config` row stores only the values an admin changed, so we merge it
//! on top of the defaults before reading anything out of it.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{db::SystemMetadata, error::ApiResult};

pub const SYSTEM_CONFIG_KEY: &str = "system-config";

fn defaults() -> Value {
    json!({
      "oauth": {
        "enabled": false,
        "autoLaunch": false,
        "autoRegister": true,
        "buttonText": "Login with OAuth",
        "clientId": "",
        "clientSecret": "",
        "defaultStorageQuota": null,
        "issuerUrl": "",
        "accountManagementUrl": "",
        "endSessionEndpoint": "",
        "mobileOverrideEnabled": false,
        "mobileRedirectUri": "",
        "prompt": "",
        "scope": "openid email profile",
        "signingAlgorithm": "RS256",
        "profileSigningAlgorithm": "none",
        "storageLabelClaim": "preferred_username",
        "storageQuotaClaim": "immich_quota",
        "roleClaim": "immich_role",
        "tokenEndpointAuthMethod": "client_secret_post",
        "timeout": 30000,
        "allowInsecureRequests": false
      },
      "passwordLogin": { "enabled": true },
      "image": { "thumbnail": { "format": "webp", "size": 250, "quality": 80, "progressive": false } },
      "server": { "externalDomain": "", "loginPageMessage": "", "publicUsers": true },
      "trash": { "enabled": true, "days": 30 },
      "user": { "deleteDelay": 7 },
      "map": {
        "enabled": true,
        "lightStyle": "https://tiles.openfreemap.org/styles/positron",
        "darkStyle": "https://tiles.openfreemap.org/styles/dark"
      },
      "reverseGeocoding": { "enabled": true },
      "metadata": { "faces": { "import": false } },
      "notifications": { "smtp": { "enabled": false } },
      "ffmpeg": { "realtime": { "enabled": false } },
      "machineLearning": {
        "enabled": std::env::var("IMMICH_MACHINE_LEARNING_ENABLED").map_or(true, |v| v != "false"),
        "urls": [std::env::var("IMMICH_MACHINE_LEARNING_URL")
          .ok()
          .filter(|url| !url.is_empty())
          .unwrap_or_else(|| "http://immich-machine-learning:3003".into())],
        "clip": { "enabled": true, "modelName": "ViT-B-32__openai", "maxDistance": 0 },
        "duplicateDetection": { "enabled": true },
        "facialRecognition": { "enabled": true, "maxDistance": 0.5, "minFaces": 3, "suggestions": { "enabled": true, "maxDistance": 0.7 } },
        "ocr": { "enabled": true }
      }
    })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemConfig {
    pub oauth: OAuthConfig,
    pub password_login: Toggle,
    pub image: ImageConfig,
    pub server: ServerConfig,
    pub trash: TrashConfig,
    pub user: UserConfig,
    pub map: MapConfig,
    pub reverse_geocoding: Toggle,
    pub metadata: MetadataConfig,
    pub notifications: NotificationsConfig,
    pub ffmpeg: FfmpegConfig,
    pub machine_learning: MachineLearningConfig,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImageConfig {
    pub thumbnail: ThumbnailConfig,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ThumbnailConfig {
    pub format: ImageFormat,
    pub size: u32,
    pub quality: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    Jpeg,
    Webp,
}

impl ImageFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpeg",
            Self::Webp => "webp",
        }
    }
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
    pub clip: ClipConfig,
    pub duplicate_detection: Toggle,
    pub facial_recognition: FacialRecognitionConfig,
    pub ocr: Toggle,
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
}

fn merge(base: &mut Value, overrides: Value) {
    match (base, overrides) {
        (Value::Object(base), Value::Object(overrides)) => {
            for (key, value) in overrides {
                merge(base.entry(key).or_insert(Value::Null), value);
            }
        }
        (base, value) => *base = value,
    }
}

impl SystemConfig {
    pub fn from_overrides(overrides: Option<Value>) -> Result<Self, serde_json::Error> {
        let mut config = defaults();
        if let Some(overrides) = overrides {
            merge(&mut config, overrides);
        }
        serde_json::from_value(config)
    }

    pub async fn load(db: &mut toasty::Db) -> ApiResult<Self> {
        let overrides = SystemMetadata::filter_by_key(SYSTEM_CONFIG_KEY).first().exec(db).await?.map(|row| row.value);

        Ok(Self::from_overrides(overrides)?)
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
