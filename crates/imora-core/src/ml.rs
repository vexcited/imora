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

use serde::{Deserialize, Serialize};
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

/// a server that stops answering mid request is given up on after this long without a byte, long
/// enough for a first request that downloads its model.
const READ_TIMEOUT: Duration = Duration::from_secs(300);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// where an automatic limit starts and how far it may grow.
const START_LIMIT: f64 = 2.0;
const MAX_LIMIT: f64 = 32.0;

/// one entry of `machineLearning.servers`, in priority order.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    #[serde(default)]
    pub name: String,
    pub url: String,
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// only used while no other server answers, like a slow one on the same machine.
    #[serde(default)]
    pub fallback: bool,
    /// requests in flight at once, 0 for a limit learnt from its latency.
    #[serde(default)]
    pub concurrency: usize,
    #[serde(default)]
    pub spatial_scene: SpatialSceneOverrides,
    /// a plain `urls` entry: never held back, as before there were limits.
    #[serde(skip)]
    pub unlimited: bool,
}

/// the Spatial Scene options a server runs with, `None` keeping the global ones.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct SpatialSceneOverrides {
    #[serde(default)]
    pub cpu: Option<bool>,
    #[serde(default)]
    pub canvases: Option<String>,
}

fn enabled() -> bool {
    true
}

impl Server {
    /// a plain `machineLearning.urls` entry, as every server was before the list.
    pub fn from_url(url: &str) -> Self {
        Self {
            name: String::new(),
            url: url.to_string(),
            enabled: true,
            fallback: false,
            concurrency: 0,
            spatial_scene: SpatialSceneOverrides::default(),
            unlimited: true,
        }
    }

    /// the request with this server's overrides, the depth options for now.
    fn entries(&self, entries: &Value) -> Value {
        let mut entries = entries.clone();
        if let Some(Value::Object(depth)) = entries.pointer_mut("/depth-estimation/depth") {
            let options = depth.entry("options").or_insert_with(|| json!({}));
            if let Some(cpu) = self.spatial_scene.cpu {
                options["cpu"] = cpu.into();
            }
            if let Some(canvases) = &self.spatial_scene.canvases {
                options["canvases"] = canvases.as_str().into();
            }
        }
        entries
    }
}

/// `machineLearning.servers` when there are any, else `machineLearning.urls`.
pub fn servers(config: &Value) -> Vec<Server> {
    let listed: Vec<Server> = config
        .pointer("/machineLearning/servers")
        .cloned()
        .and_then(|servers| serde_json::from_value(servers).ok())
        .unwrap_or_default();
    if !listed.is_empty() {
        return listed;
    }
    config
        .pointer("/machineLearning/urls")
        .and_then(Value::as_array)
        .map(|urls| urls.iter().filter_map(Value::as_str).map(Server::from_url).collect())
        .unwrap_or_default()
}

/// what the pool knows of a server while it runs.
struct Live {
    in_flight: usize,
    /// the automatic limit, fractional so it grows by one per round trip.
    limit: f64,
    /// the fastest recent answer and a moving average, in milliseconds.
    base: f64,
    average: f64,
    served: u64,
    failed: u64,
}

impl Default for Live {
    fn default() -> Self {
        Self { in_flight: 0, limit: START_LIMIT, base: 0.0, average: 0.0, served: 0, failed: 0 }
    }
}

impl Live {
    fn cap(&self, server: &Server) -> usize {
        if server.unlimited {
            usize::MAX
        } else if server.concurrency > 0 {
            server.concurrency
        } else {
            (self.limit.floor() as usize).max(1)
        }
    }

