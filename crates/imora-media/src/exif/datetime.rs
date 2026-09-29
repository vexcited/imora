//! exiftool-vendored's `ExifDateTime`, `ExifTime` and `ExifDate`, with `TimeParsing`.

use imora_js as js;
use imora_js::luxon::{self, DateTime, Zone};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use super::zone;

/// a zone argument of `fromFormat`, a zone name or exiftool-vendored's unset sentinel.
#[derive(Clone)]
enum ZoneArg {
    Name(String),
    Unset,
}

struct Fmt {
    fmt: String,
    zone: ZoneArg,
    unset_milliseconds: bool,
    inferred_zone: bool,
}

fn not_blank(s: Option<&str>) -> Option<&str> {
    s.filter(|s| !s.trim().is_empty())
}

/// `timeFormats({ formatPrefixes, defaultZone })`.
fn time_formats(prefixes: &[&str], default_zone: Option<&str>) -> Vec<Fmt> {
    let zone = default_zone.map_or(ZoneArg::Unset, |z| ZoneArg::Name(z.to_string()));
    let inferred_zone = not_blank(default_zone).is_some();
    let mut out = Vec::new();
    for prefix in prefixes {
        for (fmt, unset_milliseconds) in [("HH:mm:ss.u", false), ("HH:mm:ss", true), ("HH:mm", true)] {
            out.push(Fmt { fmt: format!("{prefix}{fmt}"), zone: zone.clone(), unset_milliseconds, inferred_zone });
        }
    }
    out
}

struct Parsed {
    dt: DateTime,
    unset_zone: bool,
    inferred_zone: bool,
    unset_milliseconds: bool,
}

/// `parseDateTime(text, fmts)`.
fn parse_date_time(text: &str, fmts: Vec<Fmt>) -> Option<Parsed> {
    let s = text.trim();
    if s.is_empty() {
        return None;
    }
    let extracted = zone::extract_zone_str(s);
    let input = extracted.as_ref().and_then(|e| e.leftovers.as_deref()).unwrap_or(s);
    for ea in fmts {
        let (zone, sentinel) = match (&extracted, &ea.zone) {
            (Some(e), _) => (luxon::normalize(&e.zone), false),
            (None, ZoneArg::Name(name)) => (luxon::normalize(name), false),
            (None, ZoneArg::Unset) => (Some(Zone::UNSET), true),
        };
        // an invalid zone makes an invalid date.
        let Some(zone) = zone else { continue };
        let Some(dt) = luxon::from_format(input, &ea.fmt, zone) else { continue };
        let unset_zone = extracted.is_none() && sentinel;
        let inferred_zone = if extracted.is_some() || unset_zone { false } else { ea.inferred_zone };
        return Some(Parsed { dt, unset_zone, inferred_zone, unset_milliseconds: ea.unset_milliseconds });
    }
    None
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExifDateTime {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
    pub millisecond: Option<i64>,
    pub tzoffset_minutes: Option<f64>,
    pub raw_value: Option<String>,
    pub zone_name: Option<String>,
    pub inferred_zone: Option<bool>,
    /// `getZoneName({ zoneName, tzoffsetMinutes })`.
    pub zone: Option<String>,
}

static DIGITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9]+$").unwrap());

const LOOSE_FORMATS: [&str; 7] = [
    "MMM d y HH:mm:ss",
    "MMM d y, HH:mm:ss",
    "ccc MMM d HH:mm:ss y",
    "ccc d MMM y h:mm:ss a",
    "ccc d MMM y HH:mm:ss",
    "d MMM y h:mm:ss a",
    "d MMM y HH:mm:ss",
];

impl ExifDateTime {
    /// `ExifDateTime.from(text, defaultZone)` for a string.
    pub fn from(text: &str, default_zone: Option<&str>) -> Option<Self> {
        if text.trim().is_empty() {
            return None;
        }
        Self::from_exif_strict(text, default_zone)
            .or_else(|| Self::from_iso(text, default_zone))
            .or_else(|| Self::from_exif_loose(text, default_zone))
    }

    /// `ExifDateTime.from(value)` for a raw exiftool value, only strings parse.
    pub fn from_value(value: &Value, default_zone: Option<&str>) -> Option<Self> {
        value.as_str().and_then(|text| Self::from(text, default_zone))
    }

    /// `ExifDateTime.fromEXIF(text, defaultZone)`.
    pub fn from_exif(text: &str, default_zone: Option<&str>) -> Option<Self> {
        if text.trim().is_empty() {
            return None;
        }
        Self::from_exif_strict(text, default_zone).or_else(|| Self::from_exif_loose(text, default_zone))
    }

    pub fn from_exif_strict(text: &str, default_zone: Option<&str>) -> Option<Self> {
        if text.trim().is_empty() {
            return None;
        }
        Self::from_patterns(text, time_formats(&["y:MM:dd ", "y:M:d "], default_zone))
            .or_else(|| Self::from_iso(text, default_zone))
    }

    pub fn from_exif_strict_value(value: &Value, default_zone: Option<&str>) -> Option<Self> {
        value.as_str().and_then(|text| Self::from_exif_strict(text, default_zone))
    }

