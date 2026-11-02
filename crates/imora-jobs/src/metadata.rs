//! gallery's `MetadataService.handleMetadataExtraction` and what it does along the way: dates and
//! zones, reverse geocoding, video streams, tags, live photos, motion photos and imported faces.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sha1::{Digest, Sha1};

use super::{JobItem, db, worker::JobStatus};
use imora_core::{db::raw::Sql, state::AppState};
use imora_js as js;
use imora_js::luxon::{DateTime, Zone};
use imora_media as media;
use imora_media::{
    exif::{
        datetime::ExifDateTime,
        read::{self, Tag, Tags},
    },
    probe,
};

// values the way node-postgres sends javascript values.

/// node-postgres `prepareValue`, `None` for null.
fn pg(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(js::number_to_string(n.as_f64().unwrap_or(f64::NAN))),
        Value::Bool(b) => Some(b.to_string()),
        Value::Array(items) => Some(pg_array(items)),
        Value::Object(_) => Some(value.to_string()),
    }
}

/// node-postgres `arrayString`.
fn pg_array(items: &[Value]) -> String {
    let parts: Vec<String> = items
        .iter()
        .map(|item| match item {
            Value::Null => "NULL".into(),
            Value::Array(inner) => pg_array(inner),
            other => {
                let text = pg(other).unwrap_or_default();
                format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
            }
        })
        .collect();
    format!("{{{}}}", parts.join(","))
}

/// a statement whose parameters are text cast in sql, nulls written inline.
#[derive(Default)]
struct Query(Sql);

impl Query {
    fn bind(&mut self, value: Option<String>, cast: &str) -> String {
        match value {
            Some(value) => format!("{}::{cast}", self.0.param(value)),
            None => "null".into(),
        }
    }

    fn value(&mut self, value: &Value, cast: &str) -> String {
        self.bind(pg(value), cast)
    }

    fn text(&mut self, value: &str) -> String {
        self.bind(Some(value.to_string()), "text")
    }

    fn uuid(&mut self, value: &str) -> String {
        self.bind(Some(value.to_string()), "uuid")
    }

    async fn execute(mut self, state: &AppState, statement: &str) -> anyhow::Result<()> {
        self.0.push(statement);
        self.0.try_execute(&mut state.db()).await.map_err(|e| anyhow::anyhow!(e))?;
        Ok(())
    }
}

fn iso(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms).map(js::iso).unwrap_or_default()
}

fn timestamp_ms(value: &Value) -> Option<i64> {
    value.as_str()?.parse::<jiff::Timestamp>().ok().map(|t| t.as_millisecond())
}

// file stats like node's `fs.stat`.

struct Stats {
    size: u64,
    /// `mtimeMs`, fractional.
    mtime_ms: f64,
    /// `birthtimeMs`, 0 where the filesystem has none.
    birthtime_ms: f64,
}

impl Stats {
    /// `stats.mtime`, rounded to the millisecond like node.
    fn mtime(&self) -> i64 {
        js::round(self.mtime_ms) as i64
    }
}

fn millis(time: std::io::Result<std::time::SystemTime>) -> f64 {
    match time.map(|t| t.duration_since(std::time::UNIX_EPOCH)) {
        Ok(Ok(d)) => d.as_secs() as f64 * 1e3 + f64::from(d.subsec_nanos()) / 1e6,
        Ok(Err(before)) => -(before.duration().as_secs_f64() * 1e3),
        Err(_) => 0.0,
    }
}

fn stat(path: &Path) -> anyhow::Result<Stats> {
    let metadata = std::fs::metadata(path)?;
    Ok(Stats { size: metadata.len(), mtime_ms: millis(metadata.modified()), birthtime_ms: millis(metadata.created()) })
}

// javascript semantics over tag values.

fn get(tags: &Tags, key: &str) -> Option<Value> {
    tags.get(key).map(Tag::to_json)
}

fn truthy(value: &Option<Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `a ?? b ?? c`.
fn coalesce(values: impl IntoIterator<Item = Option<Value>>) -> Option<Value> {
    values.into_iter().find(|v| !matches!(v, None | Some(Value::Null))).flatten()
}

/// javascript `Number(value)`.
fn js_number(value: &Option<Value>) -> f64 {
    match value {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::Object(_)) => f64::NAN,
        Some(other) => {
            let text = js::to_string(other);
            let trimmed = text.trim();
            if trimmed.is_empty() { 0.0 } else { trimmed.parse().unwrap_or(f64::NAN) }
        }
    }
}

/// `validate`: the first of a list, strings and out of range numbers dropped.
fn validate(value: Option<Value>) -> Option<Value> {
    let value = match value {
        Some(Value::Array(items)) => items.into_iter().next(),
        other => other,
    };
    match value {
        None | Some(Value::Null) | Some(Value::String(_)) => None,
        Some(Value::Number(n)) => {
            let f = n.as_f64().unwrap_or(f64::NAN);
            (f.is_finite() && (-2_147_483_648.0..=2_147_483_647.0).contains(&f)).then_some(Value::Number(n))
        }
        other => other,
    }
}

fn number(value: f64) -> Value {
    js::number_value(value)
}

// reading the tags.

/// `EXIF_DATE_TAGS`.
const EXIF_DATE_TAGS: [&str; 11] = [
    "SubSecDateTimeOriginal",
    "SubSecCreateDate",
    "DateTimeOriginal",
    "CreationDate",
    "CreateDate",
    "MediaCreateDate",
    "DateTimeCreated",
    "GPSDateTime",
    "DateTimeUTC",
    "SonyDateTime2",
    "SourceImageCreateTime",
];

/// `firstDateTime`.
fn first_date_time(tags: &Tags) -> Option<ExifDateTime> {
    EXIF_DATE_TAGS.iter().find_map(|tag| match tags.get(tag)? {
        Tag::DateTime(dt) => Some(dt.clone()),
        Tag::Value(Value::String(s)) => ExifDateTime::from_exif(s, None),
        _ => None,
    })
}

