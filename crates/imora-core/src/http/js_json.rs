//! [`JsJson`], axum's `Json` with numbers printed like `JSON.stringify` prints them.

use axum::{
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use serde::Serialize;

use crate::error::ApiError;

/// a json body already written, such as the text of a typed response.
pub struct RawJson(pub Vec<u8>);

impl RawJson {
    /// `value` written like `JSON.stringify`.
    pub fn of<T: Serialize>(value: &T) -> Result<Self, ApiError> {
        imora_js::to_vec(value).map(Self).map_err(ApiError::from)
    }
}

impl IntoResponse for RawJson {
    fn into_response(self) -> Response {
        ([(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))], self.0).into_response()
    }
}

/// a json response body written the way gallery's `JSON.stringify` writes it: integers keep their
/// digits, floats print like `Number.prototype.toString()`, see [`imora_js::JsFormatter`].
pub struct JsJson<T>(pub T);

impl<T: Serialize> IntoResponse for JsJson<T> {
    fn into_response(self) -> Response {
        match imora_js::to_vec(&self.0) {
            Ok(bytes) => {
                ([(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))], bytes).into_response()
            }
            Err(error) => ApiError::internal(format_args!("json error: {error}")).into_response(),
        }
    }
}