    fn from_iso(text: &str, default_zone: Option<&str>) -> Option<Self> {
        if text.trim().is_empty() || DIGITS.is_match(text) {
            return None;
        }
        Self::from_patterns(text, time_formats(&["y-MM-dd'T'", "y-MM-dd ", "y-M-d "], default_zone))
    }

    fn from_exif_loose(text: &str, default_zone: Option<&str>) -> Option<Self> {
        if text.trim().is_empty() {
            return None;
        }
        let zone = not_blank(default_zone).map_or(ZoneArg::Unset, |z| ZoneArg::Name(z.to_string()));
        let fmts = LOOSE_FORMATS
            .iter()
            .map(|fmt| Fmt { fmt: fmt.to_string(), zone: zone.clone(), unset_milliseconds: false, inferred_zone: true })
            .collect();
        Self::from_patterns(text, fmts)
    }

    fn from_patterns(text: &str, fmts: Vec<Fmt>) -> Option<Self> {
        let parsed = parse_date_time(text, fmts)?;
        Self::from_date_time(&parsed.dt, Some(text), parsed.unset_milliseconds, Some(parsed.inferred_zone))
    }

    /// `ExifDateTime.fromDateTime(dt, { rawValue, unsetMilliseconds, inferredZone })`.
    pub fn from_date_time(
        dt: &DateTime,
        raw_value: Option<&str>,
        unset_milliseconds: bool,
        inferred_zone: Option<bool>,
    ) -> Option<Self> {
        if dt.c.year == 0 || dt.c.year == 1 {
            return None;
        }
        let zone_name = (!dt.zone.is_unset() && dt.zone.name() != Zone::UNSET.name()).then(|| dt.zone.name());
        let tzoffset_minutes = (dt.offset != -1.0).then_some(dt.offset);
        Some(Self {
            year: dt.c.year,
            month: dt.c.month,
            day: dt.c.day,
            hour: dt.c.hour,
            minute: dt.c.minute,
            second: dt.c.second,
            millisecond: (!(dt.c.millisecond == 0 && unset_milliseconds)).then_some(dt.c.millisecond),
            zone: zone::zone_name(zone_name.as_deref(), tzoffset_minutes),
            tzoffset_minutes,
            raw_value: raw_value.map(str::to_string),
            zone_name,
            inferred_zone,
        })
    }

    pub fn has_zone(&self) -> bool {
        self.zone.is_some()
    }

    /// `toDateTime(overrideZone)`, a zoneless value lands in the process zone like luxon's default.
    pub fn to_date_time(&self, override_zone: Option<&str>) -> Option<DateTime> {
        let name = override_zone.map(str::to_string).or_else(|| self.zone.clone());
        let zone = match name {
            Some(name) => zone::normalize_str(&name).or_else(|| luxon::normalize(&name))?,
            None => luxon::system_zone(),
        };
        let c = luxon::Civil {
            year: self.year,
            month: self.month,
            day: self.day,
            hour: self.hour,
            minute: self.minute,
            second: self.second,
            millisecond: self.millisecond.unwrap_or(0),
        };
        DateTime::from_object(c, zone)
    }

    pub fn to_epoch_seconds(&self, override_zone: Option<&str>) -> i64 {
        self.to_date_time(override_zone).map_or(0, |dt| dt.to_unix_integer())
    }

    /// `setZone(zone, { keepLocalTime, inferredZone })`, keeping local time by default only when
    /// this value has no zone of its own.
    pub fn set_zone(&self, zone: &str, keep_local_time: Option<bool>, inferred_zone: Option<bool>) -> Option<Self> {
        let dt = self.to_date_time(None)?;
        let moved = dt.set_zone_named(zone, keep_local_time.unwrap_or(!self.has_zone()))?;
        Self::from_date_time(
            &moved,
            self.raw_value.as_deref(),
            self.millisecond.is_none(),
            Some(inferred_zone.unwrap_or(true)),
        )
    }

    pub fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("_ctor".into(), json!("ExifDateTime"));
        for (key, value) in [
            ("year", Some(json!(self.year))),
            ("month", Some(json!(self.month))),
            ("day", Some(json!(self.day))),
            ("hour", Some(json!(self.hour))),
            ("minute", Some(json!(self.minute))),
            ("second", Some(json!(self.second))),
            ("millisecond", self.millisecond.map(|v| json!(v))),
            ("tzoffsetMinutes", self.tzoffset_minutes.map(js::number_value)),
            ("rawValue", self.raw_value.clone().map(Value::String)),
            ("zoneName", self.zone_name.clone().map(Value::String)),
            ("inferredZone", self.inferred_zone.map(Value::Bool)),
        ] {
            if let Some(value) = value {
                out.insert(key.into(), value);
            }
        }
        Value::Object(out)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExifTime {
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
    pub millisecond: Option<i64>,
    pub raw_value: String,
    pub zone: Option<String>,
    pub inferred_zone: bool,
}

impl ExifTime {
    /// `ExifTime.fromEXIF(text, defaultZone)`.
    pub fn from_exif(text: &str, default_zone: Option<&str>) -> Option<Self> {
        if text.trim().is_empty() {
            return None;
        }
        let parsed = parse_date_time(text, time_formats(&[""], default_zone))?;
        let zone = if parsed.unset_zone { None } else { zone::normalize_zone(&parsed.dt.zone).map(|z| z.name()) };
        let zone = zone.filter(|name| !name.trim().is_empty() && *name != Zone::UNSET.name());
        Some(Self {
            hour: parsed.dt.c.hour,
            minute: parsed.dt.c.minute,
            second: parsed.dt.c.second,
            millisecond: (!parsed.unset_milliseconds).then_some(parsed.dt.c.millisecond),
            raw_value: text.to_string(),
            zone,
            inferred_zone: parsed.inferred_zone,
        })
    }

