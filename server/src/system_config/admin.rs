//! `/system-config`, gallery's `SystemConfigService` admin reads and writes.
//!
//! gallery keeps the config it last loaded in memory and reloads it on `ConfigUpdate`, which a
//! save here sends to its nodes through the socket cluster.

use std::time::Duration;

use serde_json::Value;

use super::{defaults, load_value, schema, zod};
use crate::{
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    lodash,
};

/// `AdminConfigDto`, the whole config parsed like gallery's zod pipe would.
pub struct AdminConfig(pub Value);

impl Dto for AdminConfig {
    fn validate(v: &mut Validator) -> Self {
        let input = v.input();
        let mut parser = zod::Parser::default();
        let parsed = parser.parse(schema(), Some(&input), &[]);
        v.extend_issues(parser.into_issues());
        Self(parsed.unwrap_or(Value::Null))
    }
}

const PET_RECOGNITION_MODELS: [&str; 3] = ["pet-recognition-small", "pet-recognition-base", "pet-recognition-large"];

const CLIP_MODELS: [&str; 58] = [
    "RN101__openai",
    "RN101__yfcc15m",
    "ViT-B-16__laion400m_e31",
    "ViT-B-16__laion400m_e32",
    "ViT-B-16__openai",
    "ViT-B-32__laion2b-s34b-b79k",
    "ViT-B-32__laion2b_e16",
    "ViT-B-32__laion400m_e31",
    "ViT-B-32__laion400m_e32",
    "ViT-B-32__openai",
    "XLM-Roberta-Base-ViT-B-32__laion5b_s13b_b90k",
    "XLM-Roberta-Large-Vit-B-32",
    "RN50x4__openai",
    "ViT-B-16-plus-240__laion400m_e31",
    "ViT-B-16-plus-240__laion400m_e32",
    "XLM-Roberta-Large-Vit-B-16Plus",
    "LABSE-Vit-L-14",
    "RN50x16__openai",
    "ViT-B-16-SigLIP-256__webli",
    "ViT-B-16-SigLIP-384__webli",
    "ViT-B-16-SigLIP-512__webli",
    "ViT-B-16-SigLIP-i18n-256__webli",
    "ViT-B-16-SigLIP__webli",
    "ViT-L-14-336__openai",
    "ViT-L-14-quickgelu__dfn2b",
    "ViT-L-14__laion2b-s32b-b82k",
    "ViT-L-14__laion400m_e31",
    "ViT-L-14__laion400m_e32",
    "ViT-L-14__openai",
    "XLM-Roberta-Large-Vit-L-14",
    "nllb-clip-base-siglip__mrl",
    "nllb-clip-base-siglip__v1",
    "RN50__cc12m",
    "RN50__openai",
    "RN50__yfcc15m",
    "RN50x64__openai",
    "ViT-H-14-378-quickgelu__dfn5b",
    "ViT-H-14-quickgelu__dfn5b",
    "ViT-H-14__laion2b-s32b-b79k",
    "ViT-L-16-SigLIP-256__webli",
    "ViT-L-16-SigLIP-384__webli",
    "ViT-g-14__laion2b-s12b-b42k",
    "XLM-Roberta-Large-ViT-H-14__frozen_laion5b_s13b_b90k",
    "ViT-SO400M-14-SigLIP-384__webli",
    "nllb-clip-large-siglip__mrl",
    "nllb-clip-large-siglip__v1",
    "ViT-B-16-SigLIP2__webli",
    "ViT-B-32-SigLIP2-256__webli",
    "ViT-L-16-SigLIP2-256__webli",
    "ViT-L-16-SigLIP2-384__webli",
    "ViT-L-16-SigLIP2-512__webli",
    "ViT-SO400M-14-SigLIP2__webli",
    "ViT-SO400M-14-SigLIP2-378__webli",
    "ViT-SO400M-16-SigLIP2-256__webli",
    "ViT-SO400M-16-SigLIP2-384__webli",
    "ViT-SO400M-16-SigLIP2-512__webli",
    "ViT-gopt-16-SigLIP2-256__webli",
    "ViT-gopt-16-SigLIP2-384__webli",
];

