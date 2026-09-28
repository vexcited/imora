//! serving files from disk like express `res.sendFile`, and gallery's mime table.

use std::{path::Path, time::UNIX_EPOCH};

use axum::{
    extract::Request,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use tower::ServiceExt;
use tower_http::services::ServeFile;

use crate::error::{ApiError, ApiResult};

pub mod exiftool;
pub mod ffmpeg;
pub mod probe;
pub mod sharp;
pub mod thumbhash;
pub mod vips;

/// `cacheControlHeaders[CacheControl.PrivateWithCache]`.
pub const PRIVATE_WITHOUT_CACHE: &str = "private, no-cache, no-transform";
pub const PRIVATE_WITH_CACHE: &str =
    "private, max-age=86400, no-transform, stale-while-revalidate=2592000, stale-if-error=2592000";

const TYPES: &[(&str, &str)] = &[
    (".3fr", "image/3fr"),
    (".ari", "image/ari"),
    (".arw", "image/arw"),
    (".cap", "image/cap"),
    (".cin", "image/cin"),
    (".cr2", "image/cr2"),
    (".cr3", "image/cr3"),
    (".crw", "image/crw"),
    (".dcr", "image/dcr"),
    (".dng", "image/dng"),
    (".erf", "image/erf"),
    (".fff", "image/fff"),
    (".iiq", "image/iiq"),
    (".k25", "image/k25"),
    (".kdc", "image/kdc"),
    (".mrw", "image/mrw"),
    (".nef", "image/nef"),
    (".nrw", "image/nrw"),
    (".orf", "image/orf"),
    (".ori", "image/ori"),
    (".pef", "image/pef"),
    (".psd", "image/psd"),
    (".raf", "image/raf"),
    (".raw", "image/raw"),
    (".rw2", "image/rw2"),
    (".rwl", "image/rwl"),
    (".sr2", "image/sr2"),
    (".srf", "image/srf"),
    (".srw", "image/srw"),
    (".x3f", "image/x3f"),
    (".avif", "image/avif"),
    (".bmp", "image/bmp"),
    (".gif", "image/gif"),
    (".jpeg", "image/jpeg"),
    (".jpg", "image/jpeg"),
    (".png", "image/png"),
    (".webp", "image/webp"),
    (".heic", "image/heic"),
    (".heif", "image/heif"),
    (".hif", "image/hif"),
    (".insp", "image/jpeg"),
    (".jp2", "image/jp2"),
    (".jpe", "image/jpeg"),
    (".jxl", "image/jxl"),
    (".mpo", "image/jpeg"),
    (".svg", "image/svg"),
    (".tif", "image/tiff"),
    (".tiff", "image/tiff"),
    (".3gp", "video/3gpp"),
    (".3gpp", "video/3gpp"),
    (".avi", "video/avi"),
    (".flv", "video/x-flv"),
    (".insv", "video/mp4"),
    (".m2t", "video/mp2t"),
    (".m2ts", "video/mp2t"),
    (".m4v", "video/x-m4v"),
    (".mkv", "video/x-matroska"),
    (".mov", "video/quicktime"),
    (".mp4", "video/mp4"),
    (".mpe", "video/mpeg"),
    (".mpeg", "video/mpeg"),
    (".mpg", "video/mpeg"),
    (".mts", "video/mp2t"),
    (".mxf", "application/mxf"),
    (".ts", "video/mp2t"),
    (".vob", "video/mpeg"),
    (".webm", "video/webm"),
    (".wmv", "video/x-ms-wmv"),
    (".xmp", "application/xml"),
];

/// `getSupportedFileExtensions`: every image and video extension, sidecars left out.
pub fn supported_extensions() -> impl Iterator<Item = &'static str> {
    TYPES.iter().map(|(extension, _)| *extension).filter(|extension| *extension != ".xmp")
}

const WEB_SUPPORTED_IMAGES: &[&str] = &[".avif", ".bmp", ".gif", ".jpeg", ".jpg", ".png", ".webp"];

/// node `path.extname`, with gallery's special case for dotfiles.
pub fn extension(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(0) | None => {
            if path.starts_with('.') && !path[1..].contains('.') {
                path
            } else {
                ""
            }
        }
        Some(index) if index == name.len() - 1 && name[..index].chars().all(|c| c == '.') => "",
        Some(index) => &name[index..],
    }
}

/// node `path.basename(path, extension(path))`.
pub fn file_stem(path: &str) -> &str {
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or(path);
    let ext = extension(name);
    if !ext.is_empty() && name.len() > ext.len() { &name[..name.len() - ext.len()] } else { name }
}

/// `mimeTypes.lookup`.
pub fn lookup(path: &str) -> &'static str {
    let ext = extension(path).to_lowercase();
    TYPES.iter().find(|(e, _)| *e == ext).map_or("application/octet-stream", |(_, t)| t)
}