struct VideoResult {
    tags: Vec<(&'static str, Value)>,
    info: probe::VideoInfo,
    packets: Option<probe::Packets>,
}

/// `getVideoTags`.
async fn video_tags(original: &Path) -> anyhow::Result<VideoResult> {
    let info = probe::probe(original).await?;
    let packets = match info.video_streams.first() {
        Some(video) if video.time_base.is_some() => probe::probe_packets(original, video.index).await?,
        _ => None,
    };
    let mut tags = Vec::new();
    if let Some(video) = info.video_streams.first() {
        if video.width != 0 {
            tags.push(("ImageWidth", json!(video.width)));
        }
        if video.height != 0 {
            tags.push(("ImageHeight", json!(video.height)));
        }
        let orientation = match video.rotation {
            -90 => Some(6),
            0 => Some(1),
            90 => Some(8),
            180 => Some(3),
            _ => None,
        };
        if let Some(orientation) = orientation {
            tags.push(("Orientation", json!(orientation)));
        }
    }
    if info.format.duration != 0.0 && !info.format.duration.is_nan() {
        tags.push(("Duration", number(info.format.duration)));
    }
    Ok(VideoResult { tags, info, packets })
}

/// `getExifTags`: file, sidecar and probe tags merged, sidecar dates winning.
async fn exif_tags(
    asset: &Value,
    original: &Path,
    sidecar: Option<&Path>,
) -> anyhow::Result<(Tags, Option<VideoResult>)> {
    let original_path = asset["originalPath"].as_str().unwrap_or_default();
    let should_probe = asset["type"] == "VIDEO" || original_path.to_lowercase().ends_with(".gif");
    let mut media_tags = read::read_tags(original, media::is_video(&original.to_string_lossy())).await;
    let mut sidecar_tags = match sidecar {
        Some(path) => Some(read::read_tags(path, media::is_video(&path.to_string_lossy())).await),
        None => None,
    };
    let video = if should_probe { Some(video_tags(original).await?) } else { None };

    if let Some(sidecar_tags) = &sidecar_tags
        && first_date_time(sidecar_tags).is_some()
    {
        for tag in EXIF_DATE_TAGS {
            media_tags.remove(tag);
        }
        for tag in ["zone", "tz", "tzSource", "zoneSource"] {
            media_tags.remove(tag);
        }
    }
    if video.is_some() || !media::is_possibly_animated_image(original_path) {
        media_tags.remove("Duration");
    }
    if let Some(sidecar_tags) = &mut sidecar_tags {
        sidecar_tags.remove("Duration");
    }
    if media::is_heif_image(original_path) {
        // `getHeifOrientation`, from the irot rotation.
        let orientation = match media_tags.get("Rotation").and_then(Tag::as_f64) {
            Some(0.0) => Some(1),
            Some(1.0) => Some(8),
            Some(2.0) => Some(3),
            Some(3.0) => Some(6),
            _ => None,
        };
        match orientation {
            Some(orientation) => {
                media_tags.0.insert("Orientation".into(), Tag::Value(json!(orientation)));
            }
            None => media_tags.remove("Orientation"),
        }
    }

    let mut tags = media_tags;
    if let Some(video) = &video {
        for (key, value) in &video.tags {
            tags.0.insert((*key).to_string(), Tag::Value(value.clone()));
        }
    }
    if let Some(sidecar_tags) = sidecar_tags {
        for (key, value) in sidecar_tags.0 {
            tags.0.insert(key, value);
        }
    }
    Ok((tags, video))
}

// dates.

struct Dates {
    time_zone: Option<String>,
    date_time_original: i64,
    local_date_time: i64,
}

/// `deriveTimeZoneFromUploadedInstant`: the offset an upload's instant implies for a zoneless time.
fn derive_zone(local_as_utc: &DateTime, file_created_at: i64) -> Option<f64> {
    let offset = (local_as_utc.ts - file_created_at) as f64 / 60_000.0;
    let snapped = js::round(offset / 15.0) * 15.0;
    if snapped == 0.0 || snapped.abs() > 14.0 * 60.0 || (offset - snapped).abs() > 2.0 {
        return None;
    }
    Some(snapped)
}

/// gallery's `getServerTimeZone`: the zone the server runs in, `None` when it is utc under any alias.
fn server_time_zone() -> Option<String> {
    const UTC: [&str; 19] = [
        "utc",
        "etc/utc",
        "etc/uct",
        "uct",
        "etc/universal",
        "universal",
        "etc/zulu",
        "zulu",
        "gmt",
        "etc/gmt",
        "etc/gmt0",
        "etc/gmt+0",
        "etc/gmt-0",
        "gmt0",
        "gmt+0",
        "gmt-0",
        "etc/greenwich",
        "greenwich",
        "etc/unknown",
    ];
    let tz = jiff::tz::TimeZone::system();
    let name = tz.iana_name()?;
    (!UTC.contains(&name.to_lowercase().as_str())).then(|| name.to_string())
}

/// gallery's `resolveAssumedUtcVideoZone`: exiftool reads a zoneless quicktime stamp as utc, so the
/// zone is the server's unless the stamp says utc itself.
fn assumed_utc_video_zone(tags: &Tags, raw: Option<&str>, time_zone: Option<String>) -> Option<String> {
    let source = tags.get("zoneSource").or_else(|| tags.get("tzSource")).and_then(Tag::as_str);
    let explicit_utc = raw.is_some_and(|raw| raw.ends_with('Z') || raw.ends_with("+00:00"));
    match server_time_zone() {
        Some(server) if source == Some("defaultVideosToUTC") && !explicit_utc => Some(server),
        _ => time_zone,
    }
}

/// `getDates`.
fn dates(file_created_at: i64, tags: &Tags, stats: &Stats) -> Dates {
    let first = first_date_time(tags);
    let mut time_zone = tags.get("zone").and_then(Tag::as_str).map(str::to_string);
    if time_zone.is_none()
        && first
            .as_ref()
            .and_then(|dt| dt.raw_value.as_deref())
            .is_some_and(|raw| raw.ends_with('Z') || raw.ends_with("+00:00"))
    {
        time_zone = Some("UTC+0".into());
    }
    time_zone = assumed_utc_video_zone(tags, first.as_ref().and_then(|dt| dt.raw_value.as_deref()), time_zone);

    let mut original = first.as_ref().and_then(|dt| dt.to_date_time(None));
    if let (Some(dt), Some(edt)) = (&original, &first)
        && !edt.has_zone()
    {
        let mut utc = dt.set_zone(Zone::UTC, true);
        if time_zone.is_none()
            && let Some(minutes) = derive_zone(&utc, file_created_at)
        {
            let zone = Zone::Fixed(minutes);
            time_zone = Some(zone.name());
            utc = utc.set_zone(zone, true);
        }
        original = Some(utc);
    }
    let original = original.and_then(|dt| dt.set_zone_named(time_zone.as_deref().unwrap_or("UTC"), false));
    let local = original.as_ref().map(|dt| dt.set_zone(Zone::UTC, true));

    match (original, local) {
        (Some(original), Some(local)) => {
            Dates { time_zone, date_time_original: original.ts, local_date_time: local.ts }
        }
        _ => {
            let file_time =
                if stats.birthtime_ms != 0.0 { stats.mtime_ms.min(stats.birthtime_ms) } else { stats.mtime() as f64 };
            let earliest = (file_created_at as f64).min(file_time).trunc() as i64;
            // gallery's `resolveDatelessFileDates`: the file's own zone, else the server's.
            let time_zone = time_zone.or_else(server_time_zone);
            let original = DateTime::from_millis(earliest, Zone::UTC)
                .set_zone_named(time_zone.as_deref().unwrap_or("UTC"), false)
                .unwrap_or_else(|| DateTime::from_millis(earliest, Zone::UTC));
            let local = original.set_zone(Zone::UTC, true);
            Dates { time_zone, date_time_original: original.ts, local_date_time: local.ts }
        }
    }
}

// the exif row.

/// `getImageDimensions`: raw formats keep their size in `ImageSize`.
fn image_dimensions(tags: &Tags) -> (Option<Value>, Option<Value>) {
    if let Some(size) = get(tags, "ImageSize").filter(|v| !v.is_null()) {
        let parts: Vec<Option<i64>> = js::to_string(&size)
            .split('x')
            .map(|dim| {
                let digits: String = dim.trim_start().chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect();
                digits.parse::<i64>().ok().filter(|n| *n != 0)
            })
            .collect();
        if let (Some(Some(w)), Some(Some(h))) = (parts.first(), parts.get(1)) {
            return (Some(json!(w)), Some(json!(h)));
        }
    }
    (get(tags, "ImageWidth"), get(tags, "ImageHeight"))
}

/// `getBitsPerSample`.
fn bits_per_sample(tags: &Tags) -> Option<f64> {
    let found = ["BitsPerSample", "ComponentBitDepth", "ImagePixelDepth", "BitDepth", "ColorBitDepth"]
        .iter()
        .find_map(|tag| match get(tags, tag)? {
            Value::String(s) => {
                let text = s.trim_start();
                let (sign, rest) = match text.strip_prefix('-') {
                    Some(rest) => (-1.0, rest),
                    None => (1.0, text.strip_prefix('+').unwrap_or(text)),
                };
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                digits.parse::<f64>().ok().map(|n| sign * n)
            }
            Value::Number(n) => n.as_f64().filter(|f| !f.is_nan()),
            _ => None,
        })?;
    Some(if found >= 24.0 && found % 3.0 == 0.0 { found / 3.0 } else { found })
}

/// `getLensModel`.
fn lens_model(tags: &Tags) -> Option<String> {
    let value = coalesce(["LensID", "LensType", "LensSpec", "LensModel"].map(|t| get(tags, t)));
    let lens = value.map(|v| js::to_string(&v)).unwrap_or_default().trim().to_string();
    if lens == "----" || lens.starts_with("Unknown") || lens.is_empty() {
        return None;
    }
    Some(lens)
}

/// `getTagList`: `TagsList`, else hierarchical subjects and keywords.
fn tag_list(tags: &Tags) -> Vec<String> {
    if let Some(Value::Array(list)) = get(tags, "TagsList") {
        return list.iter().map(js::to_string).collect();
    }
    if let Some(list) = get(tags, "TagsList") {
        // a single value javascript would fail to map over.
        return vec![js::to_string(&list)];
    }
    let hierarchical: Vec<String> = match get(tags, "HierarchicalSubject") {
        Some(Value::Array(items)) => items
            .iter()
            .map(|tag| match tag {
                Value::Number(_) => js::to_string(tag),
                other => js::to_string(other).split('|').map(|t| t.replace('/', "|")).collect::<Vec<_>>().join("/"),
            })
            .collect(),
        _ => Vec::new(),
    };
    let keywords: Vec<String> = match get(tags, "Keywords") {
        Some(Value::Array(items)) => items.iter().map(js::to_string).collect(),
        Some(value) => vec![js::to_string(&value)],
        None => Vec::new(),
    };
    let mut seen = std::collections::HashSet::new();
    hierarchical.into_iter().chain(keywords).filter(|t| seen.insert(t.clone())).collect()
}

/// `getDuration`, in milliseconds.
fn duration(tags: &Tags) -> anyhow::Result<Option<i64>> {
    let seconds = match get(tags, "Duration") {
        Some(Value::Number(n)) => n.as_f64(),
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => parse_duration(&s),
        Some(_) => anyhow::bail!("duration.match is not a function"),
    };
    Ok(seconds.filter(|s| s.is_finite()).map(|s| js::round(s * 1000.0) as i64))
}

/// `parseDurationToSeconds`, `h:mm:ss[.fff]`.
fn parse_duration(text: &str) -> Option<f64> {
    static DURATION: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^([0-9]+):([0-9]{2}):([0-9]{2})(?:\.([0-9]+))?$").unwrap());
    let caps = DURATION.captures(text)?;
    let total =
        caps[1].parse::<f64>().ok()? * 3600.0 + caps[2].parse::<f64>().ok()? * 60.0 + caps[3].parse::<f64>().ok()?;
    Some(match caps.get(4) {
        Some(fraction) => total + format!("0.{}", fraction.as_str()).parse::<f64>().ok()?,
        None => total,
    })
}

fn is_sidewards(orientation: f64) -> bool {
    [5.0, 6.0, 7.0, 8.0].contains(&orientation)
}

// the job.

/// `getForMetadataExtraction`.
async fn asset_for_extraction(state: &AppState, id: &str) -> anyhow::Result<Option<Value>> {
    let sql = r#"select "asset"."id", "asset"."checksum", "asset"."checksumAlgorithm", "asset"."fileCreatedAt", "asset"."fileModifiedAt", "asset"."isExternal", "asset"."visibility", "asset"."libraryId", "asset"."livePhotoVideoId", "asset"."localDateTime", "asset"."originalFileName", "asset"."originalPath", "asset"."ownerId", "asset"."type", "asset"."width", "asset"."height", "asset"."isEdited", (select coalesce(json_agg(agg), '[]') from (select "asset_face".* from "asset_face" where "asset_face"."assetId" = "asset"."id" and "asset_face"."deletedAt" is null and "asset_face"."isVisible" = true) as agg) as "faces", (select coalesce(json_agg(agg), '[]') from (select "asset_file"."id", "asset_file"."path", "asset_file"."type", "asset_file"."isEdited" from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" = 'sidecar') as agg) as "files", "user"."clusterGroupId" from "asset" inner join "user" on "user"."id" = "asset"."ownerId" where "asset"."id" = $1::uuid"#;
    Ok(db::rows(state, sql, vec![id.to_owned()]).await?.into_iter().next())
}

/// `AssetExtractMetadataQueueAll`.
pub async fn queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let force = data.get("force").and_then(Value::as_bool) == Some(true);
    let sql = if force {
        r#"select "asset"."id" from "asset" where "asset"."deletedAt" is null"#
    } else {
        r#"select "asset"."id" from "asset" left join "asset_job_status" on "asset_job_status"."assetId" = "asset"."id" where ("asset_job_status"."metadataExtractedAt" is null or "asset_job_status"."assetId" is null) and "asset"."deletedAt" is null"#
    };
    let rows = db::rows(&state, sql, vec![]).await?;
    for batch in rows.chunks(1000) {
        let jobs = batch.iter().map(|row| JobItem::new("AssetExtractMetadata", json!({ "id": row["id"] }))).collect();
        state.jobs.queue_all(jobs).await?;
    }
    Ok(JobStatus::Success)
}

