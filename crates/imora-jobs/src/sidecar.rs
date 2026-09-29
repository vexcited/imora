//! gallery's sidecar jobs: finding `.xmp` files next to originals and writing edited metadata
//! into them.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{JobItem, db, worker::JobStatus};
use imora_core::state::AppState;
use imora_js as js;
use imora_js::luxon::{self, DateTime, Zone};

/// `SidecarQueueAll`.
pub async fn queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let force = data.get("force").and_then(Value::as_bool) == Some(true);
    let sql = if force {
        r#"select "asset"."id" from "asset""#
    } else {
        r#"select "asset"."id" from "asset" where not exists (select "asset_file"."id" from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" = 'sidecar')"#
    };
    let rows = db::rows(&state, sql, vec![]).await?;
    for batch in rows.chunks(1000) {
        let jobs = batch.iter().map(|row| JobItem::new("SidecarCheck", json!({ "id": row["id"] }))).collect();
        state.jobs.queue_all(jobs).await?;
    }
    Ok(JobStatus::Success)
}

async fn sidecar_asset(state: &AppState, id: &str, with_exif: bool) -> anyhow::Result<Option<Value>> {
    let files = r#"(select coalesce(json_agg(agg), '[]') from (select "asset_file"."id", "asset_file"."path", "asset_file"."type", "asset_file"."isEdited" from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" = 'sidecar') as agg) as "files""#;
    let sql = if with_exif {
        format!(
            r#"select "id", "originalPath", {files}, to_json("asset_exif") as "exifInfo" from "asset" inner join "asset_exif" on "asset"."id" = "asset_exif"."assetId" where "asset"."id" = $1::uuid limit 1"#
        )
    } else {
        format!(r#"select "id", "originalPath", {files} from "asset" where "asset"."id" = $1::uuid limit 1"#)
    };
    Ok(db::rows(state, &sql, vec![id.to_owned()]).await?.into_iter().next())
}

fn sidecar_path(asset: &Value) -> Option<String> {
    asset["files"].as_array()?.first()?["path"].as_str().map(str::to_string)
}

/// node `path.parse(p)` joined back without its extension, `join(dir, name)`.
fn without_extension(path: &str) -> String {
    let p = Path::new(path);
    let name = imora_media::file_stem(path);
    match p.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(name).to_string_lossy().into_owned(),
        _ => name.to_string(),
    }
}

fn readable(path: &str) -> bool {
    std::fs::File::open(path).is_ok()
}

/// `SidecarCheck`: the sidecar on disk replaces the recorded one.
pub async fn check(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let id = data["id"].as_str().unwrap_or_default();
    let Some(asset) = sidecar_asset(&state, id, false).await? else {
        return Ok(JobStatus::None);
    };
    let original = asset["originalPath"].as_str().unwrap_or_default();
    let recorded = sidecar_path(&asset);
    let mut candidates = Vec::new();
    if let Some(recorded) = &recorded {
        candidates.push(recorded.clone());
    }
    candidates.push(format!("{original}.xmp"));
    candidates.push(format!("{}.xmp", without_extension(original)));
    // relative paths live in s3, which imora does not serve.
    let found = candidates.into_iter().find(|candidate| Path::new(candidate).is_absolute() && readable(candidate));

    if found == recorded {
        return Ok(JobStatus::Skipped);
    }
    match found {
        None => {
            db::execute(
                &state,
                r#"delete from "asset_file" where "assetId" = $1::uuid and "type" = 'sidecar'"#,
                vec![id.to_owned()],
            )
            .await?;
        }
        Some(path) => upsert_sidecar(&state, id, &path).await?,
    }
    Ok(JobStatus::Success)
}

async fn upsert_sidecar(state: &AppState, id: &str, path: &str) -> anyhow::Result<()> {
    let result = db::execute(
        state,
        r#"insert into "asset_file" ("assetId", "type", "path") values ($1::uuid, 'sidecar', $2) on conflict ("assetId", "type", "isEdited") do update set "path" = "excluded"."path""#,
        vec![id.to_owned(), path.to_owned()],
    )
    .await;
    match result {
        // a foreign key error means the asset is gone already.
        Err(error) if error.to_string().contains("foreign key") => Ok(()),
        other => other.map(|_| ()),
    }
}

