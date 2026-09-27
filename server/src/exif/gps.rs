//! exiftool-vendored's `GPS` and `CoordinateParser`: coordinates from raw tags, with the
//! reference and sign corrections it applies.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use super::{js_round, zone::js_string};

pub struct GpsResult {
    pub latitude: f64,
    pub longitude: f64,
    pub latitude_ref: &'static str,
    pub longitude_ref: &'static str,
}

pub enum Gps {
    /// no usable coordinates, nothing is replaced.
    Missing,
    /// coordinates exiftool-vendored rejects, every gps tag is dropped.
    Invalid,
    Valid(GpsResult),
}

/// `roundGpsDecimal`, six decimals.
fn round6(value: f64) -> f64 {
    if value == 0.0 || value.abs() < f64::EPSILON {
        return 0.0;
    }
    js_round(value * 1e6) / 1e6
}

static DECIMAL_COORDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(-?[0-9]+(?:\.[0-9]+)?)[,\s]+(-?[0-9]+(?:\.[0-9]+)?)$").unwrap());
static DECIMAL_COORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(-?[0-9]+(?:\.[0-9]+)?)$").unwrap());
static DMS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)^(?<degrees>-?[0-9]+)\s*(?:°|DEG)\s*(?<minutes>[0-9]+)\s*['′]\s*(?<seconds>[0-9]+(?:\.[0-9]+)?)\s*["″]\s?(?<direction>[NSEW])?[\s,]{0,3}(?<remainder>.*)$"#).unwrap()
});
static DM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?<degrees>-?[0-9]+)\s*(?:°|DEG)\s*(?<minutes>[0-9]+(?:\.[0-9]+)?)\s?['′]\s?(?<direction>[NSEW])?(?<remainder>.*)$").unwrap()
});
static D: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?<degrees>-?[0-9]+(?:\.[0-9]+)?)\s*(?:°|DEG)\s?(?<direction>[NSEW])?(?<remainder>.*)$").unwrap()
});

struct Coordinate {
    decimal: f64,
    direction: Option<char>,
    remainder: String,
}

fn max_degrees(direction: Option<char>) -> f64 {
    if matches!(direction, Some('N' | 'S')) { 90.0 } else { 180.0 }
}

/// `toDecimalDegrees`.
fn to_decimal(degrees: f64, minutes: f64, seconds: f64, direction: Option<char>) -> Option<f64> {
    let mut decimal = degrees.abs() + minutes.abs() / 60.0 + seconds.abs() / 3600.0;
    if matches!(direction, Some('S' | 'W')) || degrees.signum() < 0.0 && degrees != 0.0 {
        decimal = -decimal;
    }
    (decimal.abs() <= max_degrees(direction)).then(|| round6(decimal))
}

/// `parseCoordinate(input, expectRemainders)`, `None` where the javascript throws.
fn parse_coordinate(input: &str, expect_remainders: bool) -> Option<Coordinate> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    if DECIMAL_COORD.is_match(input) {
        let r = round6(input.parse().ok()?);
        return Some(Coordinate { decimal: r, direction: None, remainder: String::new() });
    }
    let (caps, format) = if let Some(caps) = DMS.captures(input) {
        (caps, 3)
    } else if let Some(caps) = DM.captures(input) {
        (caps, 2)
    } else {
        (D.captures(input)?, 1)
    };
    let remainder = caps.name("remainder").map_or("", |m| m.as_str()).trim().to_string();
    if !expect_remainders && !remainder.is_empty() {
        return None;
    }
    let direction = caps.name("direction").and_then(|m| m.as_str().to_uppercase().chars().next());
    let degrees: f64 = caps["degrees"].parse().ok()?;
    let (minutes, seconds) = match format {
        3 => {
            let minutes: f64 = caps["minutes"].parse::<i64>().ok()? as f64;
            let seconds: f64 = caps["seconds"].parse().ok()?;
            if minutes >= 60.0 || seconds >= 60.0 {
                return None;
            }
            (minutes, seconds)
        }
        2 => {
            let minutes: f64 = caps["minutes"].parse().ok()?;
            if minutes >= 60.0 {
                return None;
            }
            (minutes, 0.0)
        }
        _ => (0.0, 0.0),
    };
    if degrees.abs() > max_degrees(direction) {
        return None;
    }
    Some(Coordinate { decimal: to_decimal(degrees, minutes, seconds, direction)?, direction, remainder })
}

