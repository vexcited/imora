//! response conventions of gallery's express stack.

use axum::{
    body::{Body, to_bytes},
    extract::{MatchedPath, OriginalUri, Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rand::RngExt;
use serde_json::json;
use sha1::{Digest, Sha1};

use crate::{
    error::{BodyParserError, RouteError},
    state::AppState,
};

const CORRELATION_ID: &str = "x-correlation-id";
const MAX_JSON_BODY: usize = 64 * 1024 * 1024;

fn correlation_id(headers: &HeaderMap) -> HeaderValue {
    if let Some(id) = headers.get(CORRELATION_ID) {
        return id.clone();
    }

    const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut rng = rand::rng();
    let id: String = (0..8).map(|_| ALPHABET[rng.random_range(0..ALPHABET.len())] as char).collect();
    HeaderValue::from_str(&id).expect("ascii")
}

/// the strong etag express computes for `res.send` bodies.
pub(crate) fn etag(body: &[u8]) -> String {
    if body.is_empty() {
        return "\"0-2jmj7l5rSw0yVb/vlWAYkK/YBwk\"".into();
    }
    let hash = STANDARD.encode(Sha1::digest(body));
    format!("\"{:x}-{}\"", body.len(), &hash[..27])
}

pub(crate) fn is_fresh(request: &HeaderMap, etag: &str) -> bool {
    let no_cache = request
        .get(header::CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|d| d.trim() == "no-cache"));
    if no_cache {
        return false;
    }

    let Some(if_none_match) = request.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) else {
        return false;
    };

    if_none_match.trim() == "*"
        || if_none_match
            .split(',')
            .map(str::trim)
            .any(|tag| tag.trim_start_matches("W/") == etag.trim_start_matches("W/"))
}

fn is_json(response: &Response) -> bool {
    response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(';').next().is_some_and(|t| t.trim() == "application/json"))
}

/// adds the correlation id and helmet headers, and sends json the way express does.
pub async fn conventions(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let request_headers = request.headers().clone();
    let cid = correlation_id(&request_headers);
    // gallery's correlation id middleware only runs for its api routes.
    let path = request.uri().path();
    let api = path == "/api" || path.starts_with("/api/");

    let mut response = next.run(request).await;

    if is_json(&response) {
        let (mut parts, body) = response.into_parts();
        let bytes = to_bytes(body, MAX_JSON_BODY).await.unwrap_or_default();
        let tag = etag(&bytes);

        parts.headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
        parts.headers.insert(header::ETAG, HeaderValue::from_str(&tag).expect("ascii"));

        let cacheable = matches!(method, Method::GET | Method::HEAD)
            && (parts.status.is_success() || parts.status == StatusCode::NOT_MODIFIED);
        response = if cacheable && is_fresh(&request_headers, &tag) {
            parts.status = StatusCode::NOT_MODIFIED;
            parts.headers.remove(header::CONTENT_TYPE);
            parts.headers.remove(header::CONTENT_LENGTH);
            Response::from_parts(parts, Body::empty())
        } else {
            Response::from_parts(parts, Body::from(bytes))
        };
    }

    let headers = response.headers_mut();
    for (name, value) in state.helmet.iter() {
        if !headers.contains_key(name) {
            headers.insert(name.clone(), value.clone());
        }
    }
    if api {
        let cid = if response.extensions().get::<BodyParserError>().is_some() {
            HeaderValue::from_static("undefined")
        } else {
            cid
        };
        response.headers_mut().insert(CORRELATION_ID, cid);
    }

    response
}

/// turns unexpected handler errors into gallery's `Failed to <handler>` message.
pub async fn route_errors(matched: Option<MatchedPath>, request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let response = next.run(request).await;

    if response.extensions().get::<RouteError>().is_none() {
        return response;
    }

    let name = matched.and_then(|path| crate::routes::handler_name(&method, path.as_str()));
    let message = match name {
        Some(name) => failed_message(name),
        None => "Internal server error".into(),
    };

    (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(json!({ "message": message }))).into_response()
}

/// `routeToErrorMessage` of gallery: `finishOAuth` becomes `Failed to finish oauth`.
pub fn failed_message(handler: &str) -> String {
    let mut message = String::from("Failed to ");
    let mut in_upper_run = false;
    for c in handler.chars() {
        if c.is_ascii_uppercase() {
            if !in_upper_run {
                message.push(' ');
            }
            message.push(c.to_ascii_lowercase());
            in_upper_run = true;
        } else {
            message.push(c);
            in_upper_run = false;
        }
    }
    message
}

