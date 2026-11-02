//! gallery's admin numbers: `getCalendarHeatmap`, the server wide `getStatistics` and the disk usage
//! of `getStorage`.

use jiff::{ToSpan, civil::Date};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use imora_core::{
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
};

/// `CalendarHeatmapDto`.
pub struct CalendarHeatmap {
    from: Option<Date>,
    to: Option<Date>,
    kind: String,
}

impl Dto for CalendarHeatmap {
    fn validate(v: &mut Validator) -> Self {
        // zod runs the refinement on the raw values too: an invalid date compares as false.
        let given = |v: &Validator, key: &str| v.raw(key).is_some_and(|value| value.as_str() != Some(""));
        let (from_given, to_given) = (given(v, "from"), given(v, "to"));
        let from = v.optional_iso_date("from").and_then(|d| d.parse::<Date>().ok());
        let to = v.optional_iso_date("to").and_then(|d| d.parse::<Date>().ok());
        let kind = v.optional_enum("type", &["Upload", "Taken"]).unwrap_or_else(|| "Upload".into());
        if !v.has_aborting_issue() && from_given && to_given {
            v.refine("from", from.zip(to).is_some_and(|(from, to)| from <= to), "from must be before to");
        }
        Self { from, to, kind }
    }
}

/// `getCalendarHeatmap`: one count per utc day, uploads by `createdAt`, taken by `localDateTime`.
pub async fn calendar_heatmap(db: &mut imora_core::db::Db, user: Uuid, dto: CalendarHeatmap) -> ApiResult<Value> {
    let today = jiff::Timestamp::now().to_zoned(jiff::tz::TimeZone::UTC).date();
    let to = dto.to.unwrap_or(today);
    let from = dto.from.unwrap_or_else(|| to - 52.weeks() + 1.day());
    let column = if dto.kind == "Taken" { r#""localDateTime""# } else { r#""asset"."createdAt""# };
    let mut sql = Sql::default();
    let owner = sql.param(user);
    let start = sql.param(format!("{from}T00:00:00.000Z"));
    let end = sql.param(format!("{}T00:00:00.000Z", to + 1.day()));
    let bare = column.trim_start_matches(r#""asset"."#);
    sql.push(&format!(
        r#"select coalesce(json_object_agg("date", "count"), '{{}}')::text from (
            select to_char(date_trunc('DAY', {column} AT TIME ZONE 'UTC'), 'YYYY-MM-DD') as "date", count(*) as "count"
            from "asset" where "ownerId" = {owner}::uuid and {bare} >= {start}::timestamptz and {bare} < {end}::timestamptz
              and "deletedAt" is null group by 1) as counts"#
    ));
    let counts: Map<String, Value> = serde_json::from_str(&sql.text(db).await?.unwrap_or_else(|| "{}".into()))?;

    let mut series = Vec::new();
    let mut total = 0;
    let mut day = from;
    while day <= to {
        let key = day.to_string();
        let count = counts.get(&key).and_then(Value::as_i64).unwrap_or(0);
        total += count;
        series.push(json!({ "date": key, "count": count }));
        day = day.tomorrow().map_err(|e| ApiError::internal(e.to_string()))?;
    }
    Ok(json!({ "from": from.to_string(), "to": to.to_string(), "series": series, "totalCount": total }))
}

/// `getStatistics`: per user counts and sizes, then the totals.
pub async fn statistics(db: &mut imora_core::db::Db) -> ApiResult<Value> {
    let mut sql = Sql::default();
    sql.push(
        r#"select coalesce(json_agg(json_build_object(
            'userId', "userId", 'userName', "userName", 'photos', "photos", 'videos', "videos", 'usage', "usage",
            'usagePhotos', "usagePhotos", 'usageVideos', "usageVideos", 'quotaSizeInBytes', "quotaSizeInBytes") order by "createdAt"), '[]')::text
          from (select "user"."id" as "userId", "user"."name" as "userName", "user"."quotaSizeInBytes", "user"."createdAt",
            count(*) filter(where ("asset"."type" = 'IMAGE' and "asset"."visibility" != 'hidden')) as "photos",
            count(*) filter(where ("asset"."type" = 'VIDEO' and "asset"."visibility" != 'hidden')) as "videos",
            coalesce(sum("asset_exif"."fileSizeInByte") filter(where "asset"."libraryId" is null), 0)::bigint as "usage",
            coalesce(sum("asset_exif"."fileSizeInByte") filter(where ("asset"."libraryId" is null and "asset"."type" = 'IMAGE')), 0)::bigint as "usagePhotos",
            coalesce(sum("asset_exif"."fileSizeInByte") filter(where ("asset"."libraryId" is null and "asset"."type" = 'VIDEO')), 0)::bigint as "usageVideos"
          from "user" left join "asset" on "asset"."ownerId" = "user"."id" and "asset"."deletedAt" is null
          left join "asset_exif" on "asset_exif"."assetId" = "asset"."id" group by "user"."id") as stats"#,
    );
    let users: Vec<Value> = serde_json::from_str(&sql.text(db).await?.unwrap_or_else(|| "[]".into()))?;
    let sum = |key: &str| users.iter().map(|u| u[key].as_i64().unwrap_or(0)).sum::<i64>();
    Ok(json!({
        "photos": sum("photos"),
        "videos": sum("videos"),
        "usage": sum("usage"),
        "usagePhotos": sum("usagePhotos"),
        "usageVideos": sum("usageVideos"),
        "usageByUser": users}))
}

