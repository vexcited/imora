//! the part of gallery's `MachineLearningRepository` smart search needs: encoding a text query
//! into a clip embedding. a synchronous request to the machine learning server, not a job.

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

    /// `predict`: healthy servers first, the first good answer wins.
    async fn predict(&self, urls: &[String], entries: &Value, text: &str) -> ApiResult<Value> {
        let deadline = tokio::time::Instant::now() + TEXT_TIMEOUT;
        let ordered: Vec<&String> = {
            let healthy = self.healthy.lock().unwrap();
            let is_healthy = |url: &String| healthy.get(url).copied().unwrap_or(false);
            urls.iter().filter(|u| is_healthy(u)).chain(urls.iter().filter(|u| !is_healthy(u))).collect()
        };

        for url in ordered {
            // `new URL('predict', url)`, which replaces the last path segment.
            let Ok(endpoint) = url::Url::parse(url).and_then(|base| base.join("predict")) else {
                self.healthy.lock().unwrap().insert(url.clone(), false);
                continue;
            };
            let form =
                reqwest::multipart::Form::new().text("entries", entries.to_string()).text("text", text.to_string());
            let request = self.http.post(endpoint).multipart(form).send();
            match tokio::time::timeout_at(deadline, request).await {
                // the budget is spent, the remaining servers cannot be tried.
                Err(_) => return Err(ApiError::internal("machine learning request timed out")),
                Ok(Ok(response)) if response.status().is_success() => {
                    let body = tokio::time::timeout_at(deadline, response.json::<Value>())
                        .await
                        .map_err(|_| ApiError::internal("machine learning request timed out"))?
                        .map_err(ApiError::internal)?;
                    self.healthy.lock().unwrap().insert(url.clone(), true);
                    return Ok(body);
                }
                Ok(Ok(response)) => {
                    tracing::warn!(url, status = %response.status(), "machine learning request failed");
                }
                Ok(Err(error)) => tracing::warn!(url, %error, "machine learning request failed"),
            }
            self.healthy.lock().unwrap().insert(url.clone(), false);
        }
        Err(ApiError::internal(format_args!("Machine learning request '{entries}' failed for all URLs")))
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
        let response = self.predict(urls, &entries, text).await?;
        let embedding = match &response["clip"] {
            Value::String(embedding) => embedding.clone(),
            other => other.to_string(),
        };
        self.remember(key, embedding.clone());
        Ok(embedding)
    }
}
