//! exiftool-vendored's `ReadTask`: the arguments `MetadataRepository.readTags` runs exiftool with
//! and the parsing of its json output into tags.

use imora_js as js;
use std::{path::Path, sync::LazyLock};

use indexmap::IndexMap;
use regex::Regex;
use serde_json::{Map, Value, json};

use super::{
    datetime::{ExifDate, ExifDateTime, ExifTime},
    gps::{self, Gps},
    zone::{self, TzSrc},
};

/// a parsed tag value.
#[derive(Clone, Debug)]
pub enum Tag {
    Value(Value),
    /// an array element exiftool-vendored parsed to `undefined`.
    Undefined,
    DateTime(ExifDateTime),
    Time(ExifTime),
    Date(ExifDate),
    Binary {
        bytes: i64,
        raw: String,
    },
    Bool(bool),
    Array(Vec<Tag>),
    Object(IndexMap<String, Tag>),
}

impl Tag {
    pub fn to_json(&self) -> Value {
        match self {
            Tag::Value(value) => value.clone(),
            Tag::Undefined => Value::Null,
            Tag::DateTime(dt) => dt.to_json(),
            Tag::Time(time) => time.to_json(),
            Tag::Date(date) => date.to_json(),
            Tag::Binary { bytes, raw } => json!({ "_ctor": "BinaryField", "bytes": bytes, "rawValue": raw }),
            Tag::Bool(b) => Value::Bool(*b),
            Tag::Array(items) => Value::Array(items.iter().map(Tag::to_json).collect()),
            Tag::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), v.to_json())).collect()),
        }
    }

    pub fn as_value(&self) -> Option<&Value> {
        match self {
            Tag::Value(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        self.as_value().and_then(Value::as_str)
    }

    pub fn as_f64(&self) -> Option<f64> {
        self.as_value().and_then(Value::as_f64)
    }

    pub fn get(&self, key: &str) -> Option<&Tag> {
        match self {
            Tag::Object(map) => map.get(key),
            _ => None,
        }
    }
}

/// what `exiftool.read(path)` resolves to.
#[derive(Clone, Debug, Default)]
pub struct Tags(pub IndexMap<String, Tag>);

impl Tags {
    pub fn get(&self, key: &str) -> Option<&Tag> {
        self.0.get(key)
    }

    pub fn remove(&mut self, key: &str) {
        self.0.shift_remove(key);
    }

    pub fn to_json(&self) -> Value {
        Value::Object(self.0.iter().map(|(k, v)| (k.clone(), v.to_json())).collect())
    }
}

/// the json exiftool printed for a file, parsed into tags like `ReadTask.parse`.
pub fn parse(source_file: &str, raw: &Map<String, Value>) -> Tags {
    Parser::new(raw).tags(source_file)
}

const PASSTHROUGH: [&str; 5] = ["ExifToolVersion", "DateStampMode", "Sharpness", "Firmware", "DateDisplayFormat"];
static MAYBE_DATE_OR_TIME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)when|date|time|subsec|creat|modif").unwrap());
static HAS_TIME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)subsec|time").unwrap());
static HAS_DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)date").unwrap());
static HAS_WHEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)when").unwrap());
static ONLY_ZEROS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^0+$").unwrap());
static BINARY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)Binary(?: data)? ([0-9]{1,10}) bytes").unwrap());
static VALID_SUFFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Valid$").unwrap());

fn nullish(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(s) => matches!(s.trim(), "undef" | "null" | "undefined"),
        _ => false,
    }
}

fn is_utc_tag_name(name: &str) -> bool {
    name.contains("UTC") || name.starts_with("GPS")
}

struct Parser<'a> {
    raw: &'a Map<String, Value>,
    gps: Gps,
    tz: Option<TzSrc>,
    default_to_utc: bool,
}

impl<'a> Parser<'a> {
    fn new(raw: &'a Map<String, Value>) -> Self {
        let gps = gps::parse(raw);
        let default_to_utc =
            raw.get("MIMEType").map(js::to_string).unwrap_or_else(|| "undefined".into()).starts_with("video/");
        let mut parser = Self { raw, gps, tz: None, default_to_utc };
        parser.tz = parser.extract_tz();
        parser
    }

    /// `#extractTzOffsetFromGps`.
    fn tz_from_gps(&self) -> Option<TzSrc> {
        let Gps::Valid(gps) = &self.gps else { return None };
        if let Some(zone) = self.raw.get("GeolocationTimeZone").and_then(Value::as_str).and_then(zone::normalize_str) {
            return Some(TzSrc { zone: zone.name(), src: "GeolocationTimeZone".into(), leftovers: None });
        }
        super::geo_tz(gps.latitude, gps.longitude).and_then(|name| zone::normalize_str(&name)).map(|zone| TzSrc {
            zone: zone.name(),
            src: "GPSLatitude/GPSLongitude".into(),
            leftovers: None,
        })
    }