/// `AssetExtractMetadata`.
pub async fn extract(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let id = data["id"].as_str().unwrap_or_default().to_owned();
    let source = data.get("source").and_then(Value::as_str).map(str::to_string);
    extract_asset(&state, &id, source.as_deref()).await?;
    Ok(JobStatus::None)
}

fn extract_asset<'a>(
    state: &'a AppState,
    id: &'a str,
    source: Option<&'a str>,
) -> futures_util::future::BoxFuture<'a, anyhow::Result<()>> {
    Box::pin(async move {
        let config = db::config(state).await?;
        let Some(asset) = asset_for_extraction(state, id).await? else {
            return Ok(());
        };
        let original = PathBuf::from(asset["originalPath"].as_str().unwrap_or_default());
        if !original.is_absolute() {
            anyhow::bail!("assets outside the media folder are not supported: {}", original.display());
        }
        let sidecar = asset["files"]
            .as_array()
            .and_then(|files| files.first())
            .and_then(|f| f["path"].as_str())
            .map(PathBuf::from);

        let (tags, video) = exif_tags(&asset, &original, sidecar.as_deref()).await?;
        let stats = stat(&original)?;
        let file_created_at = timestamp_ms(&asset["fileCreatedAt"]).unwrap_or(0);
        let dates = dates(file_created_at, &tags, &stats);
        let (width, height) = image_dimensions(&tags);

        let (mut country, mut state_name, mut city) = (None, None, None);
        let (mut latitude, mut longitude) = (None, None);
        let (lat, lon) = (js_number(&get(&tags, "GPSLatitude")), js_number(&get(&tags, "GPSLongitude")));
        if !lat.is_nan() && !lon.is_nan() && (lat != 0.0 || lon != 0.0) {
            latitude = Some(lat);
            longitude = Some(lon);
            if config.pointer("/reverseGeocoding/enabled").and_then(Value::as_bool) == Some(true) {
                let [c, s, ci] = imora_assets::reverse_geocode(&mut state.db(), lat, lon)
                    .await
                    .map_err(|e| anyhow::anyhow!("{e:?}"))?;
                (country, state_name, city) = (c, s, ci);
            }
        }

        let list = tag_list(&tags);
        let orientation = get(&tags, "Orientation");
        let rating = get(&tags, "Rating");
        let rating = if rating.as_ref().and_then(Value::as_f64) == Some(0.0) {
            None
        } else {
            validate(rating)
                .and_then(|v| v.as_f64())
                .filter(|r| (1.0..=5.0).contains(r))
                .map(|r| json!(js::round(r) as i64))
        };
        let description = {
            let value = get(&tags, "ImageDescription");
            let value = if truthy(&value) { value } else { get(&tags, "Description") };
            if truthy(&value) { js::to_string(&value.expect("truthy")).trim().to_string() } else { String::new() }
        };
        let live_photo_cid = {
            let content = get(&tags, "ContentIdentifier");
            if truthy(&content) { content } else { get(&tags, "MediaGroupUUID") }
        }
        .filter(|v| !v.is_null());
        let video_stream = video.as_ref().and_then(|v| v.info.video_streams.first());
        let fps = match video_stream.and_then(|v| v.frame_rate) {
            Some(rate) => Some(number(rate)),
            None => validate(Some(number(js_number(&get(&tags, "VideoFrameRate"))))),
        };
        // samsung videos only name the model, in `SamsungModel` or `Author`.
        let make = coalesce([
            get(&tags, "Make"),
            tags.get("Device").and_then(|d| d.get("Manufacturer")).map(Tag::to_json),
            get(&tags, "AndroidMake"),
            get(&tags, "DeviceManufacturer"),
            truthy(&get(&tags, "SamsungModel")).then(|| json!("Samsung")),
        ]);
        let model = coalesce([
            get(&tags, "Model"),
            tags.get("Device").and_then(|d| d.get("ModelName")).map(Tag::to_json),
            get(&tags, "AndroidModel"),
            get(&tags, "DeviceModelName"),
            get(&tags, "Author"),
        ]);
        let projection =
            get(&tags, "ProjectionType").filter(|v| truthy(&Some(v.clone()))).map(|v| js::to_string(&v).to_uppercase());
        let colorspace = get(&tags, "ColorSpace").map(|v| js::to_string(&v));
        let profile = get(&tags, "ProfileDescription").filter(|v| truthy(&Some(v.clone())));
        let auto_stack = coalesce(["BurstID", "BurstUUID", "CameraBurstID", "MediaUniqueID"].map(|t| get(&tags, t)));

        // `upsertExif`, with the stream rows of videos.
        let mut q = Query::default();
        let exif_columns: Vec<(&str, String)> = vec![
            ("assetId", q.uuid(id)),
            ("dateTimeOriginal", q.bind(Some(iso(dates.date_time_original)), "timestamptz")),
            ("modifyDate", q.bind(Some(iso(stats.mtime())), "timestamptz")),
            ("timeZone", q.bind(dates.time_zone.clone(), "text")),
            ("latitude", q.bind(latitude.map(js::number_to_string), "float8")),
            ("longitude", q.bind(longitude.map(js::number_to_string), "float8")),
            ("country", q.bind(country, "text")),
            ("state", q.bind(state_name, "text")),
            ("city", q.bind(city, "text")),
            ("fileSizeInByte", q.bind(Some(stats.size.to_string()), "int8")),
            ("exifImageHeight", q.value(&validate(height.clone()).unwrap_or(Value::Null), "int4")),
            ("exifImageWidth", q.value(&validate(width.clone()).unwrap_or(Value::Null), "int4")),
            ("orientation", q.bind(validate(orientation.clone()).map(|v| js::to_string(&v)), "text")),
            ("projectionType", q.bind(projection, "text")),
            ("bitsPerSample", q.bind(bits_per_sample(&tags).map(js::number_to_string), "int4")),
            ("colorspace", q.bind(colorspace, "text")),
            ("make", q.value(&make.unwrap_or(Value::Null), "text")),
            ("model", q.value(&model.unwrap_or(Value::Null), "text")),
            ("fps", q.value(&fps.unwrap_or(Value::Null), "float8")),
            (
                "iso",
                q.value(
                    &validate(coalesce([
                        get(&tags, "RecommendedExposureIndex"),
                        get(&tags, "StandardOutputSensitivity"),
                        get(&tags, "ISO"),
                    ]))
                    .unwrap_or(Value::Null),
                    "int4",
                ),
            ),
            ("exposureTime", q.value(&get(&tags, "ExposureTime").unwrap_or(Value::Null), "text")),
            ("lensModel", q.bind(lens_model(&tags), "text")),
            ("fNumber", q.value(&validate(get(&tags, "FNumber")).unwrap_or(Value::Null), "float8")),
            ("focalLength", q.value(&validate(get(&tags, "FocalLength")).unwrap_or(Value::Null), "float8")),
            ("description", q.text(&description)),
            ("profileDescription", q.value(&profile.unwrap_or(Value::Null), "text")),
            ("rating", q.value(&rating.unwrap_or(Value::Null), "int4")),
            ("livePhotoCID", q.value(&live_photo_cid.clone().unwrap_or(Value::Null), "text")),
            ("autoStackId", q.value(&auto_stack.unwrap_or(Value::Null), "text")),
            (
                "tags",
                q.bind(
                    (!list.is_empty()).then(|| pg_array(&list.iter().map(|t| json!(t)).collect::<Vec<_>>())),
                    "varchar[]",
                ),
            ),
        ];

        let mut ctes = Vec::new();
        if let Some(video) = &video {
            let format = &video.info.format;
            if format.format_name.is_some()
                && let Some(audio) = video.info.audio_streams.first()
                && let Some(codec) = &audio.codec_name
            {
                let values = [
                    q.uuid(id),
                    q.bind(Some(audio.bitrate.to_string()), "int4"),
                    q.bind(Some(audio.index.to_string()), "int2"),
                    q.bind(audio.profile.map(|p| p.to_string()), "int2"),
                    q.text(codec),
                ];
                ctes.push(format!(
                    r#""audio" as (insert into "asset_audio" ("assetId", "bitrate", "index", "profile", "codecName") values ({}) on conflict ("assetId") do update set "bitrate" = "excluded"."bitrate", "index" = "excluded"."index", "profile" = "excluded"."profile", "codecName" = "excluded"."codecName")"#,
                    values.join(", ")
                ));
            }
            if let (Some(format_name), Some(format_long), Some(stream)) =
                (&format.format_name, &format.format_long_name, video.info.video_streams.first())
                && !format_name.is_empty()
                && !format_long.is_empty()
                && let (Some(codec), Some(time_base)) = (&stream.codec_name, stream.time_base)
                && !codec.is_empty()
            {
                let int = |q: &mut Query, v: Option<i64>, cast: &str| q.bind(v.map(|v| v.to_string()), cast);
                let values = [
                    q.uuid(id),
                    int(&mut q, Some(stream.bitrate), "int4"),
                    int(&mut q, Some(stream.frame_count), "int4"),
                    q.bind(Some(js::number_to_string(time_base)), "int4"),
                    int(&mut q, Some(stream.index), "int2"),
                    int(&mut q, stream.profile, "int2"),
                    int(&mut q, stream.level, "int2"),
                    int(&mut q, Some(stream.color_primaries), "int2"),
                    int(&mut q, Some(stream.color_transfer), "int2"),
                    int(&mut q, Some(stream.color_matrix), "int2"),
                    int(&mut q, stream.dv_profile, "int2"),
                    int(&mut q, stream.dv_level, "int2"),
                    int(&mut q, stream.dv_bl_signal_compatibility_id, "int2"),
                    q.text(codec),
                    q.text(format_name),
                    q.text(format_long),
                    q.text(&stream.pixel_format),
                ];
                ctes.push(format!(
                    r#""video" as (insert into "asset_video" ("assetId", "bitrate", "frameCount", "timeBase", "index", "profile", "level", "colorPrimaries", "colorTransfer", "colorMatrix", "dvProfile", "dvLevel", "dvBlSignalCompatibilityId", "codecName", "formatName", "formatLongName", "pixelFormat") values ({}) on conflict ("assetId") do update set "bitrate" = "excluded"."bitrate", "frameCount" = "excluded"."frameCount", "timeBase" = "excluded"."timeBase", "index" = "excluded"."index", "profile" = "excluded"."profile", "level" = "excluded"."level", "colorPrimaries" = "excluded"."colorPrimaries", "colorTransfer" = "excluded"."colorTransfer", "colorMatrix" = "excluded"."colorMatrix", "dvProfile" = "excluded"."dvProfile", "dvLevel" = "excluded"."dvLevel", "dvBlSignalCompatibilityId" = "excluded"."dvBlSignalCompatibilityId", "codecName" = "excluded"."codecName", "formatName" = "excluded"."formatName", "formatLongName" = "excluded"."formatLongName", "pixelFormat" = "excluded"."pixelFormat")"#,
                    values.join(", ")
                ));
            }
            if let Some(packets) = &video.packets
                && !packets.keyframe_pts.is_empty()
            {
                let array = |list: &[i64]| pg_array(&list.iter().map(|v| json!(v)).collect::<Vec<_>>());
                let values = [
                    q.uuid(id),
                    q.bind(Some(packets.total_duration.to_string()), "int4"),
                    q.bind(Some(packets.packet_count.to_string()), "int4"),
                    q.bind(Some(packets.output_frames.to_string()), "int4"),
                    q.bind(Some(array(&packets.keyframe_pts)), "int4[]"),
                    q.bind(Some(array(&packets.keyframe_acc_duration)), "int4[]"),
                    q.bind(Some(array(&packets.keyframe_own_duration)), "int4[]"),
                ];
                ctes.push(format!(
                    r#""keyframe" as (insert into "asset_keyframe" ("assetId", "totalDuration", "packetCount", "outputFrames", "pts", "accDuration", "ownDuration") values ({}) on conflict ("assetId") do update set "pts" = "excluded"."pts", "accDuration" = "excluded"."accDuration", "ownDuration" = "excluded"."ownDuration", "totalDuration" = "excluded"."totalDuration", "packetCount" = "excluded"."packetCount", "outputFrames" = "excluded"."outputFrames")"#,
                    values.join(", ")
                ));
            }
        }
        // locked properties keep their value, `lockedPropertiesBehavior: 'skip'`.
        let locked = [
            "description",
            "exifImageWidth",
            "exifImageHeight",
            "fileSizeInByte",
            "orientation",
            "dateTimeOriginal",
            "modifyDate",
            "timeZone",
            "latitude",
            "longitude",
            "projectionType",
            "city",
            "livePhotoCID",
            "autoStackId",
            "state",
            "country",
            "make",
            "model",
            "lensModel",
            "fNumber",
            "focalLength",
            "iso",
            "exposureTime",
            "profileDescription",
            "colorspace",
            "bitsPerSample",
            "rating",
            "fps",
            "tags",
        ];
        let updates: Vec<String> = locked
            .iter()
            .map(|col| {
                let name = q.text(col);
                format!(
                    r#""{col}" = case when {name} = any("asset_exif"."lockedProperties") then "asset_exif"."{col}" else "excluded"."{col}" end"#
                )
            })
            .collect();
        let with = if ctes.is_empty() { String::new() } else { format!("with {} ", ctes.join(", ")) };
        let statement = format!(
            r#"{with}insert into "asset_exif" ({}) values ({}) on conflict ("assetId") do update set {}"#,
            exif_columns.iter().map(|(c, _)| format!("\"{c}\"")).collect::<Vec<_>>().join(", "),
            exif_columns.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>().join(", "),
            updates.join(", ")
        );

        // `assetRepository.update`, edited assets keep their dimensions.
        let sidewards = orientation.as_ref().and_then(Value::as_f64).is_some_and(|o| o != 0.0 && is_sidewards(o));
        let (asset_width, asset_height) =
            if sidewards { (validate(height), validate(width)) } else { (validate(width), validate(height)) };
        let keep_dimensions = asset["isEdited"] == true && !asset["width"].is_null();
        let mut u = Query::default();
        let mut sets = vec![
            format!(r#""id" = {}"#, u.bind(Some(id.to_string()), "uuid")),
            format!(r#""duration" = {}"#, u.bind(duration(&tags)?.map(|d| d.to_string()), "int4")),
            format!(r#""localDateTime" = {}"#, u.bind(Some(iso(dates.local_date_time)), "timestamptz")),
            format!(r#""fileCreatedAt" = {}"#, u.bind(Some(iso(dates.date_time_original)), "timestamptz")),
            format!(r#""fileModifiedAt" = {}"#, u.bind(Some(iso(stats.mtime())), "timestamptz")),
        ];
        let keep_height = asset["isEdited"] == true && !asset["height"].is_null();
        if !keep_dimensions {
            sets.push(format!(r#""width" = {}"#, u.value(&asset_width.unwrap_or(Value::Null), "int4")));
        }
        if !keep_height {
            sets.push(format!(r#""height" = {}"#, u.value(&asset_height.unwrap_or(Value::Null), "int4")));
        }
        let where_id = u.bind(Some(id.to_string()), "uuid");
        u.execute(state, &format!(r#"update "asset" set {} where "id" = {where_id}"#, sets.join(", "))).await?;

        q.execute(state, &statement).await?;
        apply_tag_list(state, id, asset["ownerId"].as_str().unwrap_or_default()).await?;

        let is_motion_photo =
            asset["type"] == "IMAGE" && (truthy(&get(&tags, "MotionPhoto")) || truthy(&get(&tags, "MicroVideo")));
        if is_motion_photo {
            motion_photo(state, &asset, &tags, &dates, &stats, &original).await;
        }
        let faces_import = config.pointer("/metadata/faces/import").and_then(Value::as_bool) == Some(true);
        if faces_import && has_tagged_faces(&tags) {
            tagged_faces(state, &asset, &tags).await?;
        }

        if let Some(cid) = live_photo_cid {
            link_live_photos(state, &asset, &js::to_string(&cid)).await?;
        }

        let mut s = Query::default();
        let (asset_id, now) = (
            s.bind(Some(id.to_string()), "uuid"),
            s.bind(Some(iso(jiff::Timestamp::now().as_millisecond())), "timestamptz"),
        );
        s.execute(
            state,
            &format!(r#"insert into "asset_job_status" ("assetId", "metadataExtractedAt") values ({asset_id}, {now}) on conflict ("assetId") do update set "metadataExtractedAt" = "excluded"."metadataExtractedAt""#),
        )
        .await?;

        metadata_extracted(state, id, asset["ownerId"].as_str().unwrap_or_default(), source).await
    })
}

/// the `AssetMetadataExtracted` listeners: the storage template move and, after a sidecar write,
/// the refreshed asset for the owner's clients.
async fn metadata_extracted(state: &AppState, id: &str, owner: &str, source: Option<&str>) -> anyhow::Result<()> {
    let data = match source {
        Some(source) => json!({ "source": source, "id": id }),
        None => json!({ "id": id }),
    };
    state.jobs.queue(JobItem::new("StorageTemplateMigrationSingle", data)).await?;
    if source == Some("sidecar-write")
        && let (Ok(uuid), Ok(owner_id)) = (id.parse(), owner.parse())
        && let Some(asset) =
            imora_assets::find_full(&mut state.db(), uuid, owner_id).await.map_err(|e| anyhow::anyhow!("{e:?}"))?
    {
        let options = imora_core::asset_response::MapOptions { viewer: Some(owner_id), ..Default::default() };
        let mapped = imora_core::asset_response::map_asset(&asset, &options);
        state.socket.send("on_asset_update", owner, vec![mapped]);
    }
    Ok(())
}

/// `applyTagList`: the exif tags, possibly locked, become the asset's tags.
async fn apply_tag_list(state: &AppState, id: &str, owner: &str) -> anyhow::Result<()> {
    let rows = db::rows(
        state,
        r#"select "asset_exif"."tags" from "asset_exif" where "asset_exif"."assetId" = $1::uuid"#,
        vec![id.to_owned()],
    )
    .await?;
    let tags: Vec<String> = rows
        .first()
        .and_then(|row| row["tags"].as_array())
        .map(|list| list.iter().filter_map(|t| t.as_str().map(str::to_string)).collect())
        .unwrap_or_default();

    let leaves = super::tags::upsert_tags(state, owner, &tags).await?;

    // `replaceAssetTags`, in one transaction.
    let mut db = state.db();
    let mut tx = db.transaction().await?;
    let mut delete = Sql::default();
    let asset = delete.param(id);
    delete.push(&format!(r#"delete from "tag_asset" where "assetId" = {asset}::uuid"#));
    delete.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    if !leaves.is_empty() {
        let mut insert = Sql::default();
        let values: Vec<String> = leaves
            .iter()
            .map(|tag| {
                let (tag, asset) = (insert.param(tag), insert.param(id));
                format!("({tag}::uuid, {asset}::uuid)")
            })
            .collect();
        insert.push(&format!(
            r#"insert into "tag_asset" ("tagId", "assetId") values {} on conflict do nothing"#,
            values.join(", ")
        ));
        insert.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    }
    tx.commit().await?;
    Ok(())
}

/// `linkLivePhotos`: a photo and a video sharing a content identifier become one live photo.
async fn link_live_photos(state: &AppState, asset: &Value, cid: &str) -> anyhow::Result<()> {
    let id = asset["id"].as_str().unwrap_or_default();
    let owner = asset["ownerId"].as_str().unwrap_or_default();
    let other_type = if asset["type"] == "VIDEO" { "IMAGE" } else { "VIDEO" };
    let rows = db::rows(
        state,
        r#"select "asset"."id", "asset"."ownerId" from "asset" inner join "asset_exif" on "asset"."id" = "asset_exif"."assetId" where "id" != $1::uuid and "ownerId" = $2::uuid and "type" = $3 and "asset_exif"."livePhotoCID" = $4 limit 1"#,
        vec![id.to_owned(), owner.to_owned(), other_type.to_owned(), cid.to_owned()],
    )
    .await?;
    let Some(found) = rows.into_iter().next() else { return Ok(()) };
    let found_id = found["id"].as_str().unwrap_or_default();
    let (photo, motion, motion_owner) = if asset["type"] == "IMAGE" {
        (id, found_id, found["ownerId"].as_str().unwrap_or_default())
    } else {
        (found_id, id, owner)
    };
    db::execute(
        state,
        r#"update "asset" set "id" = $1::uuid, "livePhotoVideoId" = $2::uuid where "id" = $3::uuid"#,
        vec![photo.to_owned(), motion.to_owned(), photo.to_owned()],
    )
    .await?;
    imora_assets::set_visibility_hidden(state, motion).await?;
    db::execute(
        state,
        r#"delete from "album_asset" where "album_asset"."assetId" in ($1::uuid)"#,
        vec![motion.to_owned()],
    )
    .await?;
    db::execute(
        state,
        r#"delete from "album_space_asset" where "album_space_asset"."assetId" in ($1::uuid)"#,
        vec![motion.to_owned()],
    )
    .await?;
    imora_assets::asset_hidden(state, motion, motion_owner).await
}

/// `applyMotionPhotos`: the video inside a google or samsung motion photo becomes its own hidden
/// asset. failures are logged, like gallery.
async fn motion_photo(state: &AppState, asset: &Value, tags: &Tags, dates: &Dates, stats: &Stats, original: &Path) {
    if let Err(error) = extract_motion(state, asset, tags, dates, stats, original).await {
        tracing::error!(
            "Failed to extract motion video for {}: {}: {error:#}",
            asset["id"].as_str().unwrap_or_default(),
            asset["originalPath"].as_str().unwrap_or_default()
        );
    }
}

async fn extract_motion(
    state: &AppState,
    asset: &Value,
    tags: &Tags,
    dates: &Dates,
    stats: &Stats,
    original: &Path,
) -> anyhow::Result<()> {
    let id = asset["id"].as_str().unwrap_or_default();
    let owner = asset["ownerId"].as_str().unwrap_or_default();
    let is_motion = truthy(&get(tags, "MotionPhoto"));
    let is_micro = truthy(&get(tags, "MicroVideo"));
    let has_motion_video = truthy(&get(tags, "MotionPhotoVideo"));
    let has_embedded = get(tags, "EmbeddedVideoType").as_ref().and_then(Value::as_str) == Some("MotionPhoto_Data")
        && truthy(&get(tags, "EmbeddedVideoFile"));

    let (mut length, mut padding) = (0f64, 0f64);
    if is_motion && let Some(Value::Array(directory)) = get(tags, "ContainerDirectory") {
        for entry in directory {
            if entry.pointer("/Item/Semantic").and_then(Value::as_str) == Some("MotionPhoto") {
                length = entry.pointer("/Item/Length").and_then(Value::as_f64).unwrap_or(0.0);
                padding = entry.pointer("/Item/Padding").and_then(Value::as_f64).unwrap_or(0.0);
                break;
            }
        }
    }
    if is_micro && let Some(offset) = get(tags, "MicroVideoOffset").as_ref().and_then(Value::as_f64) {
        length = offset;
    }
    if length == 0.0 && !has_embedded && !has_motion_video {
        return Ok(());
    }

    let video = if has_motion_video {
        imora_media::exiftool::extract_binary_tag("MotionPhotoVideo", original).await?
    } else if has_embedded {
        imora_media::exiftool::extract_binary_tag("EmbeddedVideoFile", original).await?
    } else {
        let position = stats.size as f64 - length - padding;
        if position < 0.0 {
            tracing::warn!(
                "Skipping motion photo extraction for {id}: {}: computed negative read position ({position})",
                original.display()
            );
            return Ok(());
        }
        use std::io::{Read, Seek};
        let mut file = std::fs::File::open(original)?;
        file.seek(std::io::SeekFrom::Start(position as u64))?;
        // `Buffer.alloc(length)` filled as far as the file goes.
        let mut buffer = vec![0u8; length as usize];
        let mut filled = 0;
        while filled < buffer.len() {
            let read = file.read(&mut buffer[filled..])?;
            if read == 0 {
                break;
            }
            filled += read;
        }
        buffer
    };
    let checksum: String = Sha1::digest(&video).iter().map(|b| format!("{b:02x}")).collect();
    let by_checksum = |state: &AppState| {
        let (owner, checksum) = (owner.to_owned(), checksum.clone());
        let state = state.clone();
        async move {
            db::rows(
                &state,
                r#"select "asset".* from "asset" where "ownerId" = $1::uuid and "checksum" = decode($2, 'hex') and "libraryId" is null limit 1"#,
                vec![owner, checksum],
            )
            .await
            .map(|rows| rows.into_iter().next())
        }
    };

    let mut motion = by_checksum(state).await?;
    let mut created = false;
    if motion.is_none() {
        let motion_id = uuid::Uuid::new_v4().to_string();
        let path = imora_core::storage::nested_path(state, "encoded-video", owner, &format!("{motion_id}-MP.mp4"));
        let name = format!("{}.mp4", media::file_stem(asset["originalFileName"].as_str().unwrap_or_default()));
        let mut q = Query::default();
        let values = [
            q.bind(Some(motion_id.clone()), "uuid"),
            q.value(&asset["libraryId"], "uuid"),
            q.text("VIDEO"),
            q.bind(Some(iso(dates.date_time_original)), "timestamptz"),
            q.bind(Some(iso(stats.mtime())), "timestamptz"),
            q.bind(Some(iso(dates.local_date_time)), "timestamptz"),
            format!("decode({}, 'hex')", q.0.param(&checksum)),
            q.bind(Some("sha1".into()), "asset_checksum_algorithm_enum"),
            q.bind(Some(owner.to_owned()), "uuid"),
            q.text(&path.to_string_lossy()),
            q.text(&name),
            q.bind(Some("hidden".into()), "asset_visibility_enum"),
        ];
        let insert = format!(
            r#"insert into "asset" ("id", "libraryId", "type", "fileCreatedAt", "fileModifiedAt", "localDateTime", "checksum", "checksumAlgorithm", "ownerId", "originalPath", "originalFileName", "visibility") values ({})"#,
            values.join(", ")
        );
        q.0.push(&insert);
        match q.0.try_execute(&mut state.db()).await {
            Ok(_) => {
                created = true;
                if asset["isExternal"] != true {
                    db::execute(
                        state,
                        r#"update "user" set "quotaUsageInBytes" = "quotaUsageInBytes" + $1::int8, "updatedAt" = $2::timestamptz where "id" = $3::uuid and "user"."deletedAt" is null"#,
                        vec![video.len().to_string(), iso(jiff::Timestamp::now().as_millisecond()), owner.to_owned()],
                    )
                    .await?;
                }
                motion = db::rows(state, r#"select "asset".* from "asset" where "id" = $1::uuid"#, vec![motion_id])
                    .await?
                    .into_iter()
                    .next();
            }
            Err(error) if error.contains("UQ_assets_owner_checksum") || error.contains("checksum") => {
                motion = by_checksum(state).await?;
                if motion.is_none() {
                    tracing::warn!("Unable to find existing motion video asset for {id}: {}", original.display());
                    return Ok(());
                }
            }
            Err(error) => anyhow::bail!(error),
        }
    }
    let motion = motion.ok_or_else(|| anyhow::anyhow!("motion asset missing"))?;
    let motion_id = motion["id"].as_str().unwrap_or_default().to_owned();
    if !created {
        tracing::debug!("Motion asset with checksum already exists for asset {id}: {}", original.display());
    }
    let visibility = motion["visibility"].as_str().unwrap_or_default();
    if visibility == "timeline" {
        imora_assets::set_visibility_hidden(state, &motion_id).await?;
        tracing::info!("Hid unlinked motion photo video asset ({motion_id})");
    }
    if visibility == "timeline" || visibility == "hidden" {
        imora_assets::asset_hidden(state, &motion_id, motion["ownerId"].as_str().unwrap_or_default()).await?;
    }
    if asset["livePhotoVideoId"].as_str() != Some(motion_id.as_str()) {
        db::execute(
            state,
            r#"update "asset" set "id" = $1::uuid, "livePhotoVideoId" = $2::uuid where "id" = $3::uuid"#,
            vec![id.to_owned(), motion_id.clone(), id.to_owned()],
        )
        .await?;
        if let Some(old) = asset["livePhotoVideoId"].as_str() {
            // the old motion may be the user's own file, linked by livePhotoCID or by hand, only extracted ones go.
            let encoded = state.config.media_location.join("encoded-video");
            let delete_on_disk =
                db::rows(state, r#"select "originalPath" from "asset" where "id" = $1::uuid"#, vec![old.to_owned()])
                    .await?
                    .first()
                    .and_then(|row| row["originalPath"].as_str())
                    .is_some_and(|path| path.starts_with(&*encoded.to_string_lossy()));
            state.jobs.queue(JobItem::new("AssetDelete", json!({ "id": old, "deleteOnDisk": delete_on_disk }))).await?;
            tracing::info!("Removed old motion photo video asset ({old})");
        }
    }

    let path = PathBuf::from(motion["originalPath"].as_str().unwrap_or_default());
    if !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, &video))?;
        tracing::info!("Wrote motion photo video to {}", path.display());
        extract_asset(state, &motion_id, None).await?;
        state.jobs.queue(JobItem::new("AssetEncodeVideo", json!({ "id": motion_id }))).await?;
    }
    Ok(())
}

// faces from region metadata.

fn has_tagged_faces(tags: &Tags) -> bool {
    let Some(region) = tags.get("RegionInfo") else { return false };
    region.get("AppliedToDimensions").is_some()
        && matches!(region.get("RegionList"), Some(Tag::Array(list)) if !list.is_empty())
}

struct Region {
    name: Option<String>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// `orientRegionInfo` and the face boxes of `applyTaggedFaces`.
fn oriented_regions(tags: &Tags) -> (f64, f64, Vec<Region>) {
    let info = tags.get("RegionInfo").map(Tag::to_json).unwrap_or(Value::Null);
    let orientation = tags.get("Orientation").and_then(Tag::as_f64);
    let applied = &info["AppliedToDimensions"];
    let (mut width, mut height) = (js_number(&Some(applied["W"].clone())), js_number(&Some(applied["H"].clone())));
    let sidewards = orientation.is_some_and(is_sidewards);
    if sidewards && orientation != Some(1.0) {
        std::mem::swap(&mut width, &mut height);
    }
    let regions = info["RegionList"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|region| {
            let area = &region["Area"];
            let n = |key: &str| js_number(&Some(area[key].clone()));
            let (mut x, mut y, mut w, mut h) = (n("X"), n("Y"), n("W"), n("H"));
            match orientation {
                Some(2.0) => x = 1.0 - x,
                Some(3.0) => (x, y) = (1.0 - x, 1.0 - y),
                Some(4.0) => y = 1.0 - y,
                Some(5.0) => (x, y) = (y, x),
                Some(6.0) => (x, y) = (1.0 - y, x),
                Some(7.0) => (x, y) = (1.0 - y, 1.0 - x),
                Some(8.0) => (x, y) = (y, 1.0 - x),
                _ => {}
            }
            if sidewards {
                std::mem::swap(&mut w, &mut h);
            }
            let name = region["Name"].as_str().filter(|n| !n.is_empty()).map(str::to_string);
            Region { name, x, y, w, h }
        })
        .collect();
    (width, height, regions)
}

/// `applyTaggedFaces`: named regions become faces of people with those names.
async fn tagged_faces(state: &AppState, asset: &Value, tags: &Tags) -> anyhow::Result<()> {
    let id = asset["id"].as_str().unwrap_or_default();
    let owner = asset["ownerId"].as_str().unwrap_or_default();
    let cluster = asset["clusterGroupId"].as_str().unwrap_or_default();
    let existing = db::rows(
        state,
        r#"select distinct on (lower("person"."name")) "person"."personGroupId", "person"."name" from "person" where ("person"."ownerId" = $1::uuid and "person"."name" != '')"#,
        vec![owner.to_owned()],
    )
    .await?;
    // `new Map(entries)`, a later entry of a name wins.
    let mut names: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for row in &existing {
        names.insert(
            row["name"].as_str().unwrap_or_default().to_lowercase(),
            row["personGroupId"].as_str().unwrap_or_default().to_owned(),
        );
    }

    let (width, height, regions) = oriented_regions(tags);
    let mut faces = Vec::new();
    let mut missing: Vec<(String, String)> = Vec::new();
    let mut missing_with_face = Vec::new();
    for region in regions {
        let Some(name) = region.name else { continue };
        let lowered = name.to_lowercase();
        let group = names.get(&lowered).cloned().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let face_id = uuid::Uuid::new_v4().to_string();
        let bounds = [
            ((region.x - region.w / 2.0) * width).floor(),
            ((region.y - region.h / 2.0) * height).floor(),
            ((region.x + region.w / 2.0) * width).floor(),
            ((region.y + region.h / 2.0) * height).floor(),
        ];
        faces.push((face_id.clone(), group.clone(), bounds));
        if !names.contains_key(&lowered) {
            missing.push((group.clone(), name.clone()));
            missing_with_face.push((group.clone(), face_id.clone()));
        }
    }

    if !missing.is_empty() {
        for (group, _) in &missing {
            db::execute(
                state,
                r#"insert into "person_group" ("id", "clusterGroupId") values ($1::uuid, $2::uuid)"#,
                vec![group.clone(), cluster.to_owned()],
            )
            .await?;
        }
        for (group, name) in &missing {
            db::execute(
                state,
                r#"insert into "person" ("name", "ownerId", "personGroupId") values ($1, $2::uuid, $3::uuid)"#,
                vec![name.clone(), owner.to_owned(), group.clone()],
            )
            .await?;
        }
        let jobs = missing
            .iter()
            .map(|(group, _)| {
                JobItem::new("PersonGenerateThumbnail", json!({ "personGroupId": group, "ownerId": owner }))
            })
            .collect();
        state.jobs.queue_all(jobs).await?;
    }

    let to_remove: Vec<String> = asset["faces"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter(|f| f["sourceType"] == "exif")
                .filter_map(|f| f["id"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if !faces.is_empty() || !to_remove.is_empty() {
        let mut q = Query::default();
        let mut ctes = Vec::new();
        if !faces.is_empty() {
            let rows: Vec<String> = faces
                .iter()
                .map(|(face, group, b)| {
                    format!(
                        "({}, {}, {}, {}, {}, {}, {}, {}, {}, {})",
                        q.bind(Some(face.clone()), "uuid"),
                        q.bind(Some(group.clone()), "uuid"),
                        q.bind(Some(id.to_owned()), "uuid"),
                        q.bind(Some(js::number_to_string(width)), "int4"),
                        q.bind(Some(js::number_to_string(height)), "int4"),
                        q.bind(Some(js::number_to_string(b[0])), "int4"),
                        q.bind(Some(js::number_to_string(b[1])), "int4"),
                        q.bind(Some(js::number_to_string(b[2])), "int4"),
                        q.bind(Some(js::number_to_string(b[3])), "int4"),
                        q.bind(Some("exif".into()), "sourcetype"),
                    )
                })
                .collect();
            ctes.push(format!(
                r#""added" as (insert into "asset_face" ("id", "personGroupId", "assetId", "imageWidth", "imageHeight", "boundingBoxX1", "boundingBoxY1", "boundingBoxX2", "boundingBoxY2", "sourceType") values {})"#,
                rows.join(", ")
            ));
        }
        if !to_remove.is_empty() {
            let list = q.bind(Some(format!("{{{}}}", to_remove.join(","))), "uuid[]");
            ctes.push(format!(r#""removed" as (delete from "asset_face" where "asset_face"."id" = any({list}))"#));
        }
        q.execute(state, &format!(r#"with {} select from (select 1) as "dummy""#, ctes.join(", "))).await?;
    }

    for (group, face) in &missing_with_face {
        db::execute(
            state,
            r#"insert into "person" ("personGroupId", "ownerId", "faceAssetId") values ($1::uuid, $2::uuid, $3::uuid) on conflict ("ownerId", "personGroupId") do update set "faceAssetId" = "excluded"."faceAssetId""#,
            vec![group.clone(), owner.to_owned(), face.clone()],
        )
        .await?;
    }

    if !faces.is_empty() {
        let mut db = state.db();
        for (face, group, _) in &faces {
            let identity = imora_people::edit::ensure_identity(&mut db, group.parse()?)
                .await
                .map_err(|e| anyhow::anyhow!("{e:?}"))?;
            imora_people::edit::replace_face_identity(&mut db, face.parse()?, identity, "import")
                .await
                .map_err(|e| anyhow::anyhow!("{e:?}"))?;
        }
        let spaces = db::rows(
            state,
            r#"select "combined"."spaceId" from (select "shared_space_asset"."spaceId" from "shared_space_asset" inner join "shared_space" on "shared_space"."id" = "shared_space_asset"."spaceId" where "shared_space_asset"."assetId" = $1::uuid and "shared_space"."faceRecognitionEnabled" = true union select "shared_space_library"."spaceId" from "shared_space_library" inner join "asset" on "asset"."libraryId" = "shared_space_library"."libraryId" inner join "shared_space" on "shared_space"."id" = "shared_space_library"."spaceId" where "asset"."id" = $1::uuid and "shared_space"."faceRecognitionEnabled" = true union select "shared_space_album"."spaceId" from "shared_space_album" inner join "album" on "album"."id" = "shared_space_album"."albumId" and "album"."deletedAt" is null inner join "album_asset" on "album_asset"."albumId" = "shared_space_album"."albumId" inner join "shared_space" on "shared_space"."id" = "shared_space_album"."spaceId" where "album_asset"."assetId" = $1::uuid and "shared_space"."faceRecognitionEnabled" = true) as "combined""#,
            vec![id.to_owned()],
        )
        .await?;
        if !spaces.is_empty() {
            let jobs = spaces
                .iter()
                .map(|row| {
                    JobItem::new(
                        "SharedSpaceFaceMatchFromBackfill",
                        json!({ "spaceId": row["spaceId"], "assetId": id }),
                    )
                })
                .collect();
            state.jobs.queue_all(jobs).await?;
        }
    }
    Ok(())
}
