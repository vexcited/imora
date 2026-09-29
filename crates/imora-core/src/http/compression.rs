//! the `compression` 1.8.1 middleware gallery mounts on its api: `Vary: Accept-Encoding` on every
//! compressible response, and br, gzip or deflate for those of at least 1kb.

use std::{collections::HashMap, io::Write, sync::LazyLock};

use axum::{
    body::{Body, to_bytes},
    extract::Request,
    http::{HeaderValue, Method, header},
    middleware::Next,
    response::Response,
};
use futures_util::stream;
use imora_js as js;

const THRESHOLD: u64 = 1024;
const SUPPORTED: [&str; 4] = ["br", "gzip", "deflate", "identity"];
const PREFERRED: [&str; 2] = ["br", "gzip"];

/// the `compressible` flags of mime-db 1.54.0, as `compressible` 2.0.18 reads them.
static DB: LazyLock<HashMap<&'static str, bool>> = LazyLock::new(|| {
    include_str!("compressible.tsv")
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(mime, flag)| (mime, flag == "1"))
        .collect()
});

/// requests gallery hands to nest, past its web app: the api and the two root controllers.
fn behind_compression(path: &str) -> bool {
    path == "/api" || path.starts_with("/api/") || path == "/.well-known/immich" || path == "/custom.css"
}

pub async fn compress(request: Request, next: Next) -> Response {
    if !behind_compression(request.uri().path()) {
        return next.run(request).await;
    }

    let head = request.method() == Method::HEAD;
    // node joins repeated accept-encoding headers with a comma.
    let accept = request
        .headers()
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
        .collect::<Vec<_>>()
        .join(", ");

    let mut response = next.run(request).await;
    // express' body parser answers before `compression` is reached.
    if response.extensions().get::<crate::error::BodyParserError>().is_some() {
        return response;
    }
    let headers = response.headers();

    let type_ok =
        headers.get(header::CONTENT_TYPE).is_some_and(|value| compressible(&String::from_utf8_lossy(value.as_bytes())));
    let no_transform = headers
        .get(header::CACHE_CONTROL)
        .is_some_and(|value| no_transform(&String::from_utf8_lossy(value.as_bytes())));
    if !type_ok || no_transform {
        return response;
    }
    add_vary(&mut response);

    let length = response
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok()?.trim().parse::<u64>().ok())
        .or_else(|| axum::body::HttpBody::size_hint(response.body()).exact());
    if length.is_some_and(|length| length < THRESHOLD) {
        return response;
    }
    let encoded = response.headers().get(header::CONTENT_ENCODING).is_some_and(|value| value != "identity");
    if encoded || head || accept.is_empty() {
        return response;
    }
    let Some(method) = negotiate(&accept) else {
        return response;
    };

    let (mut parts, body) = response.into_parts();
    parts.headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static(method));
    parts.headers.remove(header::CONTENT_LENGTH);
    if length.is_none() {
        // a streamed body, like gallery's writes: the headers go out at once and compressed bytes
        // follow whenever the encoder has some, the rest when the body ends.
        return Response::from_parts(parts, Body::from_stream(compress_stream(method, body)));
    }
    let Ok(bytes) = to_bytes(body, usize::MAX).await else {
        return Response::from_parts(parts, Body::empty());
    };
    let compressed = encode(method, &bytes);
    // a stream keeps the length unknown, so the body goes out chunked like node's.
    let body = Body::from_stream(stream::once(async move { Ok::<_, std::io::Error>(compressed) }));
    Response::from_parts(parts, body)
}

/// google's brotli at `quality` with a 4 MiB window, the library and settings node's zlib uses.
pub fn brotli_writer<W: Write>(inner: W, quality: u8) -> brotlic::CompressorWriter<W> {
    let encoder = brotlic::BrotliEncoderOptions::new()
        .quality(brotlic::Quality::new(quality).expect("a quality between 0 and 11"))
        .window_size(brotlic::WindowSize::new(22).expect("a window between 10 and 24"))
        .build()
        .expect("valid brotli options");
    brotlic::CompressorWriter::with_encoder(encoder, inner)
}