/// `getStorage`: the disk holding the library folder, as `fs.statfs` reports it.
pub fn storage(library: &std::path::Path) -> ApiResult<Value> {
    let (total, free, available) = disk_usage(library).map_err(|e| ApiError::internal(e.to_string()))?;
    let used = total - free;
    let percentage = format!("{:.2}", (used as f64 / total as f64) * 100.0).parse::<f64>().unwrap_or(0.0);
    Ok(json!({
        "diskAvailable": human_readable(available as f64, 1),
        "diskSize": human_readable(total as f64, 1),
        "diskUse": human_readable(used as f64, 1),
        "diskAvailableRaw": available,
        "diskSizeRaw": total,
        "diskUseRaw": used,
        "diskUsagePercentage": percentage}))
}

/// total, free and available bytes, from `statvfs`, counted in `f_frsize` blocks like Immich 3.3.
fn disk_usage(path: &std::path::Path) -> std::io::Result<(u64, u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut stats) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let block = stats.f_frsize as u64;
    Ok((stats.f_blocks as u64 * block, stats.f_bfree as u64 * block, stats.f_bavail as u64 * block))
}

/// `asHumanReadable`: binary units with `toFixed`, which rounds exact halves up.
pub fn human_readable(bytes: f64, precision: usize) -> String {
    const UNITS: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    let mut magnitude = 0;
    let mut remainder = bytes;
    while remainder >= 1024.0 && magnitude + 1 < UNITS.len() {
        magnitude += 1;
        remainder /= 1024.0;
    }
    let digits = if magnitude == 0 { 0 } else { precision };
    format!("{} {}", to_fixed(remainder, digits), UNITS[magnitude])
}

/// javascript's `Number.prototype.toFixed`.
fn to_fixed(value: f64, digits: usize) -> String {
    let scale = 10f64.powi(digits as i32);
    let scaled = value * scale;
    // an exact half rounds away from zero in javascript, rust rounds to even.
    if (scaled - scaled.trunc()).abs() == 0.5 {
        return format!("{:.digits$}", (scaled.trunc() + scaled.signum()) / scale);
    }
    format!("{value:.digits$}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_sizes_like_gallery() {
        assert_eq!(human_readable(0.0, 1), "0 B");
        assert_eq!(human_readable(1023.0, 1), "1023 B");
        assert_eq!(human_readable(1024.0, 1), "1.0 KiB");
        assert_eq!(human_readable(1536.0 * 1024.0, 1), "1.5 MiB");
        assert_eq!(human_readable(3.4 * 1024f64.powi(4), 1), "3.4 TiB");
        assert_eq!(to_fixed(0.25, 1), "0.3");
    }
}
