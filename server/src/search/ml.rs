//! gallery's `MachineLearningRepository`: text queries for smart search, images for the jobs that
//! encode, detect and read them.

use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
    time::Duration,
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

#[derive(Default)]
pub struct MachineLearning {
    http: reqwest::Client,
    healthy: Mutex<HashMap<String, bool>>,
    cache: Mutex<VecDeque<(String, String)>>,
}

impl MachineLearning {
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
        let ordered: Vec<&String> = {
            let healthy = self.healthy.lock().unwrap();
            let is_healthy = |url: &String| healthy.get(url).copied().unwrap_or(false);
            urls.iter().filter(|u| is_healthy(u)).chain(urls.iter().filter(|u| !is_healthy(u))).collect()
        };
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
                self.healthy.lock().unwrap().insert(url.clone(), false);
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
            let request = self.http.post(endpoint).multipart(form).send();
            match within(deadline, request).await {
                // the budget is spent, the remaining servers cannot be tried.
                Err(()) => anyhow::bail!("machine learning request timed out"),
                Ok(Ok(response)) if response.status().is_success() => {
                    let body = within(deadline, response.json::<Value>())
                        .await
                        .map_err(|()| anyhow::anyhow!("machine learning request timed out"))??;
                    self.healthy.lock().unwrap().insert(url.clone(), true);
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
            self.healthy.lock().unwrap().insert(url.clone(), false);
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