    pub fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("_ctor".into(), json!("ExifTime"));
        out.insert("hour".into(), json!(self.hour));
        out.insert("minute".into(), json!(self.minute));
        out.insert("second".into(), json!(self.second));
        if let Some(ms) = self.millisecond {
            out.insert("millisecond".into(), json!(ms));
        }
        out.insert("rawValue".into(), json!(self.raw_value));
        if let Some(zone) = &self.zone {
            out.insert("zone".into(), json!(zone));
        }
        out.insert("inferredZone".into(), json!(self.inferred_zone));
        Value::Object(out)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExifDate {
    pub year: i64,
    pub month: Option<i64>,
    pub day: Option<i64>,
    pub raw_value: String,
}

static STRICT_EXIF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9]{1,4}:[0-9]{1,2}:[0-9]{1,2}|[0-9]{1,4}-[0-9]{1,2}-[0-9]{1,2}$").unwrap());
static YEAR_MONTH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9]{1,4}[:-][0-9]{1,2}$").unwrap());
static YEAR_ONLY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9]{1,4}$").unwrap());
static LOOSE_EXIF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\S+\s+\S+\s+\S+$").unwrap());

impl ExifDate {
    /// `ExifDate.from(text)`.
    pub fn from(text: &str) -> Option<Self> {
        let trimmed = text.trim();
        let patterns = |fmts: &[&str]| {
            if trimmed.is_empty() {
                return None;
            }
            fmts.iter().find_map(|fmt| luxon::from_format(trimmed, fmt, luxon::system_zone())).map(|dt| Self {
                year: dt.c.year,
                month: Some(dt.c.month),
                day: Some(dt.c.day),
                raw_value: trimmed.to_string(),
            })
        };
        if STRICT_EXIF.is_match(trimmed)
            && let Some(date) = patterns(&["y:MM:dd", "y-MM-dd", "y:M:d"])
        {
            return Some(date);
        }
        if YEAR_MONTH.is_match(trimmed)
            && let Some(dt) = ["y:MM", "y-MM", "y:M", "y-M"]
                .iter()
                .find_map(|fmt| luxon::from_format(trimmed, fmt, luxon::system_zone()))
        {
            return Some(Self { year: dt.c.year, month: Some(dt.c.month), day: None, raw_value: trimmed.to_string() });
        }
        if YEAR_ONLY.is_match(trimmed)
            && let Ok(year) = trimmed.parse::<i64>()
            && year > 0
            && year <= 9999
        {
            return Some(Self { year, month: None, day: None, raw_value: trimmed.to_string() });
        }
        // `fromISO` only sees strings `fromExifStrict` already tried, luxon rejects all of them.
        if LOOSE_EXIF.is_match(trimmed) {
            return patterns(&["MMM d y", "MMMM d y"]);
        }
        None
    }

    pub fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("_ctor".into(), json!("ExifDate"));
        out.insert("year".into(), json!(self.year));
        if let Some(month) = self.month {
            out.insert("month".into(), json!(month));
        }
        if let Some(day) = self.day {
            out.insert("day".into(), json!(day));
        }
        out.insert("rawValue".into(), json!(self.raw_value));
        Value::Object(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_exif_dates_with_zones() {
        let dt = ExifDateTime::from("2021:11:03 08:05:29+01:00", None).unwrap();
        assert_eq!((dt.hour, dt.zone.as_deref(), dt.inferred_zone), (8, Some("UTC+1"), Some(false)));
        let inferred = ExifDateTime::from("2021:11:03 08:05:29", Some("UTC+2")).unwrap();
        assert_eq!((inferred.zone.as_deref(), inferred.inferred_zone), (Some("UTC+2"), Some(true)));
        let zoneless = ExifDateTime::from("2021:11:03 08:05:29.5", None).unwrap();
        assert_eq!((zoneless.zone, zoneless.millisecond, zoneless.tzoffset_minutes), (None, Some(500), None));
        assert!(ExifDateTime::from("0000:00:00 00:00:00", None).is_none());
        assert!(ExifDateTime::from("2021:11:03", None).is_none());
        let date = ExifDate::from("2021:11:03").unwrap();
        assert_eq!((date.year, date.month, date.day), (2021, Some(11), Some(3)));
    }
}
