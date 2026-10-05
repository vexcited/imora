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
    /// `IMORA_GEODATA`, the geonames and natural earth files gallery imports for reverse geocoding.
    pub geodata: PathBuf,
    pub allow_setup: bool,
    pub helmet: Option<serde_json::Value>,
    /// gallery's redis: its bullmq queues and its socket.io cluster.
    pub redis: redis::ConnectionInfo,
    /// `IMORA_WORKERS_INCLUDE` and `IMORA_WORKERS_EXCLUDE`.
    pub workers: Workers,
}

/// gallery's two workers: `api` serves http and websockets, `microservices` works the queues.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Workers {
    pub api: bool,
    pub microservices: bool,
}

impl Workers {
    /// `getEnv`: the included workers, `api,microservices` by default, less the excluded ones.
    fn from_env(include: Option<&str>, exclude: Option<&str>) -> anyhow::Result<Self> {
        let set = |value: Option<&str>, defaults: &[&str]| -> Vec<String> {
            let values: Vec<String> = value
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
                .split(',')
                .filter(|v| !v.is_empty())
                .map(str::to_string)
                .collect();
            if values.is_empty() { defaults.iter().map(|v| v.to_string()).collect() } else { values }
        };
        let excluded = set(exclude, &[]);
        let mut workers: Vec<String> = Vec::new();
        for worker in set(include, &["api", "microservices"]) {
            if !excluded.contains(&worker) && !workers.contains(&worker) {
                workers.push(worker);
            }
        }
        if workers.iter().any(|worker| worker != "api" && worker != "microservices") {
            anyhow::bail!("Invalid worker(s) found: {}", workers.join(","));
        }
        Ok(Self {
            api: workers.iter().any(|w| w == "api"),
            microservices: workers.iter().any(|w| w == "microservices"),
        })
    }
}

/// warns about the `IMMICH_` variables an immich or gallery install set, imora reads them as `IMORA_`.
pub fn warn_immich_variables() {
    for (key, _) in std::env::vars() {
        if let Some(rest) = key.strip_prefix("IMMICH_") {
            tracing::warn!("{key} is not read by imora, rename it to IMORA_{rest}");
        }
    }
}

impl Config {
    /// this server's own address, the links' fallback when no external domain is set.
    pub fn local_url(&self) -> String {
        format!("http://localhost:{}", self.listen.port())
    }

    pub fn from_env() -> anyhow::Result<Self> {
        let host = var("IMORA_HOST").unwrap_or_else(|| "0.0.0.0".into());
        let port: u16 = var("IMORA_PORT").map(|p| p.parse()).transpose()?.unwrap_or(2283);

        Ok(Self {
            listen: format!("{host}:{port}").parse()?,
            database_url: database_url()?,
            media_location: std::path::absolute(var("IMORA_MEDIA_LOCATION").unwrap_or_else(|| "/data".into()))?,
            web_root: var("IMORA_WEB_ROOT").map(PathBuf::from),
            geodata: var("IMORA_GEODATA").map_or_else(|| PathBuf::from("/build/geodata"), PathBuf::from),
            allow_setup: var("IMORA_ALLOW_SETUP").is_none_or(|v| v != "false"),
            helmet: helmet()?,
            redis: redis_info()?,
            workers: Workers::from_env(
                var("IMORA_WORKERS_INCLUDE").as_deref(),
                var("IMORA_WORKERS_EXCLUDE").as_deref(),
            )?,
        })
    }
}

