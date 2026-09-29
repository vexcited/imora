//! request and response plumbing that mirrors gallery's nestjs and express stack.

pub mod body;
pub mod compression;
pub mod files;
mod js_json;
pub mod json_error;
pub mod middleware;
pub mod validate;

use std::collections::HashMap;

use serde_json::{Map, Value};

use axum::{
    extract::{FromRequestParts, Path},
    http::request::Parts,
};
use uuid::Uuid;

use crate::error::ApiError;

pub use body::{Body, Payload};
pub use js_json::{JsJson, RawJson};
pub use validate::{Dto, Validator};

/// the query string as express 5's `simple` parser reads it: repeated keys
/// become arrays, everything else is a string.
pub fn query_map(query: Option<&str>) -> Map<String, Value> {
    let mut map = Map::new();
    for (key, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        let value = Value::String(value.into_owned());
        match map.get_mut(key.as_ref()) {
            None => {
                map.insert(key.into_owned(), value);
            }
            Some(Value::Array(items)) => items.push(value),
            Some(existing) => *existing = Value::Array(vec![existing.take(), value]),
        }
    }
    map
}

/// path parameters validated against a gallery param dto.
pub struct Params<T>(pub T);

impl<T: Dto, S: Send + Sync> FromRequestParts<S> for Params<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let Path(params) = Path::<HashMap<String, String>>::from_request_parts(parts, state)
            .await
            .map_err(|error| ApiError::bad_request(error.body_text()))?;
        let map: Map<String, Value> = params.into_iter().map(|(k, v)| (k, Value::String(v))).collect();
        validate::parse_query(&map).map(Self)
    }
}

/// a query string validated against a gallery query dto.
pub struct Query<T>(pub T);

impl<T: Dto, S: Send + Sync> FromRequestParts<S> for Query<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        validate::parse_query(&query_map(parts.uri.query())).map(Self)
    }
}

/// the `:id` path parameter, validated like gallery's `UUIDParamDto`.
pub struct Id(pub Uuid);

impl<S: Send + Sync> FromRequestParts<S> for Id {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let Path(params) = Path::<HashMap<String, String>>::from_request_parts(parts, state)
            .await
            .map_err(|error| ApiError::bad_request(error.body_text()))?;

        validate::uuid_param(params.get("id").map(String::as_str).unwrap_or_default()).map(Self)
    }
}
