//! exiftool-vendored's `Timezones`: which offsets count as real, zone normalization, and the
//! heuristics that find a photo's zone in its raw tags.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use super::{
    datetime::ExifDateTime,
    luxon::{self, Zone},
};

/// `ValidTimezoneOffsets` in minutes, archaic offsets and baker island time are off by default.
const VALID_OFFSETS: [f64; 42] = [
    -660.0, -600.0, -570.0, -540.0, -510.0, -480.0, -420.0, -360.0, -300.0, -240.0, -210.0, -180.0, -150.0, -120.0,
    -60.0, 0.0, 60.0, 120.0, 180.0, 210.0, 240.0, 270.0, 300.0, 330.0, 345.0, 360.0, 390.0, 420.0, 480.0, 510.0, 525.0,
    540.0, 570.0, 585.0, 600.0, 630.0, 660.0, 720.0, 765.0, 780.0, 825.0, 840.0,
];

fn valid_offsets() -> impl Iterator<Item = f64> {
    VALID_OFFSETS.into_iter()
}

/// `validTzOffsetMinutes`.
pub fn valid_offset(minutes: f64) -> bool {
    minutes != -1.0 && valid_offsets().any(|valid| valid == minutes)
}

/// `offsetMinutesToZoneName`.
pub fn offset_to_zone_name(minutes: f64) -> Option<String> {
    if !valid_offset(minutes) {
        return None;
    }
    if minutes == 0.0 {
        return Some("UTC".into());
    }
    let sign = if minutes < 0.0 { "-" } else { "+" };
    let hours = (minutes.abs() / 60.0).floor();
    let rest = (minutes.abs() % 60.0).abs();
    Some(if rest == 0.0 { format!("UTC{sign}{hours}") } else { format!("UTC{sign}{hours}:{rest:02}") })
}

/// `inferLikelyOffsetMinutes(delta)`, the nearest valid offset within 30 minutes.
pub fn infer_likely_offset(delta: f64) -> Option<f64> {
    let mut best: Option<(f64, f64)> = None;
    for offset in valid_offsets() {
        let diff = (offset - delta).abs();
        if diff <= 30.0 && best.is_none_or(|(min, _)| diff < min) {
            best = Some((diff, offset));
        }
    }
    best.map(|(_, offset)| offset)
}

const ZULUS: [&str; 14] = [
    "0",
    "UTC",
    "GMT",
    "Z",
    "Etc/UTC",
    "+0",
    "+00",
    "-00",
    "+00:00",
    "-00:00",
    "UTC+0",
    "GMT+0",
    "UTC+00:00",
    "GMT+00:00",
];

/// `isUTC` for a string.
pub fn is_utc(zone: &str) -> bool {
    ZULUS.contains(&zone)
}

/// exiftool-vendored's `normalizeZone` for a luxon zone.
pub fn normalize_zone(zone: &Zone) -> Option<Zone> {
    if zone.is_unset() {
        return None;
    }
    if zone.is_universal() && zone.offset(0) == 0.0 {
        return Some(Zone::UTC);
    }
    zone_valid(zone).then(|| zone.clone())
}

static OFFSET_STRING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:UTC|GMT)?(?<sign>[+−-])(?<hours>[0-9]{1,2})(?::?(?<minutes>[0-9]{2})(?::(?<seconds>[0-9]{2}))?)?$")
        .unwrap()
});
static ZULU_PREFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:Zulu|Z|GMT)(?:(?-u:\b)|$)").unwrap());
static IANA_FORMAT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_]{2,15}(?:/[A-Za-z0-9_]{3,15}){0,2}$").unwrap());

/// `parseTimezoneOffsetToMinutes`.
fn parse_offset_minutes(s: &str) -> Option<f64> {
    if is_utc(s) {
        return Some(0.0);
    }
    let caps = OFFSET_STRING.captures(s)?;
    let h: f64 = caps["hours"].parse::<i32>().ok()?.into();
    let m: f64 = caps.name("minutes").map_or(Some(0), |m| m.as_str().parse::<i32>().ok())?.into();
    let sec: f64 = caps.name("seconds").map_or(Some(0), |m| m.as_str().parse::<i32>().ok())?.into();
    if !(0.0..=14.0).contains(&h) || m >= 60.0 || sec >= 60.0 {
        return None;
    }
    let sign = if caps["sign"] == *"+" { 1.0 } else { -1.0 };
    Some(sign * (h * 60.0 + m + sec / 60.0))
}

