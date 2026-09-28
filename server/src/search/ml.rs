//! gallery's `MachineLearningRepository`: text queries for smart search, images for the jobs that
//! encode, detect and read them.

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::error::{ApiError, ApiResult};

/// `encodeText` gives the machine learning servers 15 seconds together.
const TEXT_TIMEOUT: Duration = Duration::from_secs(15);
/// `embeddingCache`, a 100 entry lru map in gallery's `SearchService`.
const CACHE_SIZE: usize = 100;

/// what a `predict` call sends besides its entries.
pub enum Payload {
    Text(String),
    /// the file's bytes, sent as a `Blob` like gallery's `FormData`.
    Image(Vec<u8>),
}

/// `/server/ml-health` answers from a 30 second cache.
const HEALTH_TTL: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct MachineLearning {
    http: reqwest::Client,
    healthy: Mutex<HashMap<String, bool>>,
    cache: Mutex<VecDeque<(String, String)>>,
    /// with availability checks off every server counts as healthy, tried in the configured order.
    checks_enabled: AtomicBool,
    health: tokio::sync::Mutex<Option<(bool, Instant)>>,
}

/// `IMMICH_MACHINE_LEARNING_CLOSE_CONNECTIONS` asks for `Connection: close` on every request.
fn close_connections() -> bool {
    std::env::var("IMMICH_MACHINE_LEARNING_CLOSE_CONNECTIONS").is_ok_and(|v| v == "true")
}

impl MachineLearning {
    fn with_headers(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if close_connections() { request.header("connection", "close") } else { request }
    }

    /// `setHealthy`, logging each change like gallery.
    fn set_healthy(&self, url: &str, healthy: bool) {
        let mut map = self.healthy.lock().unwrap();
        if map.get(url) != Some(&healthy) {
            tracing::info!("Machine learning server became {} ({url}).", if healthy { "healthy" } else { "unhealthy" });
        }
        map.insert(url.to_string(), healthy);
    }

    fn is_healthy(&self, url: &str) -> bool {
        !self.checks_enabled.load(Ordering::Relaxed) || self.healthy.lock().unwrap().get(url).copied().unwrap_or(false)
    }

    /// `GET <url>/ping`, true on a 2xx answer within `timeout`.
    async fn ping_url(&self, url: &str, timeout: Duration) -> bool {
        let Ok(endpoint) = url::Url::parse(url).and_then(|base| base.join("ping")) else { return false };
        let request = self.with_headers(self.http.get(endpoint)).timeout(timeout).send();
        matches!(request.await, Ok(response) if response.status().is_success())
    }

    /// `ping` for `getMlHealth`: the first configured server, cached for 30 seconds, concurrent
    /// callers share one request.
    pub async fn health(&self, urls: &[String]) -> bool {
        let mut cached = self.health.lock().await;
        if let Some((value, at)) = *cached
            && at.elapsed() < HEALTH_TTL
        {
            return value;
        }
        let value = match urls.first() {
            Some(url) => self.ping_url(url, Duration::from_millis(2000)).await,
            None => false,
        };
        *cached = Some((value, Instant::now()));
        value
    }

    /// one round of `tick`: forgets servers no longer configured and pings the others.
    async fn check_all(&self, config: &crate::system_config::MachineLearningConfig) {
        self.healthy.lock().unwrap().retain(|url, _| config.urls.contains(url));
        let enabled = config.enabled && config.availability_checks.enabled;
        self.checks_enabled.store(enabled, Ordering::Relaxed);
        if !enabled {
            return;
        }
        let timeout = Duration::from_millis(config.availability_checks.timeout);
        let checks = config.urls.iter().map(|url| async move { (url, self.ping_url(url, timeout).await) });
        for (url, healthy) in futures_util::future::join_all(checks).await {
            self.set_healthy(url, healthy);
        }
    }
    fn cached(&self, key: &str) -> Option<String> {
        let mut cache = self.cache.lock().unwrap();
        let index = cache.iter().position(|(k, _)| k == key)?;
        let entry = cache.remove(index)?;
        let embedding = entry.1.clone();
        cache.push_back(entry);
        Some(embedding)
    }

    fn remember(&self, key: String, embedding: String) {
        let mut cache = self.cache.lock().unwrap();
        cache.retain(|(k, _)| *k != key);
        if cache.len() == CACHE_SIZE {
            cache.pop_front();
        }
        cache.push_back((key, embedding));
    }

