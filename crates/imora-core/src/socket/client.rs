//! the socket.io client bundles socket.io serves next to its endpoint, and the `cors` middleware
//! (`cors: true`) that answers before it.

use std::{io::Write, sync::OnceLock};

use axum::{
    body::Body,
    http::{HeaderMap, HeaderValue, Method, Response, StatusCode, header},
};
use regex::Regex;

/// socket.io's version, which is also the bundles' etag.
const CLIENT_VERSION: &str = "4.8.3";

const FILES: [(&str, &[u8]); 8] = [
    ("/socket.io.js", include_bytes!("client-dist/socket.io.js")),
    ("/socket.io.js.map", include_bytes!("client-dist/socket.io.js.map")),
    ("/socket.io.min.js", include_bytes!("client-dist/socket.io.min.js")),
    ("/socket.io.min.js.map", include_bytes!("client-dist/socket.io.min.js.map")),
    ("/socket.io.esm.min.js", include_bytes!("client-dist/socket.io.esm.min.js")),
    ("/socket.io.esm.min.js.map", include_bytes!("client-dist/socket.io.esm.min.js.map")),
    ("/socket.io.msgpack.min.js", include_bytes!("client-dist/socket.io.msgpack.min.js")),
    ("/socket.io.msgpack.min.js.map", include_bytes!("client-dist/socket.io.msgpack.min.js.map")),
];

/// `clientPathRegex`, tested against the raw request url.
pub fn matches(url: &str) -> bool {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN
        .get_or_init(|| {
            Regex::new(r"^/api/socket\.io/socket\.io(\.msgpack|\.esm)?(\.min)?\.js(\.map)?(?:\?|$)").expect("pattern")
        })
        .is_match(url)
}

/// the preflight answer of `cors({ origin: '*' })`, request headers are reflected.
pub fn preflight(headers: &HeaderMap) -> Response<Body> {
    let mut response = Response::builder()
        .status(StatusCode::NO_CONTENT)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::ACCESS_CONTROL_ALLOW_METHODS, "GET,HEAD,PUT,PATCH,POST,DELETE")
        .header(header::VARY, "Access-Control-Request-Headers");
    if let Some(requested) = headers.get(header::ACCESS_CONTROL_REQUEST_HEADERS).filter(|v| !v.is_empty()) {
        response = response.header(header::ACCESS_CONTROL_ALLOW_HEADERS, requested.clone());
    }
    response.header(header::CONTENT_LENGTH, "0").body(Body::empty()).expect("preflight response")
}

/// `Server#serve`: 304 on a matching etag, the file otherwise, compressed as negotiated.
pub fn serve(method: &Method, url: &str, headers: &HeaderMap) -> Response<Body> {
    if method == Method::OPTIONS {
        return preflight(headers);
    }
    let expected = format!("\"{CLIENT_VERSION}\"");
    let weak = format!("W/{expected}");
    let etag = headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok());
    if etag.is_some_and(|etag| etag == expected || etag == weak) {
        return Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(Body::empty())
            .expect("not modified response");
    }

    let filename = url.replacen("/api/socket.io", "", 1);
    let filename = filename.split('?').next().unwrap_or_default();
    let is_map = filename.contains(".map");
    let Some(content) = FILES.iter().find(|(name, _)| *name == filename).map(|(_, bytes)| *bytes) else {
        // the failed file stream destroys the response, so the connection closes without an answer.
        let failed =
            futures_util::stream::once(async { Err::<axum::body::Bytes, _>(std::io::Error::other("no such bundle")) });
        return Response::builder().body(Body::from_stream(failed)).expect("aborted response");
    };
    let encoding = negotiate(headers.get(header::ACCEPT_ENCODING).and_then(|v| v.to_str().ok()));

    let mut response = Response::builder()
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::CACHE_CONTROL, "public, max-age=0")
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_static(if is_map {
                "application/json; charset=utf-8"
            } else {
                "application/javascript; charset=utf-8"
            }),
        )
        .header(header::ETAG, expected);
    if let Some(encoding) = encoding {
        response = response.header(header::CONTENT_ENCODING, encoding);
    }
    let body = match encoding {
        None => content.to_vec(),
        Some(encoding) => compressed(filename, content, encoding),
    };
    response.body(Body::from(body)).expect("client bundle response")
}