/// `isZoneValid` for a normalized zone.
fn zone_valid(zone: &Zone) -> bool {
    !zone.is_unset() && (!zone.is_universal() || valid_offset(zone.offset(0)))
}

/// exiftool-vendored's `normalizeZone` for a string.
pub fn normalize_str(input: &str) -> Option<Zone> {
    if input.trim().is_empty() {
        return None;
    }
    if is_utc(input) {
        return Some(Zone::UTC);
    }
    // the replacement sees the untrimmed input, like the javascript.
    let s = ZULU_PREFIX.replace(input, "UTC").into_owned();
    if s.trim().is_empty() {
        return None;
    }
    if let Some(fixed) = parse_offset_minutes(&s)
        && valid_offset(fixed)
    {
        return Some(Zone::Fixed(fixed));
    }
    if !IANA_FORMAT.is_match(&s) {
        return None;
    }
    let zone = luxon::normalize(&s)?;
    (zone_valid(&zone) && zone.name() != Zone::UNSET.name()).then_some(zone)
}

/// a zone and where it was found, `TzSrc`.
#[derive(Clone, Debug, PartialEq)]
pub struct TzSrc {
    pub zone: String,
    pub src: String,
    pub leftovers: Option<String>,
}

impl TzSrc {
    fn new(zone: String, src: &str) -> Self {
        Self { zone, src: src.to_string(), leftovers: None }
    }
}

static TZA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s([a-z]{2,5})$").unwrap());
static ENDS_UTC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[.0-9\s](?:UTC|Z)$").unwrap());
static TZ_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?<Z>Z)|((UTC)?(?<sign>[+−-])(?<hours>[0-9][0-9]?)(?::?(?<minutes>[0-9][0-9])(?::(?<seconds>[0-9][0-9]))?)?)$")
        .unwrap()
});

/// `TzAbbreviationOffsetMinutes`, unambiguous abbreviations only.
fn abbreviation_offset(tza: &str) -> Option<f64> {
    let minutes = match tza {
        "UTC" | "GMT" | "WET" => 0,
        "NST" => -210,
        "NDT" => -150,
        "ADT" => -180,
        "EST" => -300,
        "EDT" => -240,
        "CDT" => -300,
        "MST" => -420,
        "MDT" => -360,
        "PST" => -480,
        "PDT" => -420,
        "AKST" => -540,
        "AKDT" => -480,
        "HST" => -600,
        "WEST" | "CET" | "WAT" => 60,
        "CEST" | "EET" | "CAT" | "SAST" => 120,
        "EEST" | "MSK" | "TRT" | "EAT" => 180,
        "IRST" => 210,
        "IRDT" | "AFT" => 270,
        "PKT" => 300,
        "NPT" => 345,
        "MMT" => 390,
        "ICT" => 420,
        "SGT" | "HKT" | "PHT" | "AWST" => 480,
        "JST" | "KST" => 540,
        "ACST" => 570,
        "ACDT" => 630,
        "AEST" => 600,
        "AEDT" => 660,
        "NZST" => 720,
        "NZDT" => 780,
        "CHAST" => 765,
        "CHADT" => 825,
        "COT" | "PET" => -300,
        "VET" | "BOT" | "CLT" => -240,
        "CLST" | "ART" | "BRT" | "UYT" => -180,
        "CVT" | "AZOT" => -60,
        "MUT" | "SCT" => 240,
        _ => return None,
    };
    Some(f64::from(minutes))
}

/// `extractZone` for a string.
pub fn extract_zone_str(value: &str) -> Option<TzSrc> {
    if value.trim().is_empty() {
        return None;
    }
    if let Some(zone) = normalize_str(value) {
        return Some(TzSrc::new(zone.name(), "normalizeZone"));
    }
    let mut s = value.trim().to_string();
    let mut stripped = None;
    if !ENDS_UTC.is_match(&s)
        && let Some(caps) = TZA.captures(&s)
    {
        stripped = Some(caps[1].to_string());
        s.truncate(caps.get(0).expect("match").start());
    }
    if s.trim().is_empty() {
        return None;
    }
    if let Some(zone) = normalize_str(&s) {
        return Some(TzSrc::new(zone.name(), "normalizeZone"));
    }
    if let Some(caps) = TZ_RE.captures(&s) {
        let leftovers = s[..caps.get(0).expect("match").start()].to_string();
        let leftovers = (!leftovers.trim().is_empty()).then_some(leftovers);
        if caps.name("Z").is_some() {
            return Some(TzSrc { zone: "UTC".into(), src: "Z".into(), leftovers });
        }
        let int = |name: &str| caps.name(name).map_or(0.0, |m| m.as_str().parse::<f64>().unwrap_or(f64::NAN));
        let sign = if caps.name("sign").is_some_and(|m| m.as_str() == "+") { 1.0 } else { -1.0 };
        let minutes = sign * (int("hours") * 60.0 + int("minutes") + int("seconds") / 60.0);
        if let Some(zone) = offset_to_zone_name(minutes) {
            return Some(TzSrc { zone, src: "offsetMinutesToZoneName".into(), leftovers });
        }
    }
    if let Some(tza) = stripped
        && let Some(minutes) = abbreviation_offset(&tza.to_uppercase())
        && let Some(zone) = offset_to_zone_name(minutes)
    {
        let leftovers = (!s.trim().is_empty()).then_some(s);
        return Some(TzSrc { zone, src: "tzAbbreviation".into(), leftovers });
    }
    None
}