    /// `#extractTzOffset`.
    fn extract_tz(&self) -> Option<TzSrc> {
        zone::from_tags(self.raw)
            .or_else(|| self.tz_from_gps())
            .or_else(|| zone::from_datestamps(self.raw))
            .or_else(|| {
                self.default_to_utc.then(|| TzSrc {
                    zone: "UTC".into(),
                    src: "defaultVideosToUTC".into(),
                    leftovers: None,
                })
            })
            .or_else(|| zone::from_utc_offset(self.raw))
            .or_else(|| zone::from_time_stamp(self.raw))
    }

    fn tz(&self) -> Option<&str> {
        self.tz.as_ref().map(|t| t.zone.as_str())
    }

    fn tags(&self, source_file: &str) -> Tags {
        let mut tags = IndexMap::new();
        tags.insert("SourceFile".to_string(), Tag::Value(json!(source_file)));
        tags.insert("errors".to_string(), Tag::Value(json!([])));
        if let Gps::Valid(gps) = &self.gps {
            tags.insert("GPSLatitude".into(), Tag::Value(js::number_value(gps.latitude)));
            tags.insert("GPSLongitude".into(), Tag::Value(js::number_value(gps.longitude)));
            tags.insert("GPSLatitudeRef".into(), Tag::Value(json!(gps.latitude_ref)));
            tags.insert("GPSLongitudeRef".into(), Tag::Value(json!(gps.longitude_ref)));
        }
        if let Some(tz) = &self.tz {
            tags.insert("zone".into(), Tag::Value(json!(tz.zone)));
            tags.insert("tz".into(), Tag::Value(json!(tz.zone)));
            tags.insert("tzSource".into(), Tag::Value(json!(tz.src)));
        }
        for (key, value) in self.raw {
            if tags.contains_key(key) {
                continue;
            }
            match self.parse_tag(key, value) {
                Some(tag) => {
                    tags.insert(key.clone(), tag);
                }
                None => {
                    tags.shift_remove(key);
                }
            }
        }
        Tags(tags)
    }

    /// `#parseTag`, `None` for `undefined`.
    fn parse_tag(&self, name: &str, value: &Value) -> Option<Tag> {
        if nullish(value) {
            return None;
        }
        if PASSTHROUGH.contains(&name) {
            return Some(Tag::Value(value.clone()));
        }
        if name.starts_with("GPS") || name.starts_with("Geolocation") {
            match &self.gps {
                Gps::Invalid => return None,
                Gps::Valid(gps) => {
                    let parsed = match name {
                        "GPSLatitude" => Some(js::number_value(gps.latitude)),
                        "GPSLongitude" => Some(js::number_value(gps.longitude)),
                        "GPSLatitudeRef" => Some(json!(gps.latitude_ref)),
                        "GPSLongitudeRef" => Some(json!(gps.longitude_ref)),
                        _ => None,
                    };
                    if let Some(parsed) = parsed {
                        return Some(Tag::Value(parsed));
                    }
                }
                Gps::Missing => {}
            }
        }
        match value {
            Value::Array(items) => Some(Tag::Array(
                items.iter().map(|item| self.parse_tag(name, item).unwrap_or(Tag::Undefined)).collect(),
            )),
            Value::Object(map) => Some(Tag::Object(
                map.iter()
                    .filter_map(|(k, v)| self.parse_tag(&format!("{name}.{k}"), v).map(|tag| (k.clone(), tag)))
                    .collect(),
            )),
            Value::String(s) => self.parse_string(name, s),
            _ => Some(Tag::Value(value.clone())),
        }
    }

    fn parse_string(&self, name: &str, s: &str) -> Option<Tag> {
        if let Some(caps) = BINARY.captures(s)
            && let Ok(bytes) = caps[1].parse::<i64>()
        {
            return Some(Tag::Binary { bytes, raw: s.to_string() });
        }
        if VALID_SUFFIX.is_match(name)
            && let Some(b) = zone::to_boolean(&Value::String(s.to_string()))
        {
            return Some(Tag::Bool(b));
        }
        if !MAYBE_DATE_OR_TIME.is_match(name) || ONLY_ZEROS.is_match(s) {
            return Some(Tag::Value(Value::String(s.to_string())));
        }
        let tz = if is_utc_tag_name(name) || self.default_to_utc { Some("UTC") } else { self.tz() };
        let (time, date, when) = (HAS_TIME.is_match(name), HAS_DATE.is_match(name), HAS_WHEN.is_match(name));
        let result = (time || date || when)
            .then(|| ExifDateTime::from(s, tz).map(Tag::DateTime))
            .flatten()
            .or_else(|| (time || when).then(|| ExifTime::from_exif(s, tz).map(Tag::Time)).flatten())
            .or_else(|| (date || when).then(|| ExifDate::from(s).map(Tag::Date)).flatten());
        match result {
            Some(Tag::DateTime(dt))
                if self.default_to_utc
                    && !is_utc_tag_name(name)
                    && dt.inferred_zone == Some(true)
                    && self.tz().is_some() =>
            {
                // videos read zoneless stamps as utc, then move them into the zone found elsewhere.
                dt.set_zone(self.tz().expect("checked"), None, None).map(Tag::DateTime)
            }
            Some(tag) => Some(tag),
            None => Some(Tag::Value(Value::String(s.to_string()))),
        }
    }
}