/// `bytes` compressed as one brotli stream.
pub fn brotli(bytes: &[u8], quality: u8) -> Vec<u8> {
    let mut writer = brotli_writer(Vec::with_capacity(bytes.len() / 3), quality);
    writer.write_all(bytes).expect("in memory");
    writer.into_inner().expect("in memory")
}

enum Encoder {
    Brotli(Box<brotlic::CompressorWriter<Vec<u8>>>),
    Gzip(flate2::write::GzEncoder<Vec<u8>>),
    Zlib(flate2::write::ZlibEncoder<Vec<u8>>),
}

impl Encoder {
    fn new(method: &str) -> Self {
        match method {
            "br" => Self::Brotli(Box::new(brotli_writer(Vec::new(), 4))),
            "gzip" => Self::Gzip(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6))),
            _ => Self::Zlib(flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6))),
        }
    }

    /// feeds `chunk` and takes whatever compressed output is ready.
    fn write(&mut self, chunk: &[u8]) -> Vec<u8> {
        match self {
            Self::Brotli(writer) => {
                writer.write_all(chunk).expect("in memory");
                std::mem::take(writer.get_mut())
            }
            Self::Gzip(encoder) => {
                encoder.write_all(chunk).expect("in memory");
                std::mem::take(encoder.get_mut())
            }
            Self::Zlib(encoder) => {
                encoder.write_all(chunk).expect("in memory");
                std::mem::take(encoder.get_mut())
            }
        }
    }

    fn finish(self) -> Vec<u8> {
        match self {
            Self::Brotli(writer) => writer.into_inner().expect("in memory"),
            Self::Gzip(encoder) => encoder.finish().expect("in memory"),
            Self::Zlib(encoder) => encoder.finish().expect("in memory"),
        }
    }
}

fn compress_stream(
    method: &'static str,
    body: Body,
) -> impl futures_util::Stream<Item = Result<axum::body::Bytes, axum::Error>> + Send {
    use futures_util::StreamExt;

    let state = (body.into_data_stream(), Some(Encoder::new(method)));
    stream::unfold(state, |(mut data, mut encoder)| async move {
        loop {
            let current = encoder.as_mut()?;
            match data.next().await {
                Some(Ok(chunk)) => {
                    let out = current.write(&chunk);
                    if !out.is_empty() {
                        return Some((Ok(out.into()), (data, encoder)));
                    }
                }
                Some(Err(error)) => return Some((Err(error), (data, None))),
                None => {
                    let out = encoder.take()?.finish();
                    return Some((Ok(out.into()), (data, None)));
                }
            }
        }
    })
}

fn encode(method: &str, bytes: &[u8]) -> Vec<u8> {
    match method {
        "br" => brotli(bytes, 4),
        "gzip" => {
            let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
            encoder.write_all(bytes).expect("in memory");
            encoder.finish().expect("in memory")
        }
        _ => {
            let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
            encoder.write_all(bytes).expect("in memory");
            encoder.finish().expect("in memory")
        }
    }
}

/// `compressible(type)`: mime-db's flag first, then text, json, xml and text suffixes.
fn compressible(content_type: &str) -> bool {
    let trimmed = content_type.trim_start_matches(|c: char| c.is_whitespace());
    let end = trimmed.find(|c: char| c == ';' || c.is_whitespace()).unwrap_or(trimmed.len());
    let mime = trimmed[..end].to_lowercase();
    if let Some(&flag) = DB.get(mime.as_str()) {
        return flag;
    }
    mime.starts_with("text/") || mime.ends_with("+json") || mime.ends_with("+text") || mime.ends_with("+xml")
}

/// `/(?:^|,)\s*?no-transform\s*?(?:,|$)/`.
fn no_transform(cache_control: &str) -> bool {
    cache_control.split(',').any(|directive| directive.trim() == "no-transform")
}

/// the `vary` package: appends the field unless it, or `*`, is already there.
fn add_vary(response: &mut Response) {
    let headers = response.headers_mut();
    let current = headers.get(header::VARY).map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned());
    let value = match current {
        None => "Accept-Encoding".to_owned(),
        Some(current) => {
            let fields: Vec<&str> = current.split(',').map(str::trim).collect();
            if fields.iter().any(|field| *field == "*" || field.eq_ignore_ascii_case("accept-encoding")) {
                return;
            }
            if current.trim().is_empty() { "Accept-Encoding".to_owned() } else { format!("{current}, Accept-Encoding") }
        }
    };
    headers.insert(header::VARY, HeaderValue::from_str(&value).expect("ascii"));
}