/// `extractZone` for a raw exiftool value.
pub fn extract_zone(value: &Value) -> Option<TzSrc> {
    match value {
        Value::Array(items) => items.iter().find(|item| !item.is_null()).and_then(extract_zone),
        Value::Number(n) => {
            let hours = n.as_f64()?;
            offset_to_zone_name(hours * 60.0).map(|zone| TzSrc::new(zone, "hourOffset"))
        }
        Value::String(s) => extract_zone_str(s),
        _ => None,
    }
}

const OFFSET_TAGS: [&str; 4] = ["TimeZone", "OffsetTimeOriginal", "OffsetTimeDigitized", "TimeZoneOffset"];

/// `CapturedAtTagNames`, also `inferTimezoneFromDatestampTags`.
pub const CAPTURED_AT_TAGS: [&str; 8] = [
    "SubSecDateTimeOriginal",
    "SubSecCreateDate",
    "DateTimeOriginal",
    "CreateDate",
    "MediaCreateDate",
    "CreationDate",
    "DateTimeCreated",
    "TimeCreated",
];

/// javascript `String(value)` for a raw exiftool value.
pub fn js_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "null".into(),
        Value::Array(items) => items
            .iter()
            .map(|item| if item.is_null() { String::new() } else { js_string(item) })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
        Value::Number(n) => super::js_number_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::Bool(b) => b.to_string(),
    }
}

/// `toBoolean`.
pub fn to_boolean(value: &Value) -> Option<bool> {
    if let Value::Bool(b) = value {
        return Some(*b);
    }
    if value.is_null() {
        return None;
    }
    match js_string(value).trim().to_lowercase().as_str() {
        "true" | "yes" | "1" | "on" => Some(true),
        "false" | "no" | "0" | "off" => Some(false),
        _ => None,
    }
}

static NIKON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bnikon\b").unwrap());

/// `extractTzOffsetFromTags`, with nikon's `DaylightSavings` quirk.
pub fn from_tags(t: &Map<String, Value>) -> Option<TzSrc> {
    for tag in OFFSET_TAGS {
        let Some(offset) = t.get(tag).and_then(extract_zone) else { continue };
        let make = t.get("Make").map_or("undefined".to_string(), js_string);
        let dst = t.get("DaylightSavings").and_then(to_boolean) == Some(true) && NIKON.is_match(&make);
        if dst && let Some(Zone::Fixed(fixed)) = normalize_str(&offset.zone) {
            let adjusted = Zone::Fixed(fixed + 60.0);
            return Some(TzSrc::new(adjusted.name(), &format!("{tag} (adjusted for DaylightSavings)")));
        }
        return Some(TzSrc { src: tag.to_string(), ..offset });
    }
    None
}

/// `extractTzOffsetFromDatestamps`, ignoring utc offsets some apps add to every datestamp.
pub fn from_datestamps(t: &Map<String, Value>) -> Option<TzSrc> {
    for tag in CAPTURED_AT_TAGS {
        let Some(value) = t.get(tag).filter(|v| !v.is_null()) else { continue };
        if let Some(offset) = extract_zone(value)
            && !is_utc(&offset.zone)
        {
            return Some(TzSrc { src: tag.to_string(), ..offset });
        }
    }
    None
}

/// the epoch seconds of a zoneless or utc datestamp read as utc.
fn utc_seconds(edt: &ExifDateTime, allow_utc: bool) -> Option<i64> {
    let zoneless_or_utc = match &edt.zone {
        None => true,
        Some(zone) => allow_utc && is_utc(zone),
    };
    if !zoneless_or_utc {
        return None;
    }
    edt.set_zone("UTC", Some(true), None).map(|utc| utc.to_epoch_seconds(None))
}

