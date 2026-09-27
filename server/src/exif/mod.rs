//! reading metadata the way gallery's `MetadataRepository` does, through exiftool-vendored's
//! parsing, ported to rust. `imora exif <file>...` prints what it reads, in exiftool-vendored's
//! json shape, to compare with `dev/gallery-exif.mjs`.

pub mod datetime;
pub mod gps;
pub mod luxon;
pub mod read;
pub mod zone;

use serde_json::Value;

pub use crate::media::exiftool::exiftool_path;

/// javascript `Math.round`, halves go up.
pub fn js_round(x: f64) -> f64 {
    let floor = x.floor();
    if x - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// a javascript number as json, integers without a fraction.
pub fn js_number(x: f64) -> Value {
    if x.is_finite() && x.fract() == 0.0 && x.abs() < 9_007_199_254_740_992.0 {
        Value::from(x as i64)
    } else {
        serde_json::Number::from_f64(x).map_or(Value::Null, Value::Number)
    }
}

/// javascript `Number.prototype.toString()`.
pub fn js_number_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    let sign = if x < 0.0 { "-" } else { "" };
    // rust's `{:e}` prints the shortest digits that round trip, like javascript.
    let sci = format!("{:e}", x.abs());
    let (mantissa, exponent) = sci.split_once('e').expect("scientific notation");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i64;
    let n = exponent.parse::<i64>().expect("exponent") + 1;
    let body = if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let e = n - 1;
        let e_sign = if e < 0 { "-" } else { "+" };
        if k == 1 {
            format!("{digits}e{e_sign}{}", e.abs())
        } else {
            format!("{}.{}e{e_sign}{}", &digits[..1], &digits[1..], e.abs())
        }
    };
    format!("{sign}{body}")
}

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
        let tags = read::read_tags(path, crate::media::is_video(file)).await;
        let line = serde_json::json!({ "file": file, "tags": tags.to_json() });
        println!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_print_like_javascript() {
        assert_eq!(js_number_string(13.59), "13.59");
        assert_eq!(js_number_string(1e21), "1e+21");
        assert_eq!(js_number_string(1.5e-7), "1.5e-7");
        assert_eq!(js_number_string(0.000001), "0.000001");
        assert_eq!(js_number_string(-120.0), "-120");
        assert_eq!(js_round(-2.5), -2.0);
        assert_eq!(js_round(2.5), 3.0);
    }
}