/// `parseCoordinates(input)`.
fn parse_coordinates(input: &str) -> Option<(f64, f64)> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    if DECIMAL_COORDS.is_match(input) {
        let mut parts = input.split(|c: char| c == ',' || c.is_whitespace()).filter(|p| !p.is_empty());
        let lat = round6(parts.next()?.parse().ok()?);
        let lon = round6(parts.next()?.parse().ok()?);
        return Some((lat, lon));
    }
    let first = parse_coordinate(input, true)?;
    if first.remainder.trim().is_empty() {
        return None;
    }
    let second = parse_coordinate(&first.remainder, false)?;
    let (mut lat, mut lon) = (None, None);
    for coord in [first, second] {
        match coord.direction? {
            'N' | 'S' => {
                if lat.is_some() {
                    return None;
                }
                lat = Some(coord.decimal);
            }
            _ => {
                if lon.is_some() {
                    return None;
                }
                lon = Some(coord.decimal);
            }
        }
    }
    Some((lat?, lon?))
}

fn blank(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(v) => js_string(v).trim().is_empty(),
    }
}

/// `_parseCoordinate`, `Err` where parsing throws.
fn coordinate(value: Option<&Value>) -> Result<Option<f64>, ()> {
    if blank(value) {
        return Ok(None);
    }
    match value {
        Some(Value::Number(n)) => Ok(n.as_f64()),
        Some(v) => parse_coordinate(&js_string(v), false).map(|c| Some(c.decimal)).ok_or(()),
        None => Ok(None),
    }
}

fn coordinates(value: Option<&Value>) -> Option<(f64, f64)> {
    if blank(value) {
        return None;
    }
    parse_coordinates(&js_string(value?))
}

/// `processCoordinate`, `None` when out of range.
fn process(
    value: f64,
    raw_ref: Option<&Value>,
    geo_value: Option<f64>,
    positive: &'static str,
    negative: &'static str,
    max: f64,
) -> Option<(f64, &'static str)> {
    let raw_ref_blank = blank(raw_ref);
    let first = raw_ref
        .map(js_string)
        .unwrap_or_default()
        .trim()
        .to_uppercase()
        .chars()
        .next()
        .map(String::from)
        .unwrap_or_default();
    let mut reference: &'static str = if first == positive {
        positive
    } else if first == negative {
        negative
    } else if !raw_ref_blank {
        if value < 0.0 { negative } else { positive }
    } else {
        ""
    };
    if value.abs() > max {
        return None;
    }
    let mut value = value;
    if reference == negative {
        value = -value.abs();
    }
    if let Some(geo) = geo_value
        && (geo.abs() - value.abs()).abs() < 1.0
    {
        if geo.signum() != value.signum() {
            value = -value;
        }
        reference = if geo < 0.0 { negative } else { positive };
    }
    let _ = reference;
    let expected = if value < 0.0 { negative } else { positive };
    Some((round6(value), expected))
}

/// `parseGPSLocation(tags, { ignoreZeroZeroLatLon: true })`.
pub fn parse(tags: &Map<String, Value>) -> Gps {
    let mut latitude = coordinate(tags.get("GPSLatitude")).ok().flatten();
    let mut longitude = coordinate(tags.get("GPSLongitude")).ok().flatten();
    if latitude.is_none() || longitude.is_none() {
        let position = coordinates(tags.get("GPSPosition"));
        latitude = latitude.or(position.map(|p| p.0));
        longitude = longitude.or(position.map(|p| p.1));
    }
    let (Some(latitude), Some(longitude)) = (latitude, longitude) else { return Gps::Missing };
    if latitude == 0.0 && longitude == 0.0 {
        return Gps::Invalid;
    }
    let geo = coordinates(tags.get("GeolocationPosition"));
    let lat = process(latitude, tags.get("GPSLatitudeRef"), geo.map(|g| g.0), "N", "S", 90.0);
    let lon = process(longitude, tags.get("GPSLongitudeRef"), geo.map(|g| g.1), "E", "W", 180.0);
    match (lat, lon) {
        (Some((latitude, latitude_ref)), Some((longitude, longitude_ref))) => {
            Gps::Valid(GpsResult { latitude, longitude, latitude_ref, longitude_ref })
        }
        _ => Gps::Invalid,
    }
}