const VIDEOS: &[&str] = &[
    ".3gp", ".3gpp", ".avi", ".flv", ".insv", ".m2t", ".m2ts", ".m4v", ".mkv", ".mov", ".mp4", ".mpe", ".mpeg", ".mpg",
    ".mts", ".mxf", ".ts", ".vob", ".webm", ".wmv",
];
const POSSIBLY_ANIMATED_IMAGES: &[&str] = &[".avif", ".gif", ".heic", ".heif", ".jxl", ".png", ".webp"];
const HEIF_IMAGES: &[&str] = &[".avif", ".heic", ".heif", ".hif"];

fn has_extension(path: &str, list: &[&str]) -> bool {
    list.contains(&extension(path).to_lowercase().as_str())
}

/// `Object.keys(mimeTypes.image)`, in gallery's order.
pub const IMAGE_EXTENSIONS: &[&str] = &[
    ".avif", ".bmp", ".gif", ".jpeg", ".jpg", ".png", ".webp", ".3fr", ".ari", ".arw", ".cap", ".cin", ".cr2", ".cr3",
    ".crw", ".dcr", ".dng", ".erf", ".fff", ".iiq", ".k25", ".kdc", ".mrw", ".nef", ".nrw", ".orf", ".ori", ".pef",
    ".psd", ".raf", ".raw", ".rw2", ".rwl", ".sr2", ".srf", ".srw", ".x3f", ".heic", ".heif", ".hif", ".insp", ".jp2",
    ".jpe", ".jxl", ".mpo", ".svg", ".tif", ".tiff",
];
/// `Object.keys(mimeTypes.video)`.
pub const VIDEO_EXTENSIONS: &[&str] = &[
    ".3gp", ".3gpp", ".avi", ".flv", ".insv", ".m2t", ".m2ts", ".m4v", ".mkv", ".mov", ".mp4", ".mpe", ".mpeg", ".mpg",
    ".mts", ".mxf", ".ts", ".vob", ".webm", ".wmv",
];
pub const SIDECAR_EXTENSIONS: &[&str] = &[".xmp"];
const PROFILE_EXTENSIONS: &[&str] = &[".avif", ".jpeg", ".jpg", ".png", ".webp", ".dng", ".heic", ".heif", ".svg"];

/// `mimeTypes.isAsset`.
pub fn is_asset(path: &str) -> bool {
    has_extension(path, IMAGE_EXTENSIONS) || has_extension(path, VIDEO_EXTENSIONS)
}

/// `mimeTypes.isSidecar`.
pub fn is_sidecar(path: &str) -> bool {
    has_extension(path, SIDECAR_EXTENSIONS)
}

/// `mimeTypes.isProfile`.
pub fn is_profile(path: &str) -> bool {
    has_extension(path, PROFILE_EXTENSIONS)
}

/// `mimeTypes.assetType`.
pub fn asset_type(path: &str) -> &'static str {
    let mime = lookup(path);
    if mime.starts_with("image/") {
        "IMAGE"
    } else if mime == "application/mxf" || mime.starts_with("video/") {
        "VIDEO"
    } else {
        "OTHER"
    }
}

/// `mimeTypes.isVideo`.
pub fn is_video(path: &str) -> bool {
    has_extension(path, VIDEOS)
}

/// `mimeTypes.isPossiblyAnimatedImage`.
pub fn is_possibly_animated_image(path: &str) -> bool {
    has_extension(path, POSSIBLY_ANIMATED_IMAGES)
}

/// `mimeTypes.isHeifImage`.
pub fn is_heif_image(path: &str) -> bool {
    has_extension(path, HEIF_IMAGES)
}

pub fn is_web_supported_image(path: &str) -> bool {
    WEB_SUPPORTED_IMAGES.contains(&extension(path).to_lowercase().as_str())
}

/// javascript `encodeURIComponent`.
pub fn encode_uri_component(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            output.push(byte as char);
        } else {
            output.push_str(&format!("%{byte:02X}"));
        }
    }
    output
}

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
        let disposition = format!("{}; filename*=UTF-8''{}", options.disposition, encode_uri_component(file_name));
        headers.insert(header::CONTENT_DISPOSITION, HeaderValue::from_str(&disposition).map_err(ApiError::internal)?);
    }
    headers.insert(header::ETAG, HeaderValue::from_str(&etag).map_err(ApiError::internal)?);
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_files_like_node() {
        assert_eq!(extension("/a/b/IMG_1.HEIC"), ".HEIC");
        assert_eq!(extension("/a/.hidden"), "");
        assert_eq!(file_stem("IMG_1.HEIC"), "IMG_1");
        assert_eq!(file_stem("archive.tar.gz"), "archive.tar");
        assert_eq!(lookup("/x/thumb.webp"), "image/webp");
        assert_eq!(lookup("/x/file.unknown"), "application/octet-stream");
        assert_eq!(encode_uri_component("my photo (1).jpg"), "my%20photo%20(1).jpg");
    }
}