/// `extractTzOffsetFromUTCOffset`, the offset between a local capture time and a utc one.
pub fn from_utc_offset(t: &Map<String, Value>) -> Option<TzSrc> {
    let not_blank = |tag: &str| {
        t.get(tag).filter(|v| !matches!(v, Value::Null) && !(v.is_string() && js_string(v).trim().is_empty()))
    };
    let gps_stamp = match (not_blank("GPSDateStamp"), not_blank("GPSTimeStamp")) {
        (Some(date), Some(time)) => Some(Value::String(format!("{} {}", js_string(date), js_string(time)))),
        _ => None,
    };
    let utc = ["GPSDateTime", "DateTimeUTC", "GPSDateTimeStamp", "SonyDateTime2"].into_iter().find_map(|tag| {
        let value = if tag == "GPSDateTimeStamp" { gps_stamp.clone() } else { t.get(tag).cloned() };
        let edt = ExifDateTime::from_exif_strict_value(value.as_ref()?, None)?;
        utc_seconds(&edt, true).map(|s| (tag, s))
    })?;
    let local = CAPTURED_AT_TAGS.into_iter().find_map(|tag| {
        let edt = ExifDateTime::from_exif_strict_value(t.get(tag)?, None)?;
        utc_seconds(&edt, false).map(|s| (tag, s))
    })?;
    let offset = infer_likely_offset((local.1 - utc.1) as f64 / 60.0)?;
    offset_to_zone_name(offset).map(|zone| TzSrc::new(zone, &format!("offset between {} and {}", local.0, utc.0)))
}

/// `extractTzOffsetFromTimeStamp`, enabled by gallery through `inferTimezoneFromTimeStamp`.
pub fn from_time_stamp(t: &Map<String, Value>) -> Option<TzSrc> {
    let ts = ExifDateTime::from_value(t.get("TimeStamp")?, None)?;
    for tag in CAPTURED_AT_TAGS {
        let Some(Value::String(v)) = t.get(tag) else { continue };
        let Some(ea) = ExifDateTime::from(v, None) else { continue };
        if let Some(zone) = &ea.zone {
            return Some(TzSrc::new(zone.clone(), tag));
        }
        let delta = ((ea.to_epoch_seconds(Some("UTC")) - ts.to_epoch_seconds(None)) as f64 / 60.0).floor();
        if let Some(zone) = infer_likely_offset(delta).and_then(offset_to_zone_name) {
            return Some(TzSrc::new(zone, &format!("offset between {tag} and TimeStamp")));
        }
    }
    None
}

/// `getZoneName({ zoneName, tzoffsetMinutes })`.
pub fn zone_name(zone_name: Option<&str>, tzoffset_minutes: Option<f64>) -> Option<String> {
    let result = zone_name
        .and_then(normalize_str)
        .map(|zone| zone.name())
        .or_else(|| tzoffset_minutes.and_then(offset_to_zone_name));
    result.filter(|name| !name.trim().is_empty() && *name != Zone::UNSET.name())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn extracts_zones_like_exiftool_vendored() {
        let zone = |v: &str| extract_zone_str(v).map(|t| (t.zone, t.src, t.leftovers));
        assert_eq!(zone("+08:00"), Some(("UTC+8".into(), "normalizeZone".into(), None)));
        assert_eq!(
            zone("2023:01:15 10:30:00-08:00"),
            Some(("UTC-8".into(), "offsetMinutesToZoneName".into(), Some("2023:01:15 10:30:00".into())))
        );
        assert_eq!(zone("2023:01:15 10:30:00Z"), Some(("UTC".into(), "Z".into(), Some("2023:01:15 10:30:00".into()))));
        assert_eq!(zone("America/Los_Angeles").map(|z| z.0), Some("America/Los_Angeles".into()));
        assert_eq!(zone("+05:30").map(|z| z.0), Some("UTC+5:30".into()));
        assert_eq!(
            zone("2023:01:15 10:30:00 PDT").map(|z| (z.0, z.1)),
            Some(("UTC-7".into(), "tzAbbreviation".into()))
        );
        assert_eq!(zone("invalid"), None);
        assert_eq!(extract_zone(&json!(-8)).map(|z| z.zone), Some("UTC-8".into()));
    }

    #[test]
    fn infers_the_nearest_valid_offset() {
        assert_eq!(infer_likely_offset(485.0), Some(480.0));
        assert_eq!(infer_likely_offset(443.0), Some(420.0));
        assert_eq!(infer_likely_offset(100.0), Some(120.0));
        assert_eq!(infer_likely_offset(900.0), None);
    }
}