/// the connection gallery's `REDIS_*` variables describe, or its base64 `ioredis://` options,
/// with gallery's defaults.
fn redis_info() -> anyhow::Result<redis::ConnectionInfo> {
    use redis::{ConnectionAddr, IntoConnectionInfo, RedisConnectionInfo};

    let mut host = var("REDIS_HOSTNAME").unwrap_or_else(|| "redis".into());
    let mut port: u16 = var("REDIS_PORT").map(|p| p.parse()).transpose()?.unwrap_or(6379);
    let mut db: i64 = var("REDIS_DBINDEX").map(|d| d.parse()).transpose()?.unwrap_or(0);
    let mut username = var("REDIS_USERNAME");
    let mut password = var("REDIS_PASSWORD");
    let mut socket = var("REDIS_SOCKET");

    if let Some(options) = var("REDIS_URL").and_then(|url| url.strip_prefix("ioredis://").map(str::to_string)) {
        use base64::Engine;
        let decoded = base64::engine::general_purpose::STANDARD.decode(options)?;
        let json: serde_json::Value = serde_json::from_slice(&decoded)?;
        let text = |key: &str| json.get(key).and_then(|v| v.as_str()).map(str::to_string);
        host = text("host").unwrap_or(host);
        port = json.get("port").and_then(|v| v.as_u64()).map_or(port, |p| p as u16);
        db = json.get("db").and_then(|v| v.as_i64()).unwrap_or(db);
        username = text("username").or(username);
        password = text("password").or(password);
        socket = text("path").or(socket);
    }

    let addr = match socket {
        Some(path) => ConnectionAddr::Unix(path.into()),
        None => ConnectionAddr::Tcp(host, port),
    };
    let mut redis = RedisConnectionInfo::default().set_db(db);
    if let Some(username) = username {
        redis = redis.set_username(username);
    }
    if let Some(password) = password {
        redis = redis.set_password(password);
    }
    Ok(addr.into_connection_info()?.set_redis_settings(redis))
}

fn var(key: &str) -> Option<String> {
    env::var(key).ok().filter(|v| !v.is_empty())
}

fn database_url() -> anyhow::Result<String> {
    if let Some(url) = var("DB_URL") {
        return Ok(Url::parse(&url)?.into());
    }

    let mut url = Url::parse("postgresql://localhost")?;
    url.set_host(Some(&var("DB_HOSTNAME").unwrap_or_else(|| "database".into())))?;
    url.set_port(Some(var("DB_PORT").map(|p| p.parse()).transpose()?.unwrap_or(5432)))
        .map_err(|_| anyhow::anyhow!("invalid DB_PORT"))?;
    url.set_username(&var("DB_USERNAME").unwrap_or_else(|| "postgres".into()))
        .map_err(|_| anyhow::anyhow!("invalid DB_USERNAME"))?;
    url.set_password(Some(&var("DB_PASSWORD").unwrap_or_else(|| "postgres".into())))
        .map_err(|_| anyhow::anyhow!("invalid DB_PASSWORD"))?;
    url.set_path(&var("DB_DATABASE_NAME").unwrap_or_else(|| "imora".into()));
    url.query_pairs_mut().append_pair("application_name", "imora").append_pair("sslmode", "disable");

    Ok(url.into())
}

/// `IMORA_HELMET_FILE` is `true` for gallery's bundled options or a path to a json file.
fn helmet() -> anyhow::Result<Option<serde_json::Value>> {
    match var("IMORA_HELMET_FILE").as_deref() {
        None | Some("false") => Ok(None),
        Some("true") => Ok(Some(serde_json::from_str(include_str!("../../../deploy/helmet.json"))?)),
        Some(path) => Ok(Some(serde_json::from_str(&std::fs::read_to_string(path)?)?)),
    }
}

/// imora's own version, from its manifest, reported to clients as `major.minor.patch`.
pub const VERSION: (u32, u32, u32) = (
    parse_u32(env!("CARGO_PKG_VERSION_MAJOR")),
    parse_u32(env!("CARGO_PKG_VERSION_MINOR")),
    parse_u32(env!("CARGO_PKG_VERSION_PATCH")),
);

/// where imora's releases live.
pub const REPOSITORY_URL: &str = "https://code.vexcited.com/imora/imora";

const fn parse_u32(digits: &str) -> u32 {
    let bytes = digits.as_bytes();
    let (mut value, mut i) = (0, 0);
    while i < bytes.len() {
        value = value * 10 + (bytes[i] - b'0') as u32;
        i += 1;
    }
    value
}

/// gallery's `IMORA_PROCESS_INVALID_IMAGES`, whether image decoding goes on past errors.
pub fn process_invalid_images() -> bool {
    std::env::var("IMORA_PROCESS_INVALID_IMAGES").as_deref() == Ok("true")
}