const STORAGE_TOKENS: [&str; 19] =
    ["s", "ss", "SSS", "m", "mm", "d", "dd", "W", "WW", "h", "hh", "H", "HH", "y", "yy", "M", "MM", "MMM", "MMMM"];

/// `getAdminConfigDefaults`, the defaults object as gallery declares it.
pub fn defaults_value() -> Value {
    defaults()
}

/// `getCLIPModelInfo`, which strips any repository prefix and colons first.
fn known_clip_model(name: &str) -> bool {
    let token = name.rsplit('/').next().unwrap_or_default().replace(':', "_");
    !token.is_empty() && CLIP_MODELS.contains(&token.as_str())
}

/// storage template `onConfigValidate`: the template compiles in strict mode and renders
/// with the substitutions a real asset would get.
fn valid_storage_template(template: &str) -> bool {
    let mut handlebars = handlebars::Handlebars::new();
    handlebars.set_strict_mode(true);
    if handlebars.register_template_string("t", template).is_err() {
        return false;
    }
    let mut data = serde_json::Map::new();
    for key in [
        "filename",
        "ext",
        "filetype",
        "filetypefull",
        "assetId",
        "assetIdShort",
        "album",
        "make",
        "model",
        "lensModel",
    ] {
        data.insert(key.into(), "x".into());
    }
    for token in STORAGE_TOKENS {
        data.insert(token.into(), "1".into());
        data.insert(format!("album-startDate-{token}"), "1".into());
        data.insert(format!("album-endDate-{token}"), "1".into());
    }
    handlebars.render("t", &Value::Object(data)).is_ok()
}

/// nodemailer's `verify`: connect, greet and log in when credentials are set.
async fn verify_smtp(transport: &Value) -> Result<(), String> {
    use lettre::{
        AsyncSmtpTransport, Tokio1Executor,
        transport::smtp::{
            authentication::Credentials,
            client::{Tls, TlsParameters},
        },
    };

    let host = transport["host"].as_str().unwrap_or_default();
    let port = transport["port"].as_u64().unwrap_or(0) as u16;
    let tls = TlsParameters::builder(host.to_string())
        .dangerous_accept_invalid_certs(transport["ignoreCert"] == true)
        .build()
        .map_err(|e| e.to_string())?;
    let mut builder = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
        .port(port)
        .timeout(Some(Duration::from_secs(5)))
        .tls(if transport["secure"] == true { Tls::Wrapper(tls) } else { Tls::Opportunistic(tls) });
    let username = transport["username"].as_str().unwrap_or_default();
    let password = transport["password"].as_str().unwrap_or_default();
    if !username.is_empty() || !password.is_empty() {
        builder = builder.credentials(Credentials::new(username.into(), password.into()));
    }
    match builder.build::<Tokio1Executor>().test_connection().await {
        Ok(true) => Ok(()),
        Ok(false) => Err("connection refused".into()),
        Err(error) => Err(error.to_string()),
    }
}

