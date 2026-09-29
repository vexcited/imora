//! reading metadata the way gallery's `MetadataRepository` does, through exiftool-vendored's
//! parsing, ported to rust. `imora exif <file>...` prints what it reads, in exiftool-vendored's
//! json shape, to compare with `dev/gallery-exif.mjs`.

pub mod datetime;
pub mod gps;
pub mod read;
pub mod zone;

pub use crate::exiftool::exiftool_path;

/// gallery's `geoTz` option, `geo-tz`'s zone for a coordinate. exiftool's own
/// `GeolocationTimeZone` answers first and is present whenever a file has coordinates, so this
/// is only a fallback that stays unanswered for now.
pub fn geo_tz(_latitude: f64, _longitude: f64) -> Option<String> {
    None
}

/// `imora exif <file>...`, one json line per file.
pub async fn print(files: &[String]) {
    for file in files {
        let path = std::path::Path::new(file);
        let tags = read::read_tags(path, crate::is_video(file)).await;
        let line = serde_json::json!({ "file": file, "tags": tags.to_json() });
        println!("{line}");
    }
}
