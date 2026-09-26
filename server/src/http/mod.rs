//! request and response plumbing that mirrors gallery's nestjs and express stack.

pub mod body;
pub mod json_error;
pub mod middleware;
pub mod validate;

use std::collections::HashMap;

use axum::{
    extract::{FromRequestParts, Path},
    http::request::Parts,
};
use uuid::Uuid;

use crate::error::ApiError;

pub use body::{Body, Payload};
pub use validate::{Dto, Validator};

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