/// the `ConfigValidate` handlers, in the order gallery registers them.
async fn check(new: &Value, old: &Value) -> Result<(), String> {
    let smtp = &new["notifications"]["smtp"];
    if smtp["enabled"] == true
        && !lodash::is_equal(&old["notifications"]["smtp"], smtp)
        && let Err(error) = verify_smtp(&smtp["transport"]).await
    {
        tracing::error!("Failed to validate SMTP configuration: {error}");
        return Err("Invalid SMTP configuration".into());
    }

    let pet_model = new["machineLearning"]["petRecognition"]["modelName"].as_str().unwrap_or_default();
    if !PET_RECOGNITION_MODELS.contains(&pet_model) {
        return Err(format!(
            "Unknown pet recognition model: {pet_model}. Please check the model name for typos and confirm this is a supported model."
        ));
    }

    let recognition = &new["machineLearning"]["facialRecognition"];
    let (max_distance, suggestions) = (&recognition["maxDistance"], &recognition["suggestions"]);
    if suggestions["enabled"] == true && suggestions["maxDistance"].as_f64() <= max_distance.as_f64() {
        return Err(format!(
            "Face suggestion max distance ({}) must be greater than the maximum recognition distance ({}), otherwise no faces can ever be suggested.",
            number(&suggestions["maxDistance"]),
            number(max_distance)
        ));
    }

    let clip = new["machineLearning"]["clip"]["modelName"].as_str().unwrap_or_default();
    if !known_clip_model(clip) {
        return Err(format!(
            "Unknown CLIP model: {clip}. Please check the model name for typos and confirm this is a supported model."
        ));
    }

    if !valid_storage_template(new["storageTemplate"]["template"].as_str().unwrap_or_default()) {
        return Err("Invalid storage template".into());
    }

    if std::env::var("IMMICH_LOG_LEVEL").is_ok_and(|level| !level.is_empty())
        && !lodash::is_equal(&new["logging"], &old["logging"])
    {
        return Err("Logging cannot be changed while the environment variable IMMICH_LOG_LEVEL is set.".into());
    }
    Ok(())
}

fn number(value: &Value) -> String {
    value.as_f64().map(|n| if n.fract() == 0.0 { format!("{}", n as i64) } else { format!("{n}") }).unwrap_or_default()
}

/// `updateAdminConfig`: validate, store what differs from the defaults, read it back.
pub async fn update(state: &crate::state::AppState, config: AdminConfig) -> ApiResult<Value> {
    let db = &mut state.db();
    if std::env::var("IMMICH_CONFIG_FILE").is_ok_and(|file| !file.is_empty()) {
        return Err(ApiError::bad_request("Cannot update configuration while IMMICH_CONFIG_FILE is in use"));
    }
    let old = load_value(db).await?;
    if let Err(message) = check(&config.0, &old).await {
        tracing::warn!("Unable to save system config due to a validation error: {message}");
        return Err(ApiError::bad_request(message));
    }

    let partial = lodash::difference(&config.0, &defaults(), true);
    let mut sql = Sql::default();
    let value = sql.param(&partial);
    sql.push(&format!(
        r#"insert into system_metadata (key, value) values ('system-config', {value}::jsonb)
          on conflict (key) do update set value = excluded.value returning key"#
    ));
    sql.text(db).await?;
    // read back from the row, whose jsonb keys come out in postgres' order.
    let new = load_value(db).await?;
    crate::socket::events::config_updated(state, old, new.clone());
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_storage_templates_like_strict_handlebars() {
        assert!(valid_storage_template("{{y}}/{{y}}-{{MM}}-{{dd}}/{{filename}}"));
        assert!(valid_storage_template("{{y}}/{{#if album}}{{album}}{{else}}Other/{{MM}}{{/if}}/{{filename}}"));
        assert!(valid_storage_template("{{album-startDate-y}}/{{filename}}"));
        assert!(!valid_storage_template("{{y}}/{{nope}}"));
        assert!(!valid_storage_template("{{#if}}"));
    }

    #[test]
    fn strips_clip_model_prefixes() {
        assert!(known_clip_model("immich-app/ViT-B-32__openai"));
        assert!(known_clip_model("ViT-B-32::openai"));
        assert!(!known_clip_model("ViT-B-32__nope"));
        assert!(!known_clip_model("x/"));
    }

    #[test]
    fn built_defaults_match_the_schema() {
        let mut parser = zod::Parser::default();
        parser.parse(schema(), Some(&super::super::build(None)), &[]);
        assert!(!parser.has_issues(), "{:?}", parser.into_issues());
    }
}