/// luxon's `toISO()`, milliseconds and an offset, `Z` for utc.
fn luxon_iso(dt: &DateTime) -> String {
    let c = dt.c;
    let year = if (0..=9999).contains(&c.year) {
        format!("{:04}", c.year)
    } else if c.year < 0 {
        format!("-{:06}", -c.year)
    } else {
        format!("+{:06}", c.year)
    };
    let offset = if dt.zone.is_universal() && dt.offset == 0.0 {
        "Z".to_string()
    } else {
        let sign = if dt.offset < 0.0 { "-" } else { "+" };
        let abs = dt.offset.abs();
        format!("{sign}{:02}:{:02}", (abs / 60.0).trunc(), (abs % 60.0).trunc())
    };
    format!(
        "{year}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}{offset}",
        c.month, c.day, c.hour, c.minute, c.second, c.millisecond
    )
}

/// `mergeTimeZone(dateTimeOriginal, timeZone)?.toISO()`, the system zone when there is none,
/// `None` for luxon's invalid dates.
fn merge_time_zone(date_time_original: &str, time_zone: Option<&str>) -> Option<Option<String>> {
    let instant: jiff::Timestamp = date_time_original.parse().ok()?;
    let utc = DateTime::from_millis(instant.as_millisecond(), Zone::UTC);
    let moved = match time_zone {
        Some(zone) => utc.set_zone_named(zone, false),
        None => Some(utc.set_zone(luxon::system_zone(), false)),
    };
    Some(moved.map(|dt| luxon_iso(&dt)))
}

/// a value of exiftool-vendored's write encoding.
enum Write {
    Text(String),
    Number(f64),
    List(Vec<String>),
    Empty,
}

/// `htmlEncode`: every character outside printable ascii as a decimal reference.
fn html_encode(s: &str) -> String {
    s.chars().map(|c| if (' '..='~').contains(&c) { c.to_string() } else { format!("&#{};", c as u32) }).collect()
}

fn encode(value: &Write) -> String {
    match value {
        Write::Text(s) => html_encode(s),
        Write::Number(n) => js::number_to_string(*n),
        Write::List(items) => items.iter().map(|item| html_encode(item)).collect::<Vec<_>>().join("\u{1f}"),
        Write::Empty => String::new(),
    }
}

/// `metadataRepository.writeTags(path, tags)`, empty values written as `^=`. failures are logged.
async fn write_tags(path: &Path, tags: &[(&str, Write)]) {
    let mut args: Vec<String> = ["-sep", "\u{1f}", "-E", "-api", "struct=1", "-use", "MWG"].map(String::from).to_vec();
    for (key, value) in tags {
        args.push(format!("-{key}^={}", encode(value)));
    }
    args.extend(["-api", "largefilesupport=1", "-overwrite_original"].map(String::from));
    args.push(std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().into_owned());
    args.push("-ignoreMinorErrors".into());
    let output =
        tokio::process::Command::new(imora_media::exif::exiftool_path()).args(&args).kill_on_drop(true).output().await;
    let error = match output {
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            // exiftool-vendored rejects on an error line that is not a warning.
            use std::sync::LazyLock;
            static MINOR: LazyLock<regex::Regex> =
                LazyLock::new(|| regex::Regex::new(r"(?i)\bwarning: |\bnothing to (?:write|do)\b").expect("regex"));
            static PROBLEM: LazyLock<regex::Regex> =
                LazyLock::new(|| regex::Regex::new(r"(?i)error|warning").expect("regex"));
            static PREFIX: LazyLock<regex::Regex> =
                LazyLock::new(|| regex::Regex::new(r"(?i)^error: ").expect("regex"));
            stderr
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty() && !MINOR.is_match(line) && PROBLEM.is_match(line))
                .map(|line| format!("Error: {}", PREFIX.replace(line, "")))
        }
        Err(error) => Some(error.to_string()),
    };
    if let Some(error) = error {
        tracing::warn!("Error writing exif data ({}): {error}", path.display());
    }
}

