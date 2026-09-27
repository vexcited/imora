//! request bodies parsed like gallery's express setup: body-parser json in strict
//! mode and urlencoded, anything else leaves the body `undefined`.

use axum::{
    body::to_bytes,
    extract::{FromRequest, Request},
    http::header::CONTENT_TYPE,
};
use serde_json::{Map, Value};

use super::{
    json_error,
    validate::{self, Dto},
};
use crate::error::ApiError;

const LIMIT: usize = 10 * 1024 * 1024;

/// the parsed body, `None` when there is none, like `req.body` being `undefined`.
pub struct Payload(pub Option<Value>);

impl Payload {
    pub fn parse<T: Dto>(&self) -> Result<T, ApiError> {
        validate::parse(self.0.as_ref())
    }
}

fn media_type(req: &Request) -> String {
    req.headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

fn urlencoded(bytes: &[u8]) -> Value {
    let mut map = Map::new();
    for (key, value) in url::form_urlencoded::parse(bytes) {
        let value = Value::String(value.into_owned());
        match map.get_mut(key.as_ref()) {
            Some(Value::Array(values)) => values.push(value),
            Some(existing) => *existing = Value::Array(vec![existing.take(), value]),
            None => {
                map.insert(key.into_owned(), value);
            }
        }
    }
    Value::Object(map)
}

impl<S: Send + Sync> FromRequest<S> for Payload {
    type Rejection = ApiError;

    async fn from_request(req: Request, _: &S) -> Result<Self, Self::Rejection> {
        let kind = media_type(&req);
        if kind != "application/json" && kind != "application/x-www-form-urlencoded" {
            return Ok(Self(None));
        }

        let bytes = to_bytes(req.into_body(), LIMIT).await.map_err(|_| {
            ApiError::new(axum::http::StatusCode::PAYLOAD_TOO_LARGE, "request entity too large").body_parser()
        })?;

        if bytes.is_empty() {
            return Ok(Self(Some(Value::Object(Map::new()))));
        }

        if kind == "application/x-www-form-urlencoded" {
            return Ok(Self(Some(urlencoded(&bytes))));
        }

        let text = String::from_utf8_lossy(&bytes);
        if let Some(message) = json_error::strict_error(&text) {
            return Err(ApiError::bad_request(message).body_parser());
        }

        serde_json::from_str(&text)
            .map(|value| Self(Some(value)))
            .map_err(|error| ApiError::bad_request(error.to_string()).body_parser())
    }
}

/// a validated body, see [`Dto`].
pub struct Body<T>(pub T);

impl<T: Dto, S: Send + Sync> FromRequest<S> for Body<T> {
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        Payload::from_request(req, state).await?.parse().map(Self)
    }
}
