//! express' `res.sendFile`, which gallery answers every stored file with.

use std::{path::Path, time::UNIX_EPOCH};

use axum::{
    extract::Request,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use tower::ServiceExt;
use tower_http::services::ServeFile;

use crate::error::{ApiError, ApiResult};

/// `cacheControlHeaders[CacheControl.PrivateWithoutCache]`.
pub const PRIVATE_WITHOUT_CACHE: &str = "private, no-cache, no-transform";
/// `cacheControlHeaders[CacheControl.PrivateWithCache]`.
pub const PRIVATE_WITH_CACHE: &str =
    "private, max-age=86400, no-transform, stale-while-revalidate=2592000, stale-if-error=2592000";

/// how [`send_file`] answers.
pub struct SendFile<'a> {
    pub content_type: Option<&'a str>,
    pub cache_control: &'a str,
    pub file_name: Option<&'a str>,
    /// `inline` or `attachment`, only written with a file name.
    pub disposition: &'a str,
}

/// `res.sendFile` from express: weak etag of size and mtime, conditional and range requests.
pub async fn send_file(path: &Path, request: Request, options: SendFile<'_>) -> ApiResult<Response> {
    let Ok(metadata) = tokio::fs::metadata(path).await else {
        tracing::warn!("unable to send {}: missing on disk", path.display());
        return Err(ApiError::not_found());
    };

    let modified = metadata.modified().ok().and_then(|m| m.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();
    // node rounds the modification time to the nearest millisecond.
    let etag = format!("W/\"{:x}-{:x}\"", metadata.len(), (modified.as_nanos() + 500_000) / 1_000_000);

    let if_none_match = request.headers().get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok());
    let fresh = if_none_match.is_some_and(|tags| {
        tags.split(',')
            .any(|tag| tag.trim() == "*" || tag.trim().trim_start_matches("W/") == etag.trim_start_matches("W/"))
    });

    let mut response = if fresh {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        ServeFile::new(path).oneshot(request).await.map_err(ApiError::internal)?.map(axum::body::Body::new)
    };

    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_str(options.cache_control).map_err(ApiError::internal)?);
    if let Some(content_type) = options.content_type.filter(|_| !fresh) {
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_str(content_type).map_err(ApiError::internal)?);
    }
    if let Some(file_name) = options.file_name {
        let disposition =
            format!("{}; filename*=UTF-8''{}", options.disposition, imora_js::encode_uri_component(file_name));
        headers.insert(header::CONTENT_DISPOSITION, HeaderValue::from_str(&disposition).map_err(ApiError::internal)?);
    }
    headers.insert(header::ETAG, HeaderValue::from_str(&etag).map_err(ApiError::internal)?);
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    Ok(response)
}