/// `SidecarWrite`: the locked, user edited properties go into the sidecar.
pub async fn write(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let id = data["id"].as_str().unwrap_or_default();
    let Some(asset) = sidecar_asset(&state, id, true).await? else {
        return Ok(JobStatus::Failed);
    };
    let locked_rows = db::rows(
        &state,
        r#"select "asset_exif"."lockedProperties" from "asset_exif" where "asset_exif"."assetId" = $1::uuid"#,
        vec![id.to_owned()],
    )
    .await?;
    let locked: Vec<String> = locked_rows
        .first()
        .and_then(|row| row["lockedProperties"].as_array())
        .map(|list| list.iter().filter_map(|p| p.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let is_locked = |name: &str| locked.iter().any(|p| p == name);
    let exif = &asset["exifInfo"];

    let mut tags: Vec<(&str, Write)> = Vec::new();
    let text = |value: &Value| match value {
        Value::Null => Write::Empty,
        Value::Number(n) => Write::Number(n.as_f64().unwrap_or(f64::NAN)),
        other => Write::Text(js::to_string(other)),
    };
    if is_locked("description") {
        tags.push(("Description", text(&exif["description"])));
        tags.push(("ImageDescription", text(&exif["description"])));
    }
    if is_locked("dateTimeOriginal")
        && let Some(date) = exif["dateTimeOriginal"].as_str()
    {
        let zone = if is_locked("timeZone") { exif["timeZone"].as_str() } else { None };
        match merge_time_zone(date, zone) {
            Some(Some(iso)) => tags.push(("DateTimeOriginal", Write::Text(iso))),
            Some(None) | None => tags.push(("DateTimeOriginal", Write::Empty)),
        }
    }
    if is_locked("latitude") {
        tags.push(("GPSLatitude", text(&exif["latitude"])));
    }
    if is_locked("longitude") {
        tags.push(("GPSLongitude", text(&exif["longitude"])));
    }
    if is_locked("rating") {
        let rating = if exif["rating"].is_null() { json!(0) } else { exif["rating"].clone() };
        tags.push(("Rating", text(&rating)));
    }
    if is_locked("tags") {
        match exif["tags"].as_array() {
            Some(list) => tags.push(("TagsList", Write::List(list.iter().map(js::to_string).collect()))),
            None => tags.push(("TagsList", Write::Empty)),
        }
    }
    if tags.is_empty() {
        return Ok(JobStatus::Skipped);
    }

    let recorded = sidecar_path(&asset).filter(|p| !p.is_empty());
    let path =
        recorded.clone().unwrap_or_else(|| format!("{}.xmp", asset["originalPath"].as_str().unwrap_or_default()));
    if !Path::new(&path).is_absolute() {
        anyhow::bail!("sidecars outside the media folder are not supported: {path}");
    }
    write_tags(&PathBuf::from(&path), &tags).await;
    if asset["files"].as_array().is_none_or(Vec::is_empty) {
        upsert_sidecar(&state, id, &path).await?;
    }
    db::execute(
        &state,
        r#"update "asset_exif" set "lockedProperties" = nullif(array(select distinct property from unnest("asset_exif"."lockedProperties") property where not property = any($1::varchar[])), '{}') where "assetId" = $2::uuid"#,
        vec![format!("{{{}}}", locked.iter().map(|p| format!("\"{p}\"")).collect::<Vec<_>>().join(",")), id.to_owned()],
    )
    .await?;
    Ok(JobStatus::Success)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_like_exiftool_vendored() {
        assert_eq!(html_encode("caf\u{e9} \u{1F600}\n\ttab \"q\" <a>&"), "caf&#233; &#128512;&#10;&#9;tab \"q\" <a>&");
        assert_eq!(encode(&Write::List(vec!["a/b".into(), "c".into()])), "a/b\u{1f}c");
        assert_eq!(encode(&Write::Number(45.5)), "45.5");
    }

    #[test]
    fn merges_time_zones_like_luxon() {
        assert_eq!(
            merge_time_zone("2021-11-03T08:05:29.12+00:00", Some("UTC+1")),
            Some(Some("2021-11-03T09:05:29.120+01:00".into()))
        );
        assert_eq!(
            merge_time_zone("2021-11-03T08:05:29+00:00", Some("UTC")),
            Some(Some("2021-11-03T08:05:29.000Z".into()))
        );
    }
}
