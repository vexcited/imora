mod api_keys;
mod assets;
mod auth;
mod oauth;
mod server;
mod sessions;
mod timeline;
mod users;

use axum::{Router, http::Method, middleware::from_fn};

pub use oauth::encode_url;

use crate::{http::middleware, state::AppState};

pub fn api() -> Router<AppState> {
    Router::new()
        .nest("/auth", auth::router())
        .nest("/oauth", oauth::router())
        .nest("/server", server::router())
        .nest("/users", users::router())
        .nest("/sessions", sessions::router())
        .nest("/api-keys", api_keys::router())
        .nest("/timeline", timeline::router())
        .nest("/assets", assets::router())
        .route_layer(from_fn(middleware::route_errors))
        .method_not_allowed_fallback(middleware::not_found)
        .fallback(middleware::not_found)
}

/// the gallery controller method behind each route, which names unexpected errors.
pub fn handler_name(method: &Method, path: &str) -> Option<&'static str> {
    let path = path.strip_prefix("/api").unwrap_or(path).trim_end_matches('/');
    let name = match (method.as_str(), path) {
        ("POST", "/auth/login") => "login",
        ("POST", "/auth/admin-sign-up") => "signUpAdmin",
        ("POST", "/auth/validateToken") => "validateAccessToken",
        ("POST", "/auth/change-password") => "changePassword",
        ("POST", "/auth/logout") => "logout",
        ("GET", "/auth/status") => "getAuthStatus",
        ("POST", "/auth/pin-code") => "setupPinCode",
        ("PUT", "/auth/pin-code") => "changePinCode",
        ("DELETE", "/auth/pin-code") => "resetPinCode",
        ("POST", "/auth/session/unlock") => "unlockAuthSession",
        ("POST", "/auth/session/lock") => "lockAuthSession",
        ("GET", "/oauth/mobile-redirect") => "redirectOAuthToMobile",
        ("POST", "/oauth/authorize") => "startOAuth",
        ("POST", "/oauth/callback") => "finishOAuth",
        ("POST", "/oauth/link") => "linkOAuthAccount",
        ("POST", "/oauth/unlink") => "unlinkOAuthAccount",
        ("POST", "/oauth/backchannel-logout") => "logoutOAuth",
        ("GET", "/server/about") => "getAboutInfo",
        ("GET", "/server/ping") => "pingServer",
        ("GET", "/server/version") => "getServerVersion",
        ("GET", "/server/features") => "getServerFeatures",
        ("GET", "/server/config") => "getServerConfig",
        ("GET", "/users/me") => "getMyUser",
        ("GET", "/users/{id}/profile-image") => "getProfileImage",
        ("POST", "/sessions") => "createSession",
        ("GET", "/sessions") => "getSessions",
        ("DELETE", "/sessions") => "deleteAllSessions",
        ("PUT", "/sessions/{id}") => "updateSession",
        ("PATCH", "/sessions/{id}") => "updateSessionV3",
        ("DELETE", "/sessions/{id}") => "deleteSession",
        ("POST", "/sessions/{id}/lock") => "lockSession",
        ("POST", "/api-keys") => "createApiKey",
        ("GET", "/api-keys") => "getApiKeys",
        ("GET", "/api-keys/me") => "getMyApiKey",
        ("GET", "/api-keys/{id}") => "getApiKey",
        ("PUT", "/api-keys/{id}") => "updateApiKey",
        ("PATCH", "/api-keys/{id}") => "updateApiKeyV3",
        ("POST", "/api-keys/{id}/rotate") => "rotateApiKey",
        ("DELETE", "/api-keys/{id}") => "deleteApiKey",
        ("GET", "/timeline/buckets") => "getTimeBuckets",
        ("GET", "/timeline/bucket") => "getTimeBucket",
        ("GET", "/timeline/bucket-covers") => "getTimeBucketCovers",
        ("GET", "/assets/{id}/thumbnail") => "viewAsset",
        _ => return None,
    };
    Some(name)
}
