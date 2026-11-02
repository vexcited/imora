use std::collections::{HashMap, HashSet};

use jiff::{Timestamp, tz::TimeZone};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use imora_core::{
    auth::AuthContext,
    db::{
        Db, Executor,
        raw::{Sql, iso_sql},
    },
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    jobs::JobItem,
    state::AppState,
    system_config::SystemConfig,
};
use imora_js as js;

use crate::{queue, set_assets};

/// `CLEANUP_QUALITY_VERSION`, the pixel scores of `asset_quality`.
pub const QUALITY_VERSION: i64 = 1;
/// `CLEANUP_SCREENSHOT_VERSION`, its screenshot flag.
pub const SCREENSHOT_VERSION: i64 = 1;

const BURST_GAP_MS: i64 = 2000;
const BURST_CLIP_MAX_DISTANCE: f64 = 0.1;
const BURST_MAX_EXTENSIONS: usize = 10;
const BURST_WINDOW: usize = 2000;
const BURST_MAX_WINDOWS_PER_PAGE: usize = 8;
const MAX_IDS: usize = 1000;
const PAGE_DEFAULT: i64 = 100;
const PAGE_MAX: i64 = 500;
const SPACE_HOG_DEFAULT_MIN_SIZE: i64 = 104_857_600;

const QUEUES: [&str; 5] = ["rewind", "space_hogs", "bursts", "screenshots", "blurry"];
const COUNT_QUEUES: [&str; 5] = ["space_hogs", "bursts", "screenshots", "blurry", "duplicates"];
const LIST_QUEUES: [&str; 4] = ["space_hogs", "bursts", "screenshots", "blurry"];
const STRICTNESS: [&str; 3] = ["lenient", "balanced", "strict"];
const REASONS: [&str; 4] = ["all", "blurry", "dark", "bright"];
const TYPES: [&str; 3] = ["all", "image", "video"];
const DAYS_IN_MONTH: [i64; 12] = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

/// `MONTH_DAY_SQL` over `"asset"`, written exactly like the `asset_localMonthDay_idx` expression.
const MONTH_DAY: &str = r#"((extract(month from ("asset"."localDateTime" at time zone 'UTC')) * 100 + extract(day from ("asset"."localDateTime" at time zone 'UTC')))::smallint)"#;
/// the size of a live photo with its motion part.
const FILE_SIZE: &str = r#"coalesce("asset_exif"."fileSizeInByte", 0) + coalesce((select e2."fileSizeInByte" from asset_exif e2 where e2."assetId" = asset."livePhotoVideoId"), 0)"#;
/// `withCleanupScope`'s stack rule for the queues: unstacked, or the stack's primary.
const QUEUE_STACK: &str = r#"("asset"."stackId" is null or exists (select 1 as "one" from "stack" where "stack"."id" = "asset"."stackId" and "stack"."primaryAssetId" = "asset"."id"))"#;
const HIDE_FACES: &str = r#"not exists (select 1 as "one" from "asset_face" where "asset_face"."assetId" = "asset"."id" and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true)"#;
/// a keyset cursor's timestamp at full precision.
const CURSOR_T: &str = r#"to_char("asset"."localDateTime" at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')"#;

pub fn is_valid_month_day(month_day: i64) -> bool {
    let (month, day) = (month_day.div_euclid(100), month_day.rem_euclid(100));
    (1..=12).contains(&month) && day >= 1 && day <= DAYS_IN_MONTH[(month - 1) as usize]
}

fn all_month_days() -> impl Iterator<Item = i64> {
    DAYS_IN_MONTH.iter().enumerate().flat_map(|(m, days)| (1..=*days).map(move |d| (m as i64 + 1) * 100 + d))
}

/// `isValidTimeZone`: what `Intl.DateTimeFormat` takes, iana names in any case and utc offsets.
fn time_zone(name: &str) -> Option<TimeZone> {
    if name.is_empty() {
        return None;
    }
    if let Ok(zone) = TimeZone::get(name) {
        return Some(zone);
    }
    let bytes = name.as_bytes();
    let sign = match bytes.first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let digits = name[1..].replace(':', "");
    let colon = name[1..].contains(':');
    if !digits.bytes().all(|b| b.is_ascii_digit()) || !(digits.len() == 2 || digits.len() == 4) {
        return None;
    }
    if colon && (digits.len() != 4 || name.len() != 6 || bytes[3] != b':') {
        return None;
    }
    let hours: i32 = digits[..2].parse().ok()?;
    let minutes: i32 = if digits.len() == 4 { digits[2..].parse().ok()? } else { 0 };
    if hours > 23 || minutes > 59 {
        return None;
    }
    let offset = jiff::tz::Offset::from_seconds(sign * (hours * 3600 + minutes * 60)).ok()?;
    Some(TimeZone::fixed(offset))
}

/// `computeStreak`: consecutive days with a finished date, ending today or yesterday in `tz`.
fn streak(reviewed: &[Timestamp], tz: &TimeZone, now: Timestamp) -> i64 {
    let key = |at: Timestamp| at.to_zoned(tz.clone()).date();
    let days: HashSet<_> = reviewed.iter().map(|at| key(*at)).collect();
    let day = jiff::SignedDuration::from_secs(86_400);
    let mut cursor = now;
    if !days.contains(&key(cursor)) {
        cursor = cursor.saturating_sub(day).unwrap_or(cursor);
        if !days.contains(&key(cursor)) {
            return 0;
        }
    }
    let mut count = 0;
    while days.contains(&key(cursor)) {
        count += 1;
        cursor = match cursor.checked_sub(day) {
            Ok(previous) => previous,
            Err(_) => break,
        };
    }
    count
}

/// `z.uuid()`: any version, and the nil and max uuids.
fn is_uuid(value: &str) -> bool {
    if value == "00000000-0000-0000-0000-000000000000" || value == "ffffffff-ffff-ffff-ffff-ffffffffffff" {
        return true;
    }
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, &b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            14 => (b'1'..=b'8').contains(&b),
            19 => matches!(b, b'8' | b'9' | b'a' | b'b' | b'A' | b'B'),
            _ => b.is_ascii_hexdigit(),
        })
}

/// `isCleanupCursorTimestamp`: an iso string a `Date` reads back to the same second.
fn is_cursor_timestamp(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() < 20 || !value.ends_with('Z') || value.starts_with("0000") {
        return false;
    }
    let digits = |range: std::ops::Range<usize>| bytes[range].iter().all(u8::is_ascii_digit);
    let shape = digits(0..4)
        && bytes[4] == b'-'
        && digits(5..7)
        && bytes[7] == b'-'
        && digits(8..10)
        && bytes[10] == b'T'
        && digits(11..13)
        && bytes[13] == b':'
        && digits(14..16)
        && bytes[16] == b':'
        && digits(17..19);
    let fraction = &value[19..value.len() - 1];
    let fraction_ok = fraction.is_empty()
        || (fraction.starts_with('.')
            && (2..=7).contains(&fraction.len())
            && fraction[1..].bytes().all(|b| b.is_ascii_digit()));
    if !shape || !fraction_ok {
        return false;
    }
    let number = |range: std::ops::Range<usize>| value[range].parse::<i16>().unwrap_or(-1);
    let (month, day) = (number(5..7), number(8..10));
    let (hour, minute, second) = (number(11..13), number(14..16), number(17..19));
    (1..=12).contains(&month)
        && day >= 1
        && hour < 24
        && minute < 60
        && second < 60
        && jiff::civil::date(number(0..4), month as i8, 1).days_in_month() >= day as i8
}

