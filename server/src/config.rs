use std::{env, net::SocketAddr, path::PathBuf};

use url::Url;

/// process configuration, read from the same environment variables immich uses
/// so the server can share an existing immich `.env` file.
#[derive(Debug, Clone)]
pub struct Config {
    pub listen: SocketAddr,
    pub database_url: String,
    pub media_location: PathBuf,
    pub web_root: Option<PathBuf>,
    pub allow_setup: bool,
    pub helmet: Option<serde_json::Value>,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let host = var("IMORA_HOST").unwrap_or_else(|| "0.0.0.0".into());
        let port: u16 = var("IMORA_PORT").map(|p| p.parse()).transpose()?.unwrap_or(2284);

        Ok(Self {
            listen: format!("{host}:{port}").parse()?,
            database_url: database_url()?,
            media_location: std::path::absolute(var("IMMICH_MEDIA_LOCATION").unwrap_or_else(|| "/data".into()))?,
            web_root: var("IMORA_WEB_ROOT").map(PathBuf::from),
            allow_setup: var("IMMICH_ALLOW_SETUP").is_none_or(|v| v != "false"),
            helmet: helmet()?,
        })
    }
}

fn var(key: &str) -> Option<String> {
    env::var(key).ok().filter(|v| !v.is_empty())
}

/// gallery's driver opens every session in utc with iso dates, so text dates without an offset
/// and date casts read the same on both servers.
const SESSION_OPTIONS: &str = "-c TimeZone=UTC -c DateStyle=ISO";

fn database_url() -> anyhow::Result<String> {
    if let Some(url) = var("DB_URL") {
        let mut url = Url::parse(&url)?;
        if !url.query_pairs().any(|(key, _)| key == "options") {
            url.query_pairs_mut().append_pair("options", SESSION_OPTIONS);
        }
        return Ok(url.into());
    }

    let mut url = Url::parse("postgresql://localhost")?;
    url.set_host(Some(&var("DB_HOSTNAME").unwrap_or_else(|| "database".into())))?;
    url.set_port(Some(var("DB_PORT").map(|p| p.parse()).transpose()?.unwrap_or(5432)))
        .map_err(|_| anyhow::anyhow!("invalid DB_PORT"))?;
    url.set_username(&var("DB_USERNAME").unwrap_or_else(|| "postgres".into()))
        .map_err(|_| anyhow::anyhow!("invalid DB_USERNAME"))?;
    url.set_password(Some(&var("DB_PASSWORD").unwrap_or_else(|| "postgres".into())))
        .map_err(|_| anyhow::anyhow!("invalid DB_PASSWORD"))?;
    url.set_path(&var("DB_DATABASE_NAME").unwrap_or_else(|| "immich".into()));
    url.query_pairs_mut()
        .append_pair("application_name", "imora")
        .append_pair("sslmode", "disable")
        .append_pair("options", SESSION_OPTIONS);

    Ok(url.into())
}

/// `IMMICH_HELMET_FILE` is `true` for gallery's bundled options or a path to a json file.
fn helmet() -> anyhow::Result<Option<serde_json::Value>> {
    match var("IMMICH_HELMET_FILE").as_deref() {
        None | Some("false") => Ok(None),
        Some("true") => Ok(Some(serde_json::from_str(include_str!("../../deploy/helmet.json"))?)),
        Some(path) => Ok(Some(serde_json::from_str(&std::fs::read_to_string(path)?)?)),
    }
}