    /// `predict`: healthy servers first, the first good answer wins. `timeout` is one budget for
    /// every server, images have none.
    pub async fn predict(
        &self,
        urls: &[String],
        entries: &Value,
        payload: Payload,
        timeout: Option<Duration>,
    ) -> anyhow::Result<Value> {
        let deadline = timeout.map(|t| tokio::time::Instant::now() + t);
        let ordered: Vec<&String> =
            urls.iter().filter(|u| self.is_healthy(u)).chain(urls.iter().filter(|u| !self.is_healthy(u))).collect();
        async fn within<T>(
            deadline: Option<tokio::time::Instant>,
            future: impl std::future::Future<Output = T>,
        ) -> Result<T, ()> {
            match deadline {
                Some(deadline) => tokio::time::timeout_at(deadline, future).await.map_err(|_| ()),
                None => Ok(future.await),
            }
        }

        for url in ordered {
            // `new URL('predict', url)`, which replaces the last path segment.
            let Ok(endpoint) = url::Url::parse(url).and_then(|base| base.join("predict")) else {
                self.set_healthy(url, false);
                continue;
            };
            let form = reqwest::multipart::Form::new().text("entries", entries.to_string());
            let form = match &payload {
                Payload::Text(text) => form.text("text", text.clone()),
                Payload::Image(bytes) => form.part(
                    "image",
                    reqwest::multipart::Part::bytes(bytes.clone())
                        .file_name("blob")
                        .mime_str("application/octet-stream")?,
                ),
            };
            let request = self.with_headers(self.http.post(endpoint)).multipart(form).send();
            match within(deadline, request).await {
                // the budget is spent, the remaining servers cannot be tried.
                Err(()) => anyhow::bail!("machine learning request timed out"),
                Ok(Ok(response)) if response.status().is_success() => {
                    let body = within(deadline, response.json::<Value>())
                        .await
                        .map_err(|()| anyhow::anyhow!("machine learning request timed out"))??;
                    self.set_healthy(url, true);
                    return Ok(body);
                }
                Ok(Ok(response)) => {
                    tracing::warn!(
                        "Machine learning request to \"{url}\" failed with status {}: {}",
                        response.status().as_u16(),
                        response.status().canonical_reason().unwrap_or_default()
                    );
                }
                Ok(Err(error)) => tracing::warn!("Machine learning request to \"{url}\" failed {error}"),
            }
            self.set_healthy(url, false);
        }
        anyhow::bail!("Machine learning request '{entries}' failed for all URLs")
    }

    /// `encodeImage`: the clip embedding of a picture, as the server's json text.
    pub async fn encode_image(&self, urls: &[String], model: &str, path: &std::path::Path) -> anyhow::Result<String> {
        let entries = json!({ "clip": { "visual": { "modelName": model } } });
        let response = self.predict(urls, &entries, Payload::Image(tokio::fs::read(path).await?), None).await?;
        Ok(match &response["clip"] {
            Value::String(embedding) => embedding.clone(),
            other => other.to_string(),
        })
    }

    /// `encodeText`, cached per model, query and language like gallery's search service.
    pub async fn encode_text(
        &self,
        urls: &[String],
        model: &str,
        text: &str,
        language: Option<&str>,
    ) -> ApiResult<String> {
        // gallery concatenates `undefined` into the key for a missing language.
        let key = format!("{model}{text}{}", language.unwrap_or("undefined"));
        if let Some(embedding) = self.cached(&key) {
            return Ok(embedding);
        }

        let mut options = serde_json::Map::new();
        if let Some(language) = language {
            options.insert("language".into(), language.into());
        }
        let entries = json!({ "clip": { "textual": { "modelName": model, "options": options } } });
        let response = self
            .predict(urls, &entries, Payload::Text(text.to_string()), Some(TEXT_TIMEOUT))
            .await
            .map_err(|error| ApiError::internal(format_args!("{error}")))?;
        let embedding = match &response["clip"] {
            Value::String(embedding) => embedding.clone(),
            other => other.to_string(),
        };
        self.remember(key, embedding.clone());
        Ok(embedding)
    }
}

/// gallery's availability checks, `setup` on every config load: pings each server on the configured
/// interval, the config is read again every round so changes apply on the next one.
pub fn start_checks(state: crate::state::AppState) {
    tokio::spawn(async move {
        loop {
            let config = crate::system_config::SystemConfig::load(&mut state.db()).await;
            let interval = match config {
                Ok(config) => {
                    let ml = config.machine_learning;
                    state.machine_learning.check_all(&ml).await;
                    ml.availability_checks.interval
                }
                Err(error) => {
                    tracing::warn!("could not read the config for machine learning checks: {error:?}");
                    30_000
                }
            };
            tokio::time::sleep(Duration::from_millis(interval.max(1_000))).await;
        }
    });
}