const BASE64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn base64url_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..=chunk.len() {
            out.push(BASE64URL[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

/// node's lenient base64url decoding: either alphabet, other characters skipped, stopping at `=`.
fn base64url_decode(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let (mut buffer, mut bits) = (0u32, 0);
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        buffer = buffer << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    out
}

fn encode_cursor(values: Vec<Value>) -> String {
    base64url_encode(js::stringify(&json!({ "v": values })).as_bytes())
}

fn invalid_cursor() -> ApiError {
    ApiError::bad_request("Invalid cursor")
}

/// `decodeCursor`: `{ v: [...] }` of strings and numbers.
fn decode_cursor(raw: &str) -> ApiResult<Vec<Value>> {
    let text = String::from_utf8_lossy(&base64url_decode(raw)).into_owned();
    let parsed: Value = serde_json::from_str(&text).map_err(|_| invalid_cursor())?;
    match parsed.get("v") {
        Some(Value::Array(values)) if values.iter().all(|v| v.is_string() || v.is_number()) => Ok(values.clone()),
        _ => Err(invalid_cursor()),
    }
}

/// `decodeDateIdCursor`.
fn date_id_cursor(raw: &str) -> ApiResult<(String, String)> {
    let values = decode_cursor(raw)?;
    match values.as_slice() {
        [Value::String(date), Value::String(id)] if is_cursor_timestamp(date) && is_uuid(id) => {
            Ok((date.clone(), id.clone()))
        }
        _ => Err(invalid_cursor()),
    }
}

/// `decodeSizeIdCursor`.
fn size_id_cursor(raw: &str) -> ApiResult<(i64, String)> {
    let values = decode_cursor(raw)?;
    let size = values
        .first()
        .and_then(Value::as_f64)
        .filter(|n| n.fract() == 0.0 && *n >= 0.0 && *n <= 9_007_199_254_740_991.0);
    match (values.len(), size, values.get(1)) {
        (2, Some(size), Some(Value::String(id))) if is_uuid(id) => Ok((size as i64, id.clone())),
        _ => Err(invalid_cursor()),
    }
}

/// `z.coerce.number().int().refine(isValidMonthDay)` of a path parameter.
fn month_day(v: &mut Validator) -> i64 {
    match v.coerced_int("monthDay", i64::MIN) {
        Some(value) => {
            v.refine("monthDay", is_valid_month_day(value), "Invalid month/day");
            value
        }
        None => 0,
    }
}

/// `CleanupMonthDayParamDto`.
pub struct MonthDayParam {
    pub month_day: i64,
}

impl Dto for MonthDayParam {
    fn validate(v: &mut Validator) -> Self {
        Self { month_day: month_day(v) }
    }
}

/// `CleanupRewindYearParamDto`.
pub struct RewindYearParam {
    pub month_day: i64,
    pub year: i64,
}

impl Dto for RewindYearParam {
    fn validate(v: &mut Validator) -> Self {
        let month_day = month_day(v);
        let year = v.optional_coerced_int("year", 1800, 9999).unwrap_or_default();
        Self { month_day, year }
    }
}

/// `CleanupQueueParamDto`.
pub struct QueueParam {
    pub queue: String,
}

impl Dto for QueueParam {
    fn validate(v: &mut Validator) -> Self {
        Self { queue: v.enum_value("queue", &LIST_QUEUES) }
    }
}

/// `CleanupCountParamDto`.
pub struct CountParam {
    pub queue: String,
}

impl Dto for CountParam {
    fn validate(v: &mut Validator) -> Self {
        Self { queue: v.enum_value("queue", &COUNT_QUEUES) }
    }
}

/// `CleanupCalendarQueryDto`.
pub struct CalendarQuery {
    pub tz: String,
}

impl Dto for CalendarQuery {
    fn validate(v: &mut Validator) -> Self {
        let tz = v.string("tz");
        if !v.has_issues() {
            v.refine("tz", time_zone(&tz).is_some(), "Invalid IANA time zone");
        }
        Self { tz }
    }
}

/// `CleanupQueueQueryDto`.
pub struct QueueQuery {
    cursor: Option<String>,
    limit: Option<i64>,
    strictness: Option<String>,
    reason: Option<String>,
    hide_faces: Option<bool>,
    kind: Option<String>,
    min_size: Option<i64>,
}

impl Dto for QueueQuery {
    fn validate(v: &mut Validator) -> Self {
        Self {
            cursor: v.optional_string("cursor"),
            limit: v.optional_coerced_int("limit", 1, PAGE_MAX),
            strictness: v.optional_enum("strictness", &STRICTNESS),
            reason: v.optional_enum("reason", &REASONS),
            hide_faces: v.optional_stringbool("hideFaces"),
            kind: v.optional_enum("type", &TYPES),
            min_size: v.optional_coerced_int("minSize", 0, i64::MAX),
        }
    }
}

/// `ids`, `z.array(z.uuid()).max(1000)`, as the strings sent: gallery matches them against the
/// database's own spelling.
fn id_strings(v: &mut Validator, key: &str, optional: bool, min: usize) -> Vec<String> {
    let parsed = v.any_uuid_list(key, optional, min, MAX_IDS);
    match (parsed, v.raw_field(key)) {
        (Some(_), Some(Value::Array(items))) => items.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect(),
        _ => Vec::new(),
    }
}

/// javascript's `Number(value)` for a json value.
fn js_number(value: &Value) -> f64 {
    match value {
        Value::Null => 0.0,
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(text) => js::parse_number(text),
        Value::Array(items) => js::parse_number(&items.iter().map(js::to_string).collect::<Vec<_>>().join(",")),
        Value::Object(_) => f64::NAN,
    }
}

/// `CleanupCommitDto`.
pub struct Commit {
    queue: String,
    trash_ids: Vec<String>,
    favorite_ids: Vec<String>,
    keep_ids: Vec<String>,
    complete_month_day: Option<i64>,
}

impl Dto for Commit {
    fn validate(v: &mut Validator) -> Self {
        let queue = v.enum_value("queue", &QUEUES);
        let trash_ids = id_strings(v, "trashIds", true, 0);
        let favorite_ids = id_strings(v, "favoriteIds", true, 0);
        let keep_ids = id_strings(v, "keepIds", true, 0);
        let complete_month_day = v.raw_field("completeMonthDay").and_then(|value| {
            let number = js_number(&value);
            let path = v.path("completeMonthDay");
            if number.is_nan() || number.is_infinite() {
                let received = if number.is_nan() { "NaN" } else { "Infinity" };
                v.push_issue(json!({
                    "expected": "number",
                    "code": "invalid_type",
                    "received": received,
                    "path": path,
                    "message": format!("Invalid input: expected number, received {}", if number.is_nan() { "NaN" } else { "number" })}));
                return None;
            }
            if number.fract() != 0.0 {
                v.push_issue(json!({
                    "expected": "int",
                    "format": "safeint",
                    "code": "invalid_type",
                    "path": path,
                    "message": "Invalid input: expected int, received number"}));
                return None;
            }
            let value = number as i64;
            v.refine("completeMonthDay", is_valid_month_day(value), "Invalid month/day");
            Some(value)
        });
        Self { queue, trash_ids, favorite_ids, keep_ids, complete_month_day }
    }
}

/// `CleanupDecisionDeleteDto`.
pub struct DecisionDelete {
    queue: String,
    asset_ids: Vec<String>,
}

impl Dto for DecisionDelete {
    fn validate(v: &mut Validator) -> Self {
        Self { queue: v.enum_value("queue", &QUEUES), asset_ids: id_strings(v, "assetIds", false, 1) }
    }
}

/// `CleanupInSpacesDto`.
pub struct InSpaces {
    asset_ids: Vec<String>,
}

impl Dto for InSpaces {
    fn validate(v: &mut Validator) -> Self {
        Self { asset_ids: id_strings(v, "assetIds", false, 0) }
    }
}

/// `withCleanupScope` for one owner: not trashed, on the timeline or archived, online.
fn scope(user: &str) -> String {
    format!(
        r#""asset"."deletedAt" is null and "asset"."visibility" in ('timeline', 'archive') and "asset"."isOffline" = false and "asset"."ownerId" = {user}::uuid"#
    )
}

fn kept_for(user: &str, queue: &str) -> String {
    format!(
        r#"exists (select 1 as "one" from "cleanup_decision" where "cleanup_decision"."assetId" = "asset"."id" and "cleanup_decision"."userId" = {user}::uuid and "cleanup_decision"."queue" = '{queue}')"#
    )
}

/// `cleanupAssetColumns` as a json object, `extra` being more `'key', value` pairs.
fn asset_object(kept: &str, extra: &str) -> String {
    format!(
        r#"json_build_object('id', "asset"."id", 'type', "asset"."type", 'originalFileName', "asset"."originalFileName", 'localDateTime', {}, 'thumbhash', encode("asset"."thumbhash", 'base64'), 'width', coalesce("asset"."width", "asset_exif"."exifImageWidth"), 'height', coalesce("asset"."height", "asset_exif"."exifImageHeight"), 'duration', "asset"."duration", 'fileSize', {FILE_SIZE}, 'isFavorite', "asset"."isFavorite", 'inAlbum', exists (select 1 as "one" from "album_asset" inner join "album" on "album"."id" = "album_asset"."albumId" where "album_asset"."assetId" = "asset"."id" and "album"."deletedAt" is null), 'city', "asset_exif"."city", 'kept', {kept}{extra})::text"#,
        iso_sql(r#""asset"."localDateTime""#)
    )
}

/// the three Blurry predicates, never met by a screenshot, and the first reason an asset meets.
struct Blurry {
    blurry: String,
    dark: String,
    bright: String,
}

impl Blurry {
    fn new(strictness: &str) -> Self {
        let threshold = match strictness {
            "lenient" => 25,
            "strict" => 110,
            _ => 60,
        };
        let photo = r#"not asset_quality."isScreenshot""#;
        Self {
            blurry: format!("({photo} and asset_quality.sharpness < {threshold}::real)"),
            dark: format!(
                r#"({photo} and asset_quality.brightness < 35::real and asset_quality."clippedDark" > 0.5::real)"#
            ),
            bright: format!(r#"({photo} and asset_quality."clippedBright" > 0.4::real)"#),
        }
    }

    fn reason(&self) -> String {
        format!(
            "case when {} then 'blurry' when {} then 'dark' when {} then 'bright' else null end",
            self.blurry, self.dark, self.bright
        )
    }

    fn filter(&self, reason: &str) -> String {
        match reason {
            "blurry" => self.blurry.clone(),
            "dark" => self.dark.clone(),
            "bright" => self.bright.clone(),
            _ => format!("({} or {} or {})", self.blurry, self.dark, self.bright),
        }
    }
}

fn parse_object(text: Option<&String>) -> ApiResult<Map<String, Value>> {
    let text = text.ok_or_else(|| ApiError::internal("missing cleanup row"))?;
    match serde_json::from_str(text).map_err(ApiError::internal)? {
        Value::Object(map) => Ok(map),
        _ => Err(ApiError::internal("cleanup row is not an object")),
    }
}

/// a `reason` of null is left out, like gallery's `reason ?? undefined`.
fn drop_null_reason(mut row: Map<String, Value>) -> Value {
    if row.get("reason").is_some_and(Value::is_null) {
        row.remove("reason");
    }
    Value::Object(row)
}

async fn first_row(db: &mut dyn Executor, sql: Sql) -> ApiResult<Vec<Option<String>>> {
    Ok(sql.text_rows(db).await?.into_iter().next().unwrap_or_default())
}

fn number(cell: Option<&Option<String>>) -> i64 {
    cell.and_then(|c| c.as_deref()).and_then(|text| text.parse::<f64>().ok()).map_or(0, |n| n as i64)
}

async fn totals(db: &mut dyn Executor, sql: Sql) -> ApiResult<Value> {
    let row = first_row(db, sql).await?;
    Ok(json!({ "count": number(row.first()), "bytes": number(row.get(1)) }))
}

/// `getTrashTotals`.
pub async fn trash(db: &mut Db, auth: &AuthContext) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let user = sql.param(auth.user.id);
    sql.push(&format!(
        r#"select count(*)::text, coalesce(sum("asset_exif"."fileSizeInByte"), 0)::text from "asset" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where "asset"."ownerId" = {user}::uuid and "asset"."deletedAt" is not null and "asset"."status" = 'trashed'"#
    ));
    totals(db, sql).await
}

/// `CleanupService.getCalendar`.
pub async fn calendar(db: &mut Db, auth: &AuthContext, query: CalendarQuery) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let user = sql.param(auth.user.id);
    sql.push(&format!(
        r#"select {MONTH_DAY}::text as "monthDay", count(*)::text as "assetCount" from "asset" where {} group by 1"#,
        scope(&user)
    ));
    let counts: HashMap<i64, i64> =
        sql.text_rows(db).await?.iter().map(|row| (number(row.first()), number(row.get(1)))).collect();

    let mut sql = Sql::default();
    let user = sql.param(auth.user.id);
    sql.push(&format!(
        r#"select "monthDay"::text, {}, (extract(epoch from "reviewedAt") * 1000000)::bigint::text from "cleanup_day_review" where "userId" = {user}::uuid"#,
        iso_sql(r#""reviewedAt""#)
    ));
    let reviews: Vec<(i64, String, Timestamp)> = sql
        .text_rows(db)
        .await?
        .into_iter()
        .map(|row| {
            let micros = number(row.get(2));
            let at = Timestamp::from_microsecond(micros).unwrap_or(Timestamp::UNIX_EPOCH);
            (number(row.first()), row.get(1).cloned().flatten().unwrap_or_default(), at)
        })
        .collect();
    let reviewed: HashMap<i64, &String> = reviews.iter().map(|(day, iso, _)| (*day, iso)).collect();

    let days: Vec<Value> = all_month_days()
        .map(|day| {
            json!({
                "monthDay": day,
                "assetCount": counts.get(&day).copied().unwrap_or(0),
                "reviewedAt": reviewed.get(&day).map_or(Value::Null, |iso| Value::from(iso.as_str())),
            })
        })
        .collect();
    let days_reviewed =
        all_month_days().filter(|day| reviewed.contains_key(day) && counts.get(day).is_some_and(|c| *c > 0)).count();
    let tz = time_zone(&query.tz).unwrap_or(TimeZone::UTC);
    let at: Vec<Timestamp> = reviews.iter().map(|(_, _, at)| *at).collect();
    Ok(json!({ "days": days, "daysReviewed": days_reviewed, "streak": streak(&at, &tz, Timestamp::now()) }))
}

/// `getRewindYears`.
pub async fn rewind_years(db: &mut Db, auth: &AuthContext, param: MonthDayParam) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let user = sql.param(auth.user.id);
    sql.push(&format!(
        r#"select extract(year from ("asset"."localDateTime" at time zone 'UTC'))::int::text as "year", count(*)::text as "count" from "asset" where {MONTH_DAY} = {} and {} group by 1 order by 1 desc"#,
        param.month_day,
        scope(&user)
    ));
    let years: Vec<Value> = sql
        .text_rows(db)
        .await?
        .iter()
        .map(|row| json!({ "year": number(row.first()), "count": number(row.get(1)) }))
        .collect();
    Ok(json!({ "years": years }))
}

/// `getRewindAssets`: `reason` is the Blurry queue's at its default strictness.
pub async fn rewind_assets(db: &mut Db, auth: &AuthContext, param: RewindYearParam) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let user = sql.param(auth.user.id);
    let reason = Blurry::new("balanced").reason();
    sql.push(&format!(
        r#"select {} from "asset" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id" left join "asset_quality" on "asset_quality"."assetId" = "asset"."id" where {MONTH_DAY} = {} and extract(year from ("asset"."localDateTime" at time zone 'UTC')) = {} and {} order by "asset"."localDateTime", "asset"."id""#,
        asset_object(&kept_for(&user, "rewind"), &format!(", 'reason', {reason}")),
        param.month_day,
        param.year,
        scope(&user)
    ));
    let mut assets = Vec::new();
    for row in sql.text_rows(db).await? {
        assets.push(drop_null_reason(parse_object(row.first().and_then(Option::as_ref))?));
    }
    Ok(json!({ "assets": assets }))
}

/// `getAnalysedPercent`, floored so it only reads 100 once everything is analysed.
async fn analysed_percent(db: &mut Db, user_id: Uuid, images_only: bool) -> ApiResult<f64> {
    let mut sql = Sql::default();
    let user = sql.param(user_id);
    let images = if images_only { r#" and "asset"."type" = 'IMAGE'"# } else { "" };
    sql.push(&format!(
        r#"select count(*)::text as "total", count("asset"."id") filter (where (("asset_job_status_gallery"."qualityAnalyzedAt" is not null and "asset_quality"."version" >= {QUALITY_VERSION} and "asset_quality"."screenshotVersion" >= {SCREENSHOT_VERSION}) or ("asset"."type" = 'IMAGE' and "asset"."thumbhash" is null)))::text as "analysed" from "asset" left join "asset_job_status_gallery" on "asset_job_status_gallery"."assetId" = "asset"."id" left join "asset_quality" on "asset_quality"."assetId" = "asset"."id" where {}{images}"#,
        scope(&user)
    ));
    let row = first_row(db, sql).await?;
    let (total, analysed) = (number(row.first()), number(row.get(1)));
    if total == 0 {
        return Ok(100.0);
    }
    Ok((analysed as f64 / total as f64 * 100.0).floor())
}

/// the filters of a space hogs page or count.
fn space_hog_filters(sql: &mut Sql, user: &str, kind: &str, min_size: i64) -> String {
    let min = sql.param(min_size);
    let mut filters = format!(
        r#""asset_exif"."fileSizeInByte" is not null and "asset_exif"."fileSizeInByte" >= {min}::bigint and {} and {QUEUE_STACK} and not {}"#,
        scope(user),
        kept_for(user, "space_hogs")
    );
    match kind {
        "image" => filters.push_str(r#" and "asset"."type" = 'IMAGE'"#),
        "video" => filters.push_str(r#" and "asset"."type" = 'VIDEO'"#),
        _ => {}
    }
    filters
}

fn blurry_filters(user: &str, blurry: &Blurry, reason: &str, hide_faces: bool) -> String {
    let mut filters = format!(
        r#""asset"."type" = 'IMAGE' and {} and {} and {QUEUE_STACK} and not {}"#,
        blurry.filter(reason),
        scope(user),
        kept_for(user, "blurry")
    );
    if hide_faces {
        filters.push_str(&format!(" and {HIDE_FACES}"));
    }
    filters
}

/// `CleanupService.getQueueCount`.
pub async fn count(db: &mut Db, auth: &AuthContext, param: CountParam, query: QueueQuery) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let user = sql.param(auth.user.id);
    let sum = format!(r#"count(*)::text, coalesce(sum({FILE_SIZE}), 0)::text"#);
    let from_exif = r#"from "asset" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id""#;
    let from_quality = r#"from "asset" inner join "asset_quality" on "asset_quality"."assetId" = "asset"."id" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id""#;
    match param.queue.as_str() {
        "duplicates" => {
            sql.push(&format!(
                r#"with "g" as (select "asset"."duplicateId", sum(coalesce("asset_exif"."fileSizeInByte", 0)) - max(coalesce("asset_exif"."fileSizeInByte", 0)) as "reclaim" from "asset" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where "asset"."ownerId" = {user}::uuid and "asset"."duplicateId" is not null and "asset"."deletedAt" is null and "asset"."visibility" in ('archive', 'timeline') and "asset"."stackId" is null group by "asset"."duplicateId" having count("asset"."id") > 1) select count(*)::text, coalesce(sum("reclaim"), 0)::text from "g""#
            ));
            totals(db, sql).await
        }
        "bursts" => {
            let order = r#"order by "asset"."localDateTime", "asset"."id""#;
            sql.push(&format!(
                r#"with "ordered" as (select "asset"."id" as "id", "asset"."localDateTime" as "t", "asset_exif"."autoStackId" as "s", coalesce("asset_exif"."fileSizeInByte", 0) as "size", lag("asset"."localDateTime") over ({order}) as "prevT", lag("asset_exif"."autoStackId") over ({order}) as "prevS", lead("asset"."localDateTime") over ({order}) as "nextT", lead("asset_exif"."autoStackId") over ({order}) as "nextS" from "asset" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where "asset"."type" = 'IMAGE' and "asset"."stackId" is null and not {} and {}), "flagged" as (select "ordered"."id", "ordered"."t", "ordered"."size", case when "prevT" is null or "t" - "prevT" > interval '2 seconds' or "prevS" is distinct from "s" then 1 else 0 end as "brk", case when "nextT" is null or "nextT" - "t" > interval '2 seconds' or "nextS" is distinct from "s" then 1 else 0 end as "lastInGroup" from "ordered"), "grouped" as (select "flagged"."id", "flagged"."size", sum("brk") over (order by "t", "id") as "grp" from "flagged" where not ("brk" = 1 and "lastInGroup" = 1)), "sized" as (select "grouped"."grp", count("grouped"."id") as "n", sum("grouped"."size") as "total", max("grouped"."size") as "mx" from "grouped" group by "grouped"."grp" having count("grouped"."id") >= 2) select count(*)::text, coalesce(sum("total" - "mx"), 0)::text from "sized""#,
                kept_for(&user, "bursts"),
                scope(&user)
            ));
            totals(db, sql).await
        }
        "space_hogs" => {
            let filters = space_hog_filters(
                &mut sql,
                &user,
                query.kind.as_deref().unwrap_or("all"),
                query.min_size.unwrap_or(SPACE_HOG_DEFAULT_MIN_SIZE),
            );
            sql.push(&format!("select {sum} {from_exif} where {filters}"));
            totals(db, sql).await
        }
        queue => {
            let filters = if queue == "screenshots" {
                format!(
                    r#""asset_quality"."isScreenshot" = true and {} and {QUEUE_STACK} and not {}"#,
                    scope(&user),
                    kept_for(&user, "screenshots")
                )
            } else {
                let blurry = Blurry::new(query.strictness.as_deref().unwrap_or("balanced"));
                blurry_filters(
                    &user,
                    &blurry,
                    query.reason.as_deref().unwrap_or("all"),
                    query.hide_faces.unwrap_or(true),
                )
            };
            sql.push(&format!("select {sum} {from_quality} where {filters}"));
            let mut result = totals(db, sql).await?;
            let percent = analysed_percent(db, auth.user.id, queue == "blurry").await?;
            result["analysedPercent"] = js::number_value(percent);
            Ok(result)
        }
    }
}

/// `CleanupService.getQueue`.
pub async fn page(db: &mut Db, auth: &AuthContext, param: QueueParam, query: QueueQuery) -> ApiResult<Value> {
    let limit = query.limit.unwrap_or(PAGE_DEFAULT);
    if param.queue == "bursts" {
        let cursor = query.cursor.as_deref().map(date_id_cursor).transpose()?;
        return bursts(db, auth.user.id, cursor, limit as usize).await;
    }

    let mut sql = Sql::default();
    let user = sql.param(auth.user.id);
    let (rows, next) = match param.queue.as_str() {
        "space_hogs" => {
            let cursor = query.cursor.as_deref().map(size_id_cursor).transpose()?;
            let mut filters = space_hog_filters(
                &mut sql,
                &user,
                query.kind.as_deref().unwrap_or("all"),
                query.min_size.unwrap_or(SPACE_HOG_DEFAULT_MIN_SIZE),
            );
            if let Some((size, id)) = cursor {
                let (size, id) = (sql.param(size), sql.param(id));
                filters.push_str(&format!(
                    r#" and ("asset_exif"."fileSizeInByte" < {size}::bigint or ("asset_exif"."fileSizeInByte" = {size}::bigint and "asset"."id" < {id}::uuid))"#
                ));
            }
            sql.push(&format!(
                r#"select {}, "asset_exif"."fileSizeInByte"::text, "asset"."id"::text from "asset" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where {filters} order by "asset_exif"."fileSizeInByte" desc, "asset"."id" desc limit {}"#,
                asset_object("false", ""),
                limit + 1
            ));
            let rows = sql.text_rows(db).await?;
            let next = (rows.len() > limit as usize).then(|| {
                let last = &rows[limit as usize - 1];
                vec![Value::from(number(last.get(1))), Value::from(last.get(2).cloned().flatten().unwrap_or_default())]
            });
            (rows, next)
        }
        queue => {
            let cursor = query.cursor.as_deref().map(date_id_cursor).transpose()?;
            let (object, from, mut filters) = if queue == "screenshots" {
                (
                    asset_object("false", ""),
                    r#"from "asset" inner join "asset_quality" on "asset_quality"."assetId" = "asset"."id" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id""#,
                    format!(
                        r#""asset_quality"."isScreenshot" = true and {} and {QUEUE_STACK} and not {}"#,
                        scope(&user),
                        kept_for(&user, "screenshots")
                    ),
                )
            } else {
                let blurry = Blurry::new(query.strictness.as_deref().unwrap_or("balanced"));
                (
                    asset_object(
                        "false",
                        &format!(r#", 'sharpness', "asset_quality"."sharpness", 'reason', {}"#, blurry.reason()),
                    ),
                    r#"from "asset" inner join "asset_quality" on "asset_quality"."assetId" = "asset"."id" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id""#,
                    blurry_filters(
                        &user,
                        &blurry,
                        query.reason.as_deref().unwrap_or("all"),
                        query.hide_faces.unwrap_or(true),
                    ),
                )
            };
            if let Some((date, id)) = cursor {
                let (date, id) = (sql.param(date), sql.param(id));
                filters.push_str(&format!(
                    r#" and ("asset"."localDateTime", "asset"."id") < ({date}::timestamptz, {id}::uuid)"#
                ));
            }
            sql.push(&format!(
                r#"select {object}, {CURSOR_T}, "asset"."id"::text {from} where {filters} order by "asset"."localDateTime" desc, "asset"."id" desc limit {}"#,
                limit + 1
            ));
            let rows = sql.text_rows(db).await?;
            let next = (rows.len() > limit as usize).then(|| {
                let last = &rows[limit as usize - 1];
                vec![
                    Value::from(last.get(1).cloned().flatten().unwrap_or_default()),
                    Value::from(last.get(2).cloned().flatten().unwrap_or_default()),
                ]
            });
            (rows, next)
        }
    };

    let mut items = Vec::new();
    for row in rows.iter().take(limit as usize) {
        items.push(drop_null_reason(parse_object(row.first().and_then(Option::as_ref))?));
    }
    Ok(json!({ "items": items, "groups": [], "nextCursor": next.map(encode_cursor) }))
}

#[derive(Clone)]
struct BurstRow {
    id: String,
    /// `localDateTime` in milliseconds, for the gap maths.
    ms: i64,
    /// the full precision timestamp, the only safe cursor value.
    cursor_t: String,
    auto_stack_id: Option<String>,
    sharpness: Option<f64>,
    file_size: i64,
}

/// `getBurstWindow`: up to `BURST_WINDOW` unstacked images after the cursor, oldest first.
async fn burst_window(db: &mut Db, user_id: Uuid, after: Option<&(String, String)>) -> ApiResult<Vec<BurstRow>> {
    let mut sql = Sql::default();
    let user = sql.param(user_id);
    let mut filters = format!(
        r#""asset"."type" = 'IMAGE' and "asset"."stackId" is null and {} and not {}"#,
        scope(&user),
        kept_for(&user, "bursts")
    );
    if let Some((date, id)) = after {
        let (date, id) = (sql.param(date), sql.param(id));
        filters
            .push_str(&format!(r#" and ("asset"."localDateTime", "asset"."id") > ({date}::timestamptz, {id}::uuid)"#));
    }
    sql.push(&format!(
        r#"select "asset"."id"::text, floor(extract(epoch from "asset"."localDateTime") * 1000)::bigint::text, {CURSOR_T}, "asset_exif"."autoStackId", "asset_quality"."sharpness"::text, coalesce("asset_exif"."fileSizeInByte", 0)::text from "asset" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id" left join "asset_quality" on "asset_quality"."assetId" = "asset"."id" where {filters} order by "asset"."localDateTime" asc, "asset"."id" asc limit {BURST_WINDOW}"#
    ));
    Ok(sql
        .text_rows(db)
        .await?
        .into_iter()
        .map(|row| {
            let text = |i: usize| row.get(i).cloned().flatten();
            BurstRow {
                id: text(0).unwrap_or_default(),
                ms: number(row.get(1)),
                cursor_t: text(2).unwrap_or_default(),
                auto_stack_id: text(3),
                sharpness: text(4).and_then(|s| s.parse().ok()),
                file_size: number(row.get(5)),
            }
        })
        .collect())
}

struct Window {
    rows: Vec<BurstRow>,
    reached_end: bool,
    lookahead: Option<Vec<BurstRow>>,
}

/// `fetchBurstWindow`: a window, extended while its edge falls inside a burst. a probe that finds a
/// real gap is exactly the next window, handed back as `lookahead`.
async fn fetch_burst_window(
    db: &mut Db,
    user: Uuid,
    after: Option<&(String, String)>,
    lookahead: Option<Vec<BurstRow>>,
    queries: &mut usize,
) -> ApiResult<Window> {
    let mut window = match lookahead {
        Some(rows) => rows,
        None => {
            *queries += 1;
            burst_window(db, user, after).await?
        }
    };
    if window.len() < BURST_WINDOW {
        return Ok(Window { rows: window, reached_end: true, lookahead: None });
    }
    for _ in 0..BURST_MAX_EXTENSIONS {
        let last = window[window.len() - 1].clone();
        *queries += 1;
        let fetched = burst_window(db, user, Some(&(last.cursor_t.clone(), last.id.clone()))).await?;
        let fetched_len = fetched.len();
        let more: Vec<BurstRow> = fetched.into_iter().filter(|row| row.id != last.id).collect();
        if more.is_empty() {
            return Ok(Window { rows: window, reached_end: fetched_len < BURST_WINDOW, lookahead: None });
        }
        if more[0].ms - last.ms > BURST_GAP_MS {
            return Ok(Window { rows: window, reached_end: false, lookahead: Some(more) });
        }
        window.extend(more);
        if fetched_len < BURST_WINDOW {
            return Ok(Window { rows: window, reached_end: true, lookahead: None });
        }
    }
    Ok(Window { rows: window, reached_end: false, lookahead: None })
}

/// `groupBursts`: runs of photos under two seconds apart with the same burst id, two or more.
fn group_bursts(rows: &[BurstRow]) -> Vec<(&'static str, Vec<BurstRow>)> {
    let mut groups: Vec<Vec<BurstRow>> = Vec::new();
    let mut current: Vec<BurstRow> = Vec::new();
    for row in rows {
        let split = current
            .last()
            .is_none_or(|prev| row.ms - prev.ms > BURST_GAP_MS || prev.auto_stack_id != row.auto_stack_id);
        if split {
            if !current.is_empty() {
                groups.push(std::mem::take(&mut current));
            }
            current.push(row.clone());
        } else {
            current.push(row.clone());
        }
    }
    if !current.is_empty() {
        groups.push(current);
    }
    groups
        .into_iter()
        .filter(|group| group.len() >= 2)
        .map(|group| {
            let source = if group[0].auto_stack_id.as_deref().is_some_and(|id| !id.is_empty()) {
                "burstId"
            } else {
                "timeWindow"
            };
            (source, group)
        })
        .collect()
}

/// `suggestKeep`: the sharpest, then the largest, then the earliest.
fn suggest_keep(group: &[BurstRow]) -> String {
    let mut sorted: Vec<&BurstRow> = group.iter().collect();
    sorted.sort_by(|a, b| {
        let sharp = b.sharpness.unwrap_or(-1.0) - a.sharpness.unwrap_or(-1.0);
        let size = (b.file_size - a.file_size) as f64;
        let time = (a.ms - b.ms) as f64;
        let value = if sharp != 0.0 && !sharp.is_nan() {
            sharp
        } else if size != 0.0 {
            size
        } else {
            time
        };
        value.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    sorted[0].id.clone()
}

/// `getBurstClipDistances`: each photo's clip distance to its group's first photo.
async fn clip_distances(db: &mut Db, groups: &[&Vec<BurstRow>]) -> ApiResult<HashMap<String, f64>> {
    let (mut ids, mut firsts) = (Vec::new(), Vec::new());
    for group in groups {
        let Some(first) = group.first() else { continue };
        for row in group.iter() {
            ids.push(row.id.clone());
            firsts.push(first.id.clone());
        }
    }
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut sql = Sql::default();
    let (ids, firsts) = (sql.param(format!("{{{}}}", ids.join(","))), sql.param(format!("{{{}}}", firsts.join(","))));
    sql.push(&format!(
        r#"select p.id::text, (a.embedding <=> b.embedding)::text as d from unnest({ids}::uuid[], {firsts}::uuid[]) as p(id, first) join smart_search a on a."assetId" = p.id join smart_search b on b."assetId" = p.first"#
    ));
    Ok(sql
        .text_rows(db)
        .await?
        .into_iter()
        .filter_map(|row| {
            let id = row.first().cloned().flatten()?;
            let distance = row.get(1).cloned().flatten()?.parse().ok()?;
            Some((id, distance))
        })
        .collect())
}

/// `getCleanupAssets`: the asset rows of a bursts page.
async fn cleanup_assets(db: &mut Db, user_id: Uuid, ids: &[String]) -> ApiResult<HashMap<String, Value>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut sql = Sql::default();
    let user = sql.param(user_id);
    let list = sql.param(format!("{{{}}}", ids.join(",")));
    sql.push(&format!(
        r#"select {}, "asset"."id"::text from "asset" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where "asset"."id" = any({list}::uuid[]) and {} and {QUEUE_STACK}"#,
        asset_object(&kept_for(&user, "bursts"), ""),
        scope(&user)
    ));
    let mut found = HashMap::new();
    for row in sql.text_rows(db).await? {
        let id = row.get(1).cloned().flatten().unwrap_or_default();
        found.insert(id, Value::Object(parse_object(row.first().and_then(Option::as_ref))?));
    }
    Ok(found)
}

/// `getBurstQueue`: whole groups only, at most `BURST_MAX_WINDOWS_PER_PAGE` windows a page.
async fn bursts(db: &mut Db, user: Uuid, cursor: Option<(String, String)>, limit: usize) -> ApiResult<Value> {
    let mut after = cursor;
    let mut groups: Vec<(&'static str, Vec<BurstRow>)> = Vec::new();
    let mut next: Option<(String, String)> = None;
    let mut reached_end = false;
    let mut lookahead: Option<Vec<BurstRow>> = None;
    let mut queries = 0;

    while groups.len() < limit {
        if queries >= BURST_MAX_WINDOWS_PER_PAGE {
            break;
        }
        let fetched = fetch_burst_window(db, user, after.as_ref(), lookahead.take(), &mut queries).await?;
        lookahead = fetched.lookahead;
        let window = fetched.rows;
        if window.is_empty() {
            reached_end = true;
            break;
        }

        let raw = group_bursts(&window);
        let time_window: Vec<&Vec<BurstRow>> =
            raw.iter().filter(|(source, _)| *source == "timeWindow").map(|(_, group)| group).collect();
        let distances = if time_window.is_empty() { HashMap::new() } else { clip_distances(db, &time_window).await? };
        let valid = raw.into_iter().filter(|(source, group)| {
            *source != "timeWindow"
                || group.iter().all(|row| distances.get(&row.id).is_some_and(|d| *d <= BURST_CLIP_MAX_DISTANCE))
        });

        let mut hit_limit = false;
        for group in valid {
            let last = &group.1[group.1.len() - 1];
            next = Some((last.cursor_t.clone(), last.id.clone()));
            groups.push(group);
            if groups.len() >= limit {
                hit_limit = true;
                break;
            }
        }
        if hit_limit {
            break;
        }

        let last = &window[window.len() - 1];
        after = Some((last.cursor_t.clone(), last.id.clone()));
        next = after.clone();
        if fetched.reached_end {
            reached_end = true;
            break;
        }
    }

    let ids: Vec<String> = groups.iter().flat_map(|(_, group)| group.iter().map(|row| row.id.clone())).collect();
    let hydrated = cleanup_assets(db, user, &ids).await?;
    let mut out = Vec::new();
    for (source, group) in &groups {
        let assets: Vec<BurstRow> = group.iter().filter(|row| hydrated.contains_key(&row.id)).cloned().collect();
        if assets.len() < 2 {
            continue;
        }
        out.push(json!({
            "groupId": assets[0].id,
            "source": source,
            "assets": assets.iter().map(|row| hydrated[&row.id].clone()).collect::<Vec<_>>(),
            "suggestedKeepId": suggest_keep(&assets),
        }));
    }
    let next_cursor = match next {
        Some((date, id)) if !reached_end => Value::from(encode_cursor(vec![date.into(), id.into()])),
        _ => Value::Null,
    };
    Ok(json!({ "items": [], "groups": out, "nextCursor": next_cursor }))
}

fn unique(ids: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.into_iter().filter(|id| seen.insert(id.clone())).collect()
}

/// `CleanupService.commit`: ids the caller cannot act on are skipped, the rest are trashed, favorited
/// and kept, and the date may be marked reviewed.
pub async fn commit(state: &AppState, auth: &AuthContext, dto: Commit) -> ApiResult<Value> {
    let mut db = state.db();
    let user_id = auth.user.id;
    let user_text = user_id.to_string();
    let trash_ids = unique(dto.trash_ids);
    let trash_set: HashSet<&String> = trash_ids.iter().collect();
    let favorite_ids: Vec<String> = unique(dto.favorite_ids).into_iter().filter(|id| !trash_set.contains(id)).collect();
    let keep_ids: Vec<String> = unique(dto.keep_ids).into_iter().filter(|id| !trash_set.contains(id)).collect();
    let all = unique(trash_ids.iter().chain(&favorite_ids).chain(&keep_ids).cloned());

    let mut rows: HashMap<String, (String, bool, String, bool)> = HashMap::new();
    if !all.is_empty() {
        let mut sql = Sql::default();
        let list = sql.param(format!("{{{}}}", all.join(",")));
        sql.push(&format!(
            r#"select "asset"."id"::text, "asset"."ownerId"::text, ("asset"."deletedAt" is not null)::text, "asset"."visibility"::text, "asset"."isOffline"::text from "asset" where "asset"."id" = any({list}::uuid[])"#
        ));
        for row in sql.text_rows(&mut db).await? {
            let text = |i: usize| row.get(i).cloned().flatten().unwrap_or_default();
            rows.insert(text(0), (text(1), text(2) == "true", text(3), text(4) == "true"));
        }
    }

    let mut skipped: Vec<(String, &'static str)> = Vec::new();
    let mut partition = |ids: &[String]| -> Vec<String> {
        ids.iter()
            .filter(|id| {
                let reason = match rows.get(*id) {
                    None => Some("not_found"),
                    Some((owner, _, _, _)) if *owner != user_text => Some("not_found"),
                    Some((_, true, _, _)) => Some("already_trashed"),
                    Some((_, _, visibility, offline))
                        if !matches!(visibility.as_str(), "timeline" | "archive") || *offline =>
                    {
                        Some("out_of_scope")
                    }
                    _ => None,
                };
                match reason {
                    None => true,
                    Some(reason) => {
                        if skipped.iter().all(|(skip, _)| skip != *id) {
                            skipped.push(((*id).clone(), reason));
                        }
                        false
                    }
                }
            })
            .cloned()
            .collect()
    };
    let trash = partition(&trash_ids);
    let favorite = partition(&favorite_ids);
    let keep = partition(&keep_ids);

    if !trash.is_empty() {
        // with the trash off there is nothing to restore from, so the delete is permanent.
        let force = !SystemConfig::load_cached(&mut db).await?.trash.enabled;
        let ids: Vec<Uuid> = trash.iter().filter_map(|id| id.parse().ok()).collect();
        set_assets(
            &mut db,
            &ids,
            &[
                ("deletedAt", Some(js::iso(Timestamp::now())), "::timestamptz"),
                ("status", Some(if force { "deleted" } else { "trashed" }.into()), "::assets_status_enum"),
            ],
        )
        .await?;
        if force {
            queue(state, vec![JobItem::new("AssetEmptyTrash", json!({}))]).await?;
        } else {
            imora_core::socket::events::assets_trashed(state, user_id, &ids);
            imora_core::stacks::promote_trashed_covers(&mut db, &ids).await?;
        }
    }

    let keep_all = unique(favorite.iter().chain(&keep).cloned());
    if !favorite.is_empty() || !keep_all.is_empty() || dto.complete_month_day.is_some() {
        let reviewed_at = js::iso(Timestamp::now());
        let mut tx = db.transaction().await?;
        if !favorite.is_empty() {
            let mut sql = Sql::default();
            let (user, list) = (sql.param(user_id), sql.param(format!("{{{}}}", favorite.join(","))));
            sql.push(&format!(
                r#"insert into "asset_favorite" ("userId", "assetId") select {user}::uuid, unnest({list}::uuid[]) on conflict do nothing returning "assetId"::text"#
            ));
            let changed: Vec<String> =
                sql.text_rows(&mut tx).await?.into_iter().filter_map(|row| row.into_iter().next().flatten()).collect();
            // clients older than the favorites sync stream notice the change by the owned asset's `updatedAt`.
            if !changed.is_empty() {
                let mut sql = Sql::default();
                let (user, list) = (sql.param(user_id), sql.param(format!("{{{}}}", changed.join(","))));
                sql.push(&format!(
                    r#"update "asset" set "updatedAt" = clock_timestamp() where "ownerId" = {user}::uuid and "id" = any({list}::uuid[])"#
                ));
                sql.execute(&mut tx).await?;
            }
        }
        if !keep_all.is_empty() {
            let mut sql = Sql::default();
            let (user, queue, list) =
                (sql.param(user_id), sql.param(&dto.queue), sql.param(format!("{{{}}}", keep_all.join(","))));
            sql.push(&format!(
                r#"insert into "cleanup_decision" ("userId", "queue", "assetId", "decision") select {user}::uuid, {queue}::varchar, unnest({list}::uuid[]), 'keep' on conflict ("userId", "queue", "assetId") do nothing"#
            ));
            sql.execute(&mut tx).await?;
        }
        if let Some(month_day) = dto.complete_month_day {
            let mut sql = Sql::default();
            let (user, day, at) = (sql.param(user_id), sql.param(month_day), sql.param(&reviewed_at));
            sql.push(&format!(
                r#"insert into "cleanup_day_review" ("userId", "monthDay", "reviewedAt") values ({user}::uuid, {day}::smallint, {at}::timestamptz) on conflict ("userId", "monthDay") do update set "reviewedAt" = "excluded"."reviewedAt""#
            ));
            sql.execute(&mut tx).await?;
        }
        tx.commit().await?;
    }

    let skipped: Vec<Value> = skipped.into_iter().map(|(id, reason)| json!({ "id": id, "reason": reason })).collect();
    Ok(json!({ "trashed": trash, "favorited": favorite.len(), "kept": keep_all.len(), "skipped": skipped }))
}

/// `deleteDecisions`: the keeps of these assets in this queue are undone.
pub async fn delete_decisions(db: &mut Db, auth: &AuthContext, dto: DecisionDelete) -> ApiResult<()> {
    let mut sql = Sql::default();
    let (user, queue, list) =
        (sql.param(auth.user.id), sql.param(&dto.queue), sql.param(format!("{{{}}}", dto.asset_ids.join(","))));
    sql.push(&format!(
        r#"delete from "cleanup_decision" where "userId" = {user}::uuid and "queue" = {queue}::varchar and "assetId" = any({list}::uuid[])"#
    ));
    sql.execute(db).await?;
    Ok(())
}

/// `getAssetsInSpaces`: the caller's assets a shared space holds, and those of an external library.
pub async fn in_spaces(db: &mut Db, auth: &AuthContext, dto: InSpaces) -> ApiResult<Value> {
    if dto.asset_ids.is_empty() {
        return Ok(json!({ "assetIds": [], "externalAssetIds": [] }));
    }
    let ids = format!("{{{}}}", dto.asset_ids.join(","));
    let mut sql = Sql::default();
    let (list, user) = (sql.param(&ids), sql.param(auth.user.id));
    sql.push(&format!(
        r#"select "asset"."id"::text from "asset" where "asset"."id" = any({list}::uuid[]) and "asset"."ownerId" = {user}::uuid and (exists (select 1 as "one" from "shared_space_asset" where "shared_space_asset"."assetId" = "asset"."id") or exists (select 1 as "one" from "shared_space_album" inner join "album_asset" on "album_asset"."albumId" = "shared_space_album"."albumId" inner join "album" on "album"."id" = "shared_space_album"."albumId" where "album_asset"."assetId" = "asset"."id" and "album"."deletedAt" is null) or exists (select 1 as "one" from "shared_space_library" where "shared_space_library"."libraryId" = "asset"."libraryId"))"#
    ));
    let in_spaces: Vec<String> =
        sql.text_rows(db).await?.into_iter().filter_map(|row| row.into_iter().next().flatten()).collect();

    let mut sql = Sql::default();
    let (list, user) = (sql.param(&ids), sql.param(auth.user.id));
    sql.push(&format!(
        r#"select "asset"."id"::text from "asset" where "asset"."id" = any({list}::uuid[]) and "asset"."ownerId" = {user}::uuid and "asset"."libraryId" is not null"#
    ));
    let external: Vec<String> =
        sql.text_rows(db).await?.into_iter().filter_map(|row| row.into_iter().next().flatten()).collect();
    Ok(json!({ "assetIds": in_spaces, "externalAssetIds": external }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_days_like_gallery() {
        assert_eq!(all_month_days().count(), 366);
        assert!(is_valid_month_day(229));
        assert!(!is_valid_month_day(230));
        assert!(!is_valid_month_day(1301));
        assert!(!is_valid_month_day(100));
        assert!(!is_valid_month_day(-101));
    }

    #[test]
    fn cursors_round_trip() {
        let cursor = encode_cursor(vec![Value::from(1246441), Value::from("fa7dcaee-3140-42b6-93a7-47d87cda3845")]);
        assert_eq!(cursor, "eyJ2IjpbMTI0NjQ0MSwiZmE3ZGNhZWUtMzE0MC00MmI2LTkzYTctNDdkODdjZGEzODQ1Il19");
        assert_eq!(size_id_cursor(&cursor).unwrap(), (1246441, "fa7dcaee-3140-42b6-93a7-47d87cda3845".into()));
        assert!(size_id_cursor("eyJ2IjpbMSwiYSJdfQ").is_err());
        assert!(date_id_cursor("abc").is_err());
        let cursor =
            encode_cursor(vec!["2024-06-10T15:30:02.000000Z".into(), "aa6dcc54-eca4-41e2-ba0b-e3f60b82e8e1".into()]);
        assert_eq!(
            cursor,
            "eyJ2IjpbIjIwMjQtMDYtMTBUMTU6MzA6MDIuMDAwMDAwWiIsImFhNmRjYzU0LWVjYTQtNDFlMi1iYTBiLWUzZjYwYjgyZThlMSJdfQ"
        );
        assert!(date_id_cursor(&cursor).is_ok());
    }

    #[test]
    fn cursor_timestamps_round_trip() {
        assert!(is_cursor_timestamp("2024-02-29T23:59:59.123456Z"));
        assert!(is_cursor_timestamp("2024-02-29T23:59:59Z"));
        assert!(!is_cursor_timestamp("2023-02-29T00:00:00Z"));
        assert!(!is_cursor_timestamp("2024-02-30T00:00:00Z"));
        assert!(!is_cursor_timestamp("2024-01-01T24:00:00Z"));
        assert!(!is_cursor_timestamp("0000-01-01T00:00:00Z"));
        assert!(!is_cursor_timestamp("2024-01-01T00:00:00.1234567Z"));
        assert!(!is_cursor_timestamp("2024-01-01 00:00:00Z"));
    }

    #[test]
    fn time_zones_like_intl() {
        assert!(time_zone("Europe/Paris").is_some());
        assert!(time_zone("europe/paris").is_some());
        assert!(time_zone("UTC").is_some());
        assert!(time_zone("+05:30").is_some());
        assert!(time_zone("Nope/Zone").is_none());
        assert!(time_zone("").is_none());
    }

    #[test]
    fn streaks_end_today_or_yesterday() {
        let tz = TimeZone::UTC;
        let now: Timestamp = "2026-11-02T10:00:00Z".parse().unwrap();
        let at = |s: &str| s.parse::<Timestamp>().unwrap();
        assert_eq!(streak(&[], &tz, now), 0);
        assert_eq!(streak(&[at("2026-11-01T20:00:00Z"), at("2026-10-31T08:00:00Z")], &tz, now), 2);
        assert_eq!(streak(&[at("2026-11-02T01:00:00Z"), at("2026-10-31T08:00:00Z")], &tz, now), 1);
        assert_eq!(streak(&[at("2026-10-31T08:00:00Z")], &tz, now), 0);
    }

    #[test]
    fn bursts_group_and_suggest() {
        let row = |id: &str, ms: i64, sharpness: Option<f64>, size: i64| BurstRow {
            id: id.into(),
            ms,
            cursor_t: String::new(),
            auto_stack_id: None,
            sharpness,
            file_size: size,
        };
        let rows = [
            row("a", 0, Some(10.0), 5),
            row("b", 1500, Some(30.0), 5),
            row("c", 3000, None, 9),
            row("d", 9000, None, 1),
        ];
        let groups = group_bursts(&rows);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, "timeWindow");
        assert_eq!(groups[0].1.len(), 3);
        assert_eq!(suggest_keep(&groups[0].1), "b");
        assert_eq!(suggest_keep(&[row("x", 0, None, 1), row("y", 5, None, 2)]), "y");
        assert_eq!(suggest_keep(&[row("x", 9, None, 2), row("y", 5, None, 2)]), "y");
    }
}
