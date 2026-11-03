//! gallery's media handling, ported so imora's files and metadata come out the same: its mime and
//! extension tables, the libvips binding and sharp's pipeline, ffmpeg commands and ffprobe parsing,
//! exiftool and exiftool-vendored's tag reading, and thumbhash.

pub mod adjust;
pub mod exif;
pub mod exiftool;
pub mod ffmpeg;
pub mod probe;
pub mod quality;
pub mod sharp;
pub mod thumbhash;
pub mod vips;

/// where a file is written before it replaces `path`, keeping the extension encoders pick the
/// format from. a killed encoder then never leaves an empty file at `path`.
pub fn partial(path: &std::path::Path) -> std::path::PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    match path.extension() {
        Some(extension) => path.with_file_name(format!("{stem}.partial.{}", extension.to_string_lossy())),
        None => path.with_file_name(format!("{stem}.partial")),
    }
}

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
    (".jfif", "image/jpeg"),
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

const WEB_SUPPORTED_IMAGES: &[&str] = &[".avif", ".bmp", ".gif", ".jfif", ".jpeg", ".jpg", ".png", ".webp"];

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
    ".avif", ".bmp", ".gif", ".jfif", ".jpeg", ".jpg", ".png", ".webp", ".3fr", ".ari", ".arw", ".cap", ".cin", ".cr2",
    ".cr3", ".crw", ".dcr", ".dng", ".erf", ".fff", ".iiq", ".k25", ".kdc", ".mrw", ".nef", ".nrw", ".orf", ".ori",
    ".pef", ".psd", ".raf", ".raw", ".rw2", ".rwl", ".sr2", ".srf", ".srw", ".x3f", ".heic", ".heif", ".hif", ".insp",
    ".jp2", ".jpe", ".jxl", ".mpo", ".svg", ".tif", ".tiff",
];
/// `Object.keys(mimeTypes.video)`.
pub const VIDEO_EXTENSIONS: &[&str] = &[
    ".3gp", ".3gpp", ".avi", ".flv", ".insv", ".m2t", ".m2ts", ".m4v", ".mkv", ".mov", ".mp4", ".mpe", ".mpeg", ".mpg",
    ".mts", ".mxf", ".ts", ".vob", ".webm", ".wmv",
];
pub const SIDECAR_EXTENSIONS: &[&str] = &[".xmp"];
const PROFILE_EXTENSIONS: &[&str] =
    &[".avif", ".jfif", ".jpeg", ".jpg", ".png", ".webp", ".dng", ".heic", ".heif", ".svg"];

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
    }

    #[test]
    fn writes_beside_the_file_with_its_extension() {
        let partial = |path: &str| super::partial(std::path::Path::new(path)).to_string_lossy().into_owned();
        assert_eq!(partial("/t/a/id_preview.jpeg"), "/t/a/id_preview.partial.jpeg");
        assert_eq!(partial("/v/id.mp4"), "/v/id.partial.mp4");
        assert_eq!(partial("/v/id"), "/v/id.partial");
    }
}