struct Accepted {
    encoding: String,
    q: f64,
    i: usize,
}

struct Priority {
    index: usize,
    o: isize,
    q: f64,
    s: u8,
}

/// `new Negotiator(req).encoding(SUPPORTED_ENCODING, PREFERRED_ENCODING)` of negotiator 0.6.4,
/// with `identity` meaning no compression.
fn negotiate(accept: &str) -> Option<&'static str> {
    let accepts = parse_accept(accept);
    let mut priorities: Vec<Priority> =
        SUPPORTED.iter().enumerate().map(|(index, encoding)| priority(encoding, &accepts, index)).collect();
    // nan qualities fail `q > 0` too.
    priorities.retain(|priority| priority.q > 0.0);
    // js sorts stably, and so does `sort_by`.
    priorities.sort_by(|a, b| compare(a, b).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal));
    let chosen = SUPPORTED[priorities.first()?.index];
    (chosen != "identity").then_some(chosen)
}

fn compare(a: &Priority, b: &Priority) -> f64 {
    if a.q != b.q {
        return b.q - a.q;
    }
    let position = |priority: &Priority| PREFERRED.iter().position(|encoding| *encoding == SUPPORTED[priority.index]);
    match (position(a), position(b)) {
        (None, None) => {
            let by = (b.s as f64 - a.s as f64, a.o as f64 - b.o as f64, a.index as f64 - b.index as f64);
            if by.0 != 0.0 {
                by.0
            } else if by.1 != 0.0 {
                by.1
            } else {
                by.2
            }
        }
        (Some(a), Some(b)) => a as f64 - b as f64,
        (None, Some(_)) => 1.0,
        (Some(_), None) => -1.0,
    }
}

fn parse_accept(accept: &str) -> Vec<Accepted> {
    let parts: Vec<&str> = accept.split(',').collect();
    let mut accepts = Vec::new();
    let mut has_identity = false;
    let mut min_quality: f64 = 1.0;
    for (i, part) in parts.iter().enumerate() {
        let Some(encoding) = parse_encoding(js::trim(part), i) else {
            continue;
        };
        has_identity = has_identity || specify("identity", &encoding, 0).is_some();
        // `encoding.q || 1`: zero and nan count as one here.
        let q = if encoding.q == 0.0 || encoding.q.is_nan() { 1.0 } else { encoding.q };
        min_quality = js_min(min_quality, q);
        accepts.push(encoding);
    }
    if !has_identity {
        accepts.push(Accepted { encoding: "identity".into(), q: min_quality, i: parts.len() });
    }
    accepts
}

/// `/^\s*([^\s;]+)\s*(?:;(.*))?$/` on an already trimmed entry.
fn parse_encoding(entry: &str, i: usize) -> Option<Accepted> {
    let end = entry.find(|c: char| js::is_space(c) || c == ';').unwrap_or(entry.len());
    if end == 0 {
        return None;
    }
    let encoding = &entry[..end];
    let rest = js::trim_start(&entry[end..]);
    let params = if rest.is_empty() {
        None
    } else {
        let params = rest.strip_prefix(';')?;
        // `(.*)` stops at a line terminator, which would fail the whole match.
        if params.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
            return None;
        }
        Some(params)
    };

    let mut q = 1.0;
    if let Some(params) = params.filter(|params| !params.is_empty()) {
        for param in params.split(';') {
            let mut pieces = js::trim(param).split('=');
            if pieces.next() == Some("q") {
                q = parse_float(pieces.next().unwrap_or(""));
                break;
            }
        }
    }
    Some(Accepted { encoding: encoding.to_owned(), q, i })
}

fn specify(encoding: &str, spec: &Accepted, index: usize) -> Option<Priority> {
    let s = if spec.encoding.to_lowercase() == encoding.to_lowercase() {
        1
    } else if spec.encoding != "*" {
        return None;
    } else {
        0
    };
    Some(Priority { index, o: spec.i as isize, q: spec.q, s })
}

