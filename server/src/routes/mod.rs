mod api_keys;
mod auth;
mod oauth;
mod server;
mod sessions;
mod users;

use axum::{Router, extract::OriginalUri, http::Method};

use crate::{error::ApiError, state::AppState};

pub fn api() -> Router<AppState> {
    Router::new()
        .nest("/auth", auth::router())
        .nest("/oauth", oauth::router())
        .nest("/server", server::router())
        .nest("/users", users::router())
        .nest("/sessions", sessions::router())
        .nest("/api-keys", api_keys::router())
        .fallback(not_found)
}

async fn not_found(method: Method, OriginalUri(uri): OriginalUri) -> ApiError {
    ApiError::not_found(format!("Cannot {method} {uri}"))
}
