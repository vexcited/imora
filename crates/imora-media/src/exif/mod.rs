//! reading metadata the way gallery's `MetadataRepository` does, through exiftool-vendored's
//! parsing, ported to rust.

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
