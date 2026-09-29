use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use serde_json::json;

pub type ApiResult<T> = Result<T, ApiError>;

/// an unexpected error raised inside a route handler, which gallery reports as
/// `Failed to <handler name>`, see `routes::route_errors`.
#[derive(Clone, Copy)]
pub struct RouteError;

/// set on answers from express' body parser, which runs before gallery assigns a correlation id.
#[derive(Debug, Clone, Copy)]
pub struct BodyParserError;

/// an error rendered with the same `{ "message": ... }` body gallery returns.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
    pub errors: Option<serde_json::Value>,
    /// an object `HttpException` body, sent as it is.
    pub body: Option<Box<serde_json::Value>>,
    in_route: bool,
    body_parser: bool,
}

impl ApiError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self { status, message: message.into(), errors: None, body: None, in_route: false, body_parser: false }
    }

    /// an error of the body parser, answered without gallery's correlation id.
    pub fn body_parser(mut self) -> Self {
        self.body_parser = true;
        self
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, message)
    }

    /// what gallery answers for shared spaces is not implemented, so those requests fail instead of
    /// answering differently.
    pub fn unsupported(what: &str) -> Self {
        Self::internal(format_args!("{what} is not implemented"))
    }

    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "Not Found")
    }

    pub fn not_found_message(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }

    pub fn validation(issues: Vec<serde_json::Value>) -> Self {
        Self { errors: Some(issues.into()), ..Self::bad_request("Validation failed") }
    }

    /// an unexpected failure inside a route handler.
    pub fn internal(error: impl std::fmt::Display) -> Self {
        tracing::error!("{error}");
        Self { in_route: true, ..Self::new(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error") }
    }

    /// gallery's `sendFile`: an unexpected failure while serving a file answers 404, http errors stay.
    pub fn in_send_file(self) -> Self {
        if self.in_route { Self::not_found() } else { self }
    }

    /// an http error thrown with an object, like `new BadRequestException({ code, message })`.
    pub fn with_body(status: StatusCode, body: serde_json::Value) -> Self {
        let message = body["message"].as_str().unwrap_or_default().to_string();
        Self { body: Some(Box::new(body)), ..Self::new(status, message) }
    }

    /// an http error with status 500 and an explicit message.
    pub fn server_error(message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, message)
    }

    /// failures outside of route handlers, like authentication, keep the generic message.
    pub fn outside_route(mut self) -> Self {
        self.in_route = false;
        self
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = match (self.body, self.errors) {
            (Some(body), _) => *body,
            (None, Some(errors)) => json!({ "message": self.message, "errors": errors }),
            (None, None) => json!({ "message": self.message }),
        };

        let mut response = (self.status, Json(body)).into_response();
        if self.in_route {
            response.extensions_mut().insert(RouteError);
        }
        if self.body_parser {
            response.extensions_mut().insert(BodyParserError);
        }
        response
    }
}

impl From<crate::db::DbError> for ApiError {
    fn from(error: crate::db::DbError) -> Self {
        Self::internal(format_args!("database error: {error}"))
    }
}

impl From<tokio_postgres::Error> for ApiError {
    fn from(error: tokio_postgres::Error) -> Self {
        Self::from(crate::db::DbError::from(error))
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(error: serde_json::Error) -> Self {
        Self::internal(format_args!("json error: {error}"))
    }
}

/// shorthand for handlers returning json.
pub fn ok<T: Serialize>(value: T) -> ApiResult<Json<T>> {
    Ok(Json(value))
}