    /// a vegas like rule: more requests while answers stay near the fastest seen, fewer once they
    /// queue up somewhere, at the server or on a slow link. the fastest seen creeps up so a server
    /// that moved to a slower network is learnt again.
    fn answered(&mut self, elapsed: Duration, was_full: bool) {
        let ms = elapsed.as_secs_f64() * 1000.0;
        self.served += 1;
        self.base = if self.base == 0.0 { ms } else { ms.min(self.base * 1.01) };
        self.average = if self.average == 0.0 { ms } else { self.average * 0.8 + ms * 0.2 };
        if self.average > self.base * 2.5 {
            self.limit = (self.limit * 0.9).max(1.0);
        } else if self.average <= self.base * 1.5 && was_full {
            self.limit = (self.limit + 1.0 / self.limit).min(MAX_LIMIT);
        }
    }

    fn failed(&mut self) {
        self.failed += 1;
        self.limit = (self.limit / 2.0).max(1.0);
    }
}

/// a server's state for the admin page.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    pub url: String,
    pub healthy: bool,
    pub in_flight: usize,
    /// 0 for a plain `urls` entry, which has none.
    pub limit: usize,
    pub average_ms: u64,
    pub served: u64,
    pub failed: u64,
}

pub struct MachineLearning {
    http: reqwest::Client,
    healthy: Mutex<HashMap<String, bool>>,
    cache: Mutex<VecDeque<(String, String)>>,
    /// with availability checks off every server counts as healthy, tried in the configured order.
    checks_enabled: AtomicBool,
    health: tokio::sync::Mutex<Option<(bool, Instant)>>,
    pool: Mutex<HashMap<String, Live>>,
    freed: tokio::sync::Notify,
}

impl Default for MachineLearning {
    fn default() -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .build()
            .unwrap_or_default();
        Self {
            http,
            healthy: Mutex::default(),
            cache: Mutex::default(),
            checks_enabled: AtomicBool::default(),
            health: tokio::sync::Mutex::default(),
            pool: Mutex::default(),
            freed: tokio::sync::Notify::new(),
        }
    }
}