fn escape_html(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// the page express answers with when no route matches, including wrong methods.
pub async fn not_found(method: Method, OriginalUri(uri): OriginalUri) -> Response {
    let body = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Error</title>\n</head>\n<body>\n<pre>Cannot {method} {}</pre>\n</body>\n</html>\n",
        escape_html(uri.path())
    );

    let headers = [
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
    ];
    (StatusCode::NOT_FOUND, headers, body).into_response()
}

/// helmet with gallery's options: its defaults, with the content security policy
/// directives of a `helmet.json` file layered on top.
pub fn helmet_headers(config: Option<&serde_json::Value>) -> Vec<(HeaderName, HeaderValue)> {
    let Some(config) = config else {
        return Vec::new();
    };

    let mut directives: Vec<(String, Option<Vec<String>>)> = [
        ("default-src", "'self'"),
        ("base-uri", "'self'"),
        ("font-src", "'self' https: data:"),
        ("form-action", "'self'"),
        ("frame-ancestors", "'self'"),
        ("img-src", "'self' data:"),
        ("object-src", "'none'"),
        ("script-src", "'self'"),
        ("script-src-attr", "'none'"),
        ("style-src", "'self' https: 'unsafe-inline'"),
        ("upgrade-insecure-requests", ""),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_string(), Some(value.split_whitespace().map(String::from).collect())))
    .collect();

    let overrides = config.pointer("/contentSecurityPolicy/directives").and_then(|d| d.as_object());
    for (name, value) in overrides.into_iter().flatten() {
        let value = value.as_array().map(|v| v.iter().filter_map(|s| s.as_str().map(String::from)).collect());
        match directives.iter_mut().find(|(existing, _)| existing == name) {
            Some((_, existing)) => *existing = value,
            None => directives.push((name.clone(), value)),
        }
    }

    let policy = directives
        .into_iter()
        .filter_map(|(name, values)| {
            let values = values?;
            Some(if values.is_empty() { name } else { format!("{name} {}", values.join(" ")) })
        })
        .collect::<Vec<_>>()
        .join(";");

    [
        ("content-security-policy", policy.as_str()),
        ("cross-origin-opener-policy", "same-origin"),
        ("cross-origin-resource-policy", "same-origin"),
        ("origin-agent-cluster", "?1"),
        ("referrer-policy", "no-referrer"),
        ("strict-transport-security", "max-age=31536000; includeSubDomains"),
        ("x-content-type-options", "nosniff"),
        ("x-dns-prefetch-control", "off"),
        ("x-download-options", "noopen"),
        ("x-frame-options", "SAMEORIGIN"),
        ("x-permitted-cross-domain-policies", "none"),
        ("x-xss-protection", "0"),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((HeaderName::from_static(name), HeaderValue::from_str(value).ok()?)))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_express_etags() {
        assert_eq!(etag(br#"{"res":"pong"}"#), "\"e-X79OU2IZYkDmLU4ZK9k3d4mHVbI\"");
    }

    #[test]
    fn names_route_errors() {
        assert_eq!(failed_message("finishOAuth"), "Failed to finish oauth");
        assert_eq!(failed_message("linkOAuthAccount"), "Failed to link oauth account");
        assert_eq!(failed_message("getMyUser"), "Failed to get my user");
    }

    #[test]
    fn builds_gallery_content_security_policy() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../../../deploy/helmet.json")).unwrap();
        let headers = helmet_headers(Some(&config));
        assert_eq!(
            headers[0].1,
            "default-src 'self';base-uri 'self';font-src 'self' https: data:;form-action 'self';frame-ancestors 'self';img-src 'self' data: blob:;object-src 'none';script-src 'self' 'wasm-unsafe-eval' 'unsafe-inline' https://www.gstatic.com;script-src-attr 'none';style-src 'self' 'unsafe-inline';media-src 'self' data: blob:;connect-src 'self' blob: https://pay.futo.org https://static.immich.cloud https://tiles.openfreemap.org;worker-src 'self' blob:;frame-src 'none'"
        );
    }
}