// running exiftool.

/// the read arguments of `MetadataRepository`, `-ee` alone for videos.
fn read_args(path: &Path, is_video: bool) -> Vec<String> {
    let mut args: Vec<String> = vec!["-json".into()];
    if is_video {
        args.push("-ee".into());
    } else {
        args.extend(
            [
                "-api",
                "largefilesupport=1",
                "--ICC_Profile:DeviceManufacturer",
                "--ICC_Profile:DeviceModelName",
                "--IFD1:Orientation",
                "--MWG:Orientation",
                "--IFD1:ImageWidth",
                "--IFD1:ImageHeight",
                "--Samsung:Rotation",
            ]
            .map(String::from),
        );
    }
    args.extend(
        [
            "-api",
            "struct=1",
            "-use",
            "MWG",
            "-api",
            "geolocation",
            "-api",
            "keepUTCTime",
            "-*Duration*#",
            "-GPSAltitude#",
            "-GPSLatitude#",
            "-GPSLongitude#",
            "-GPSPosition#",
            "-GeolocationPosition#",
            "-Orientation#",
            "-FocalLength#",
            "-FileSize#",
            "-Rotation#",
            "-all",
        ]
        .map(String::from),
    );
    args.push(path.to_string_lossy().into_owned());
    args.push("-ignoreMinorErrors".into());
    args
}

static VERSION_NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""ExifToolVersion"\s*:\s*([0-9]+(?:\.[0-9]+)?)"#).unwrap());

/// `metadataRepository.readTags(path)`: the file's tags, or none when exiftool fails.
pub async fn read_tags(path: &Path, is_video: bool) -> Tags {
    match read(path, is_video).await {
        Ok(tags) => tags,
        Err(error) => {
            tracing::warn!("Error reading exif data ({}): {error:#}", path.display());
            Tags::default()
        }
    }
}

async fn read(path: &Path, is_video: bool) -> anyhow::Result<Tags> {
    let source = std::path::absolute(path)?;
    let output = crate::exiftool::stay_open(&read_args(&source, is_video)).await?;
    let stdout = String::from_utf8_lossy(&output);
    let fixed = VERSION_NUMBER.replace(&stdout, r#""ExifToolVersion":"$1""#);
    let parsed: Value = serde_json::from_str(&fixed)?;
    let Some(Value::Object(raw)) = parsed.as_array().and_then(|a| a.first()) else {
        anyhow::bail!("exiftool printed no tags");
    };
    Ok(parse(&source.to_string_lossy(), raw))
}

#[cfg(test)]
mod pool_tests {
    use super::*;

    /// what exiftool printed, without `FileAccessDate`: reading a file moves its access time.
    fn stable(out: &[u8]) -> Vec<String> {
        String::from_utf8_lossy(out).lines().filter(|l| !l.contains("\"FileAccessDate\"")).map(str::to_owned).collect()
    }

    fn files(dir: &Path, into: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                files(&path, into)
            } else if into.len() < 40 {
                into.push(path)
            }
        }
    }

    /// the pooled exiftool prints what a fresh one does, for photos, a video, a text file and a
    /// missing file, read as images and as videos.
    #[tokio::test(flavor = "multi_thread")]
    async fn stay_open_matches_one_shot() {
        if std::process::Command::new(crate::exiftool::exiftool_path()).arg("-ver").output().is_err() {
            return;
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut list: Vec<std::path::PathBuf> =
            ["bench/fixtures/cache/photo.jpg", "web/public/logo.svg", "README.md", "missing.jpg"]
                .iter()
                .map(|f| root.join(f))
                .collect();
        files(&root.join(".dev/media"), &mut list);
        for file in list {
            for is_video in [false, true] {
                let args = read_args(&file, is_video);
                let fresh =
                    tokio::process::Command::new(crate::exiftool::exiftool_path()).args(&args).output().await.unwrap();
                let pooled = crate::exiftool::stay_open(&args).await.unwrap();
                let (fresh, pooled) = (stable(&fresh.stdout), stable(&pooled));
                if let Some(i) = (0..fresh.len().max(pooled.len())).find(|&i| fresh.get(i) != pooled.get(i)) {
                    panic!("{} line {i}: {:?} != {:?}", file.display(), pooled.get(i), fresh.get(i));
                }
            }
        }
    }
}