/// `IMORA_MACHINE_LEARNING_CLOSE_CONNECTIONS` asks for `Connection: close` on every request.
fn close_connections() -> bool {
    std::env::var("IMORA_MACHINE_LEARNING_CLOSE_CONNECTIONS").is_ok_and(|v| v == "true")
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

    /// `ping` for `getMlHealth`: whether any enabled server answers, cached for 30 seconds, concurrent
    /// callers share one request.
    pub async fn health(&self, servers: &[Server]) -> bool {
        let mut cached = self.health.lock().await;
        if let Some((value, at)) = *cached
            && at.elapsed() < HEALTH_TTL
        {
            return value;
        }
        let pings = servers.iter().filter(|s| s.enabled).map(|s| self.ping_url(&s.url, Duration::from_millis(2000)));
        let value = futures_util::future::join_all(pings).await.into_iter().any(|up| up);
        *cached = Some((value, Instant::now()));
        value
    }

    /// one round of `tick`: forgets servers no longer configured and pings the others.
    async fn check_all(&self, config: &crate::system_config::MachineLearningConfig) {
        let urls: Vec<String> = config.pool().into_iter().filter(|s| s.enabled).map(|s| s.url).collect();
        self.healthy.lock().unwrap().retain(|url, _| urls.contains(url));
        self.pool.lock().unwrap().retain(|url, live| urls.contains(url) || live.in_flight > 0);
        let enabled = config.enabled && config.availability_checks.enabled;
        self.checks_enabled.store(enabled, Ordering::Relaxed);
        if !enabled {
            return;
        }
        let timeout = Duration::from_millis(config.availability_checks.timeout);
        let checks = urls.iter().map(|url| async move { (url, self.ping_url(url, timeout).await) });
        for (url, healthy) in futures_util::future::join_all(checks).await {
            self.set_healthy(url, healthy);
        }
        // a server back online may take the requests waiting for a slot.
        self.freed.notify_waiters();
    }

    /// the servers a request may go to now: the healthy ones that are not fallbacks, else the
    /// healthy fallbacks, else every enabled server in case the checks are behind.
    fn tier<'a>(&self, servers: &'a [Server]) -> Vec<&'a Server> {
        let enabled: Vec<&Server> = servers.iter().filter(|s| s.enabled).collect();
        let healthy: Vec<&Server> = enabled.iter().copied().filter(|s| self.is_healthy(&s.url)).collect();
        let primary: Vec<&Server> = healthy.iter().copied().filter(|s| !s.fallback).collect();
        if !primary.is_empty() {
            primary
        } else if !healthy.is_empty() {
            healthy
        } else {
            enabled
        }
    }

    /// how many requests the servers in use take at once, what the machine learning queues run.
    /// none for plain `urls`, which leave the queues as configured.
    pub fn capacity(&self, servers: &[Server]) -> Option<usize> {
        let pool = self.pool.lock().unwrap();
        let tier = self.tier(servers);
        if tier.is_empty() || tier.iter().any(|s| s.unlimited) {
            return None;
        }
        let fresh = Live::default();
        Some(tier.iter().map(|s| pool.get(&s.url).unwrap_or(&fresh).cap(s)).sum::<usize>().max(1))
    }

    /// the first server of the tier with a free slot, in priority order, waiting for one when all
    /// are busy. a text query skips the limits, someone is waiting on it.
    async fn acquire(&self, servers: &[Server], urgent: bool) -> Option<Server> {
        loop {
            let freed = self.freed.notified();
            tokio::pin!(freed);
            freed.as_mut().enable();
            {
                let tier = self.tier(servers);
                if tier.is_empty() {
                    return None;
                }
                let mut pool = self.pool.lock().unwrap();
                for server in &tier {
                    let live = pool.entry(server.url.clone()).or_default();
                    if urgent || live.in_flight < live.cap(server) {
                        live.in_flight += 1;
                        return Some((*server).clone());
                    }
                }
            }
            // health changes do not always free a slot, so the tier is looked at again now and then.
            let _ = tokio::time::timeout(Duration::from_secs(1), freed).await;
        }
    }

    fn release(&self, server: &Server, answered: Option<Duration>) {
        {
            let mut pool = self.pool.lock().unwrap();
            let live = pool.entry(server.url.clone()).or_default();
            let was_full = live.in_flight >= live.cap(server);
            live.in_flight = live.in_flight.saturating_sub(1);
            match answered {
                Some(elapsed) => live.answered(elapsed, was_full),
                None => live.failed(),
            }
        }
        self.freed.notify_waiters();
    }

    /// what each configured server is doing, for the admin page.
    pub fn status(&self, servers: &[Server]) -> Vec<ServerStatus> {
        let pool = self.pool.lock().unwrap();
        servers
            .iter()
            .map(|server| {
                let fresh = Live::default();
                let live = pool.get(&server.url).unwrap_or(&fresh);
                ServerStatus {
                    url: server.url.clone(),
                    healthy: server.enabled && self.is_healthy(&server.url),
                    in_flight: live.in_flight,
                    limit: if server.unlimited { 0 } else { live.cap(server) },
                    average_ms: live.average.round() as u64,
                    served: live.served,
                    failed: live.failed,
                }
            })
            .collect()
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

    /// `predict`: the best server with a free slot, then the others when it fails, the first good
    /// answer wins. `timeout` is one budget for every server, images have none.
    pub async fn predict(
        &self,
        servers: &[Server],
        entries: &Value,
        payload: Payload,
        timeout: Option<Duration>,
    ) -> anyhow::Result<Value> {
        let deadline = timeout.map(|t| tokio::time::Instant::now() + t);
        async fn within<T>(
            deadline: Option<tokio::time::Instant>,
            future: impl std::future::Future<Output = T>,
        ) -> Result<T, ()> {
            match deadline {
                Some(deadline) => tokio::time::timeout_at(deadline, future).await.map_err(|_| ()),
                None => Ok(future.await),
            }
        }

        let urgent = matches!(payload, Payload::Text(_));
        let mut left: Vec<Server> = servers.to_vec();
        loop {
            let Ok(Some(server)) = within(deadline, self.acquire(&left, urgent)).await else {
                break;
            };
            left.retain(|s| s.url != server.url);
            let url = &server.url;
            // `new URL('predict', url)`, which replaces the last path segment.
            let Ok(endpoint) = url::Url::parse(url).and_then(|base| base.join("predict")) else {
                self.release(&server, None);
                self.set_healthy(url, false);
                continue;
            };
            let sent = server.entries(entries);
            let form = reqwest::multipart::Form::new().text("entries", sent.to_string());
            let form = match &payload {
                Payload::Text(text) => form.text("text", text.clone()),
                Payload::Image(bytes) => form.part(
                    "image",
                    reqwest::multipart::Part::bytes(bytes.clone())
                        .file_name("blob")
                        .mime_str("application/octet-stream")?,
                ),
            };
            let started = Instant::now();
            let request = self.with_headers(self.http.post(endpoint)).multipart(form).send();
            let outcome = match within(deadline, request).await {
                Err(()) => {
                    self.release(&server, None);
                    // the budget is spent, the remaining servers cannot be tried.
                    anyhow::bail!("machine learning request timed out");
                }
                Ok(Ok(response)) if response.status().is_success() => {
                    match within(deadline, response.json::<Value>()).await {
                        Ok(Ok(body)) => Ok(body),
                        Ok(Err(error)) => Err(error.to_string()),
                        Err(()) => {
                            self.release(&server, None);
                            anyhow::bail!("machine learning request timed out");
                        }
                    }
                }
                Ok(Ok(response)) => Err(format!(
                    "failed with status {}: {}",
                    response.status().as_u16(),
                    response.status().canonical_reason().unwrap_or_default()
                )),
                Ok(Err(error)) => Err(format!("failed {error}")),
            };
            match outcome {
                Ok(body) => {
                    self.release(&server, Some(started.elapsed()));
                    self.set_healthy(url, true);
                    return Ok(body);
                }
                Err(error) => {
                    self.release(&server, None);
                    tracing::warn!("Machine learning request to \"{url}\" {error}");
                    self.set_healthy(url, false);
                }
            }
        }
        anyhow::bail!("Machine learning request '{entries}' failed for all URLs")
    }

    /// `encodeImage`: the clip embedding of a picture, as the server's json text.
    pub async fn encode_image(
        &self,
        servers: &[Server],
        model: &str,
        path: &std::path::Path,
    ) -> anyhow::Result<String> {
        let entries = json!({ "clip": { "visual": { "modelName": model } } });
        let response = self.predict(servers, &entries, Payload::Image(tokio::fs::read(path).await?), None).await?;
        Ok(match &response["clip"] {
            Value::String(embedding) => embedding.clone(),
            other => other.to_string(),
        })
    }

    /// `encodeText`, cached per model, query and language like gallery's search service.
    pub async fn encode_text(
        &self,
        servers: &[Server],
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
            .predict(servers, &entries, Payload::Text(text.to_string()), Some(TEXT_TIMEOUT))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn server(url: &str, concurrency: usize, fallback: bool) -> Server {
        Server { concurrency, fallback, unlimited: false, ..Server::from_url(url) }
    }

    fn healthy(ml: &MachineLearning, up: &[&str]) {
        ml.checks_enabled.store(true, Ordering::Relaxed);
        for url in up {
            ml.set_healthy(url, true);
        }
    }

    #[tokio::test]
    async fn fills_servers_in_priority_order() {
        let ml = MachineLearning::default();
        let servers = [server("http://mac", 2, false), server("http://linux", 1, false)];
        healthy(&ml, &["http://mac", "http://linux"]);
        let mut picked = Vec::new();
        for _ in 0..3 {
            picked.push(ml.acquire(&servers, false).await.unwrap().url);
        }
        assert_eq!(picked, ["http://mac", "http://mac", "http://linux"]);
        assert_eq!(ml.capacity(&servers), Some(3));
        let waiting = tokio::time::timeout(Duration::from_millis(50), ml.acquire(&servers, false)).await;
        assert!(waiting.is_err(), "every slot is taken");
        assert_eq!(ml.acquire(&servers, true).await.unwrap().url, "http://mac", "a text query skips the limits");
    }

    #[tokio::test]
    async fn keeps_a_fallback_for_when_nothing_else_answers() {
        let ml = MachineLearning::default();
        let servers = [server("http://linux", 1, false), server("http://local", 1, true)];
        healthy(&ml, &["http://linux", "http://local"]);
        assert_eq!(ml.acquire(&servers, false).await.unwrap().url, "http://linux");
        let busy = tokio::time::timeout(Duration::from_millis(50), ml.acquire(&servers, false)).await;
        assert!(busy.is_err(), "a fallback takes no overflow");
        ml.set_healthy("http://linux", false);
        assert_eq!(ml.acquire(&servers, false).await.unwrap().url, "http://local");
        assert_eq!(ml.capacity(&servers), Some(1));
    }

    #[test]
    fn learns_a_limit_from_latency() {
        let auto = server("http://gpu", 0, false);
        let mut live = Live::default();
        for _ in 0..20 {
            live.answered(Duration::from_millis(100), true);
        }
        assert!(live.cap(&auto) > START_LIMIT as usize, "fast answers grow the limit");
        let grown = live.limit;
        for _ in 0..20 {
            live.answered(Duration::from_millis(1000), true);
        }
        assert!(live.limit < grown, "answers queueing up shrink it");
        live.failed();
        assert!(live.limit >= 1.0);
        assert_eq!(server("http://fixed", 3, false).concurrency, 3);
        assert_eq!(live.cap(&server("http://fixed", 3, false)), 3, "a fixed limit stays");
    }

    #[test]
    fn applies_a_servers_depth_options() {
        let mut mac = server("http://mac", 0, false);
        mac.spatial_scene = SpatialSceneOverrides { cpu: Some(true), canvases: Some("compact".into()) };
        let entries = json!({ "depth-estimation": { "depth": { "modelName": "m", "options": { "cpu": false, "canvases": "all" } } } });
        let sent = mac.entries(&entries);
        assert_eq!(sent["depth-estimation"]["depth"]["options"], json!({ "cpu": true, "canvases": "compact" }));
        assert_eq!(server("http://linux", 0, false).entries(&entries), entries, "no overrides, nothing changes");
        let clip = json!({ "clip": { "visual": { "modelName": "c" } } });
        assert_eq!(mac.entries(&clip), clip);
    }

    #[test]
    fn reads_servers_and_falls_back_to_urls() {
        let legacy = json!({ "machineLearning": { "urls": ["http://a", "http://b"], "servers": [] } });
        let found = servers(&legacy);
        assert_eq!(found.iter().map(|s| s.url.as_str()).collect::<Vec<_>>(), ["http://a", "http://b"]);
        assert!(found.iter().all(|s| s.unlimited));
        let ml = MachineLearning::default();
        assert_eq!(ml.capacity(&found), None, "plain urls leave the queues as configured");

        let listed = json!({ "machineLearning": { "urls": ["http://a"], "servers": [
            { "name": "mac", "url": "http://mac", "concurrency": 4, "spatialScene": { "cpu": null, "canvases": "compact" } },
            { "url": "http://local", "fallback": true }
        ] } });
        let found = servers(&listed);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].concurrency, found[0].spatial_scene.canvases.as_deref()), (4, Some("compact")));
        assert!(found[1].fallback && found[1].enabled && !found[1].unlimited);
    }
}