fn priority(encoding: &str, accepts: &[Accepted], index: usize) -> Priority {
    let mut best = Priority { index, o: -1, q: 0.0, s: 0 };
    for accepted in accepts {
        let Some(spec) = specify(encoding, accepted, index) else {
            continue;
        };
        // `(s || q || o) < 0`, where a nan difference is falsy and moves on.
        let differences = [best.s as f64 - spec.s as f64, best.q - spec.q, best.o as f64 - spec.o as f64];
        let first = differences.into_iter().find(|difference| *difference != 0.0 && !difference.is_nan());
        if first.is_some_and(|difference| difference < 0.0) {
            best = spec;
        }
    }
    best
}

/// `parseFloat`: the longest leading decimal literal, or nan.
fn parse_float(text: &str) -> f64 {
    let text = js::trim_start(text);
    let bytes = text.as_bytes();
    let mut end = 0;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        end = 1;
    }
    if text[end..].starts_with("Infinity") {
        return if bytes[0] == b'-' { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    let digits_start = end;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    let mut digits = end - digits_start;
    if end < bytes.len() && bytes[end] == b'.' {
        let fraction_start = end + 1;
        let mut fraction_end = fraction_start;
        while fraction_end < bytes.len() && bytes[fraction_end].is_ascii_digit() {
            fraction_end += 1;
        }
        digits += fraction_end - fraction_start;
        if digits > 0 {
            end = fraction_end;
        }
    }
    if digits == 0 {
        return f64::NAN;
    }
    if end < bytes.len() && matches!(bytes[end], b'e' | b'E') {
        let mut exponent_end = end + 1;
        if exponent_end < bytes.len() && matches!(bytes[exponent_end], b'+' | b'-') {
            exponent_end += 1;
        }
        let exponent_digits = exponent_end;
        while exponent_end < bytes.len() && bytes[exponent_end].is_ascii_digit() {
            exponent_end += 1;
        }
        if exponent_end > exponent_digits {
            end = exponent_end;
        }
    }
    text[..end].parse().unwrap_or(f64::NAN)
}

fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.min(b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiates_like_negotiator() {
        assert_eq!(negotiate("gzip, deflate, br"), Some("br"));
        assert_eq!(negotiate("gzip, deflate"), Some("gzip"));
        assert_eq!(negotiate("deflate"), Some("deflate"));
        assert_eq!(negotiate("deflate, gzip;q=0.5"), Some("deflate"));
        assert_eq!(negotiate("gzip;q=0.5, deflate;q=0.5"), Some("gzip"));
        assert_eq!(negotiate("identity"), None);
        assert_eq!(negotiate("*"), Some("br"));
        assert_eq!(negotiate("*, br;q=0"), Some("gzip"));
        assert_eq!(negotiate("compress"), None);
        assert_eq!(negotiate("gzip;q=0"), None);
        assert_eq!(negotiate("GZIP"), Some("gzip"));
        assert_eq!(negotiate("gzip;q=abc"), None);
    }

    #[test]
    fn knows_compressible_types() {
        assert!(compressible("application/json; charset=utf-8"));
        assert!(compressible("text/html; charset=utf-8"));
        assert!(compressible("text/css"));
        assert!(compressible("image/svg+xml"));
        assert!(!compressible("image/jpeg"));
        assert!(!compressible("application/zip"));
        // mime-db 1.54 flags it compressible, so gallery compresses unknown file types too.
        assert!(compressible("application/octet-stream"));
        assert!(compressible("application/vnd.custom+json"));
        assert!(!compressible(""));
    }

    #[test]
    fn appends_vary() {
        let mut response = Response::new(Body::empty());
        add_vary(&mut response);
        assert_eq!(response.headers()[header::VARY], "Accept-Encoding");
        response.headers_mut().insert(header::VARY, HeaderValue::from_static("Origin"));
        add_vary(&mut response);
        assert_eq!(response.headers()[header::VARY], "Origin, Accept-Encoding");
        add_vary(&mut response);
        assert_eq!(response.headers()[header::VARY], "Origin, Accept-Encoding");
    }

    #[test]
    fn parses_floats_like_javascript() {
        assert_eq!(parse_float("0.5"), 0.5);
        assert_eq!(parse_float(".5x"), 0.5);
        assert_eq!(parse_float("1e1"), 10.0);
        assert!(parse_float("").is_nan());
        assert!(parse_float("x").is_nan());
    }
}
