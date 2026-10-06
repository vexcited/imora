//! response conventions of gallery's express stack.

use axum::{
    body::{Body, to_bytes},
    extract::{OriginalUri, Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rand::RngExt;
use sha1::{Digest, Sha1};

use crate::{error::BodyParserError, state::AppState};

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
pub fn etag(body: &[u8]) -> String {
    if body.is_empty() {
        return "\"0-2jmj7l5rSw0yVb/vlWAYkK/YBwk\"".into();
    }
    let hash = STANDARD.encode(Sha1::digest(body));
    format!("\"{:x}-{}\"", body.len(), &hash[..27])
}

pub fn is_fresh(request: &HeaderMap, etag: &str) -> bool {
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

    // the web app's files get the map's origins, its worker fetches the tiles under its own policy.
    if !api && !response.headers().contains_key(header::CONTENT_SECURITY_POLICY) {
        let config = crate::system_config::load_value_cached(&mut state.db()).await.ok();
        let policy = content_security_policy(&config.map(|c| map_origins(&c)).unwrap_or_default());
        if let Ok(value) = HeaderValue::from_str(&policy) {
            response.headers_mut().insert(header::CONTENT_SECURITY_POLICY, value);
        }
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

/// helmet's headers, with the content security policy of the api: the web app's without the map.
pub fn helmet_headers() -> Vec<(HeaderName, HeaderValue)> {
    let policy = content_security_policy(&[]);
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

/// the web app's content security policy. the email previews show the logo from imora.vexcited.com,
/// solid's `style` attributes and maplibre need inline styles, hls.js plays from blobs, and the map's
/// tiles come from `map_origins`. without `upgrade-insecure-requests`, imora is often reached over
/// plain http on a lan.
pub fn content_security_policy(map_origins: &[String]) -> String {
    let connect = std::iter::once("'self'").chain(map_origins.iter().map(String::as_str)).collect::<Vec<_>>().join(" ");
    [
        ("default-src", "'self'"),
        ("base-uri", "'self'"),
        ("connect-src", connect.as_str()),
        ("font-src", "'self'"),
        ("form-action", "'self'"),
        ("frame-ancestors", "'self'"),
        ("frame-src", "'self'"),
        ("img-src", "'self' data: https://imora.vexcited.com"),
        ("media-src", "'self' blob:"),
        ("object-src", "'none'"),
        ("script-src", "'self'"),
        ("script-src-attr", "'none'"),
        ("style-src", "'self' 'unsafe-inline'"),
        ("worker-src", "'self'"),
    ]
    .iter()
    .map(|(name, value)| format!("{name} {value}"))
    .collect::<Vec<_>>()
    .join(";")
}

/// the origins of the map styles when the map is on, where maplibre fetches them and their tiles.
fn map_origins(config: &serde_json::Value) -> Vec<String> {
    let map = &config["map"];
    if map["enabled"].as_bool() != Some(true) {
        return Vec::new();
    }
    let mut origins: Vec<String> = ["lightStyle", "darkStyle"]
        .iter()
        .filter_map(|key| url::Url::parse(map[key].as_str()?).ok())
        .map(|url| url.origin())
        .filter(url::Origin::is_tuple)
        .map(|origin| origin.ascii_serialization())
        .collect();
    origins.dedup();
    origins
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
    fn builds_the_content_security_policy() {
        let config = serde_json::json!({ "map": {
            "enabled": true,
            "lightStyle": "https://tiles.openfreemap.org/styles/positron",
            "darkStyle": "https://tiles.openfreemap.org/styles/dark",
        }});
        assert_eq!(
            content_security_policy(&map_origins(&config)),
            "default-src 'self';base-uri 'self';connect-src 'self' https://tiles.openfreemap.org;font-src 'self';form-action 'self';frame-ancestors 'self';frame-src 'self';img-src 'self' data: https://imora.vexcited.com;media-src 'self' blob:;object-src 'none';script-src 'self';script-src-attr 'none';style-src 'self' 'unsafe-inline';worker-src 'self'"
        );
        assert!(
            map_origins(&serde_json::json!({ "map": { "enabled": false, "lightStyle": "https://a.example" } }))
                .is_empty()
        );
    }
}