/// a bundle compressed like socket.io compresses it for every request, done once per bundle and
/// encoding here since the bundles never change.
fn compressed(filename: &str, content: &'static [u8], encoding: &'static str) -> Vec<u8> {
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };
    type Cache = Mutex<HashMap<(String, &'static str), Arc<Vec<u8>>>>;
    static CACHE: std::sync::LazyLock<Cache> = std::sync::LazyLock::new(Default::default);

    let key = (filename.to_owned(), encoding);
    if let Some(bytes) = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&key) {
        return bytes.to_vec();
    }
    let bytes = Arc::new(compress(content, encoding));
    CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key, bytes.clone());
    bytes.to_vec()
}

fn compress(bytes: &[u8], encoding: &str) -> Vec<u8> {
    use flate2::{
        Compression,
        write::{GzEncoder, ZlibEncoder},
    };
    match encoding {
        "br" => crate::http::compression::brotli(bytes, 11),
        "gzip" => {
            let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
            let _ = encoder.write_all(bytes);
            encoder.finish().unwrap_or_default()
        }
        _ => {
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
            let _ = encoder.write_all(bytes);
            encoder.finish().unwrap_or_default()
        }
    }
}

/// `accepts(req).encodings(["br", "gzip", "deflate"])` through `negotiator`: the best quality,
/// then the most specific match, then the header's order, then ours.
fn negotiate(header: Option<&str>) -> Option<&'static str> {
    const PROVIDED: [&str; 3] = ["br", "gzip", "deflate"];
    struct Spec {
        encoding: String,
        q: f64,
        index: usize,
    }
    let specs: Vec<Spec> = header
        .unwrap_or_default()
        .split(',')
        .enumerate()
        .filter_map(|(index, part)| {
            let mut params = part.trim().split(';');
            let encoding = params.next()?.trim().to_ascii_lowercase();
            if encoding.is_empty() {
                return None;
            }
            let mut q = 1.0;
            for param in params {
                if let Some(("q", value)) = param.trim().split_once('=').map(|(k, v)| (k.trim(), v.trim())) {
                    q = value.parse().unwrap_or(f64::NAN);
                }
            }
            Some(Spec { encoding, q, index })
        })
        .collect();

    let mut ranked: Vec<(f64, u8, usize, usize, &'static str)> = PROVIDED
        .iter()
        .enumerate()
        .filter_map(|(i, provided)| {
            specs
                .iter()
                .filter_map(|spec| {
                    let s = if spec.encoding == *provided {
                        1
                    } else if spec.encoding == "*" {
                        0
                    } else {
                        return None;
                    };
                    Some((spec.q, s, spec.index))
                })
                .max_by(|a, b| a.1.cmp(&b.1).then(a.0.total_cmp(&b.0)).then(a.2.cmp(&b.2)))
                .map(|(q, s, o)| (q, s, o, i, *provided))
        })
        .filter(|(q, ..)| *q > 0.0)
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)).then(a.3.cmp(&b.3)));
    ranked.first().map(|r| r.4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_bundle_paths() {
        assert!(matches("/api/socket.io/socket.io.js"));
        assert!(matches("/api/socket.io/socket.io.msgpack.min.js.map?x=1"));
        assert!(matches("/api/socket.io/socket.io.esm.js"));
        assert!(!matches("/api/socket.io/socket.io.jsx"));
        assert!(!matches("/api/socket.io/?EIO=4&transport=websocket"));
    }

    #[test]
    fn negotiates_like_negotiator() {
        assert_eq!(negotiate(None), None);
        assert_eq!(negotiate(Some("gzip, deflate, br, zstd")), Some("gzip"));
        assert_eq!(negotiate(Some("br;q=1, gzip;q=0.8")), Some("br"));
        assert_eq!(negotiate(Some("*")), Some("br"));
        assert_eq!(negotiate(Some("gzip;q=0, *;q=0.5")), Some("br"));
        assert_eq!(negotiate(Some("identity")), None);
        assert_eq!(negotiate(Some("deflate, *;q=0.1")), Some("deflate"));
    }
}
