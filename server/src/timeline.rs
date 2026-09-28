//! gallery's timeline: time buckets with their asset counts, and the columnar
//! asset list of one bucket. the sql follows `asset.repository.ts` and the
//! checks `timeline.service.ts`, shared space scopes are not implemented yet.

use std::sync::LazyLock;

use regex::Regex;
use uuid::Uuid;

use crate::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
};

const BUCKET_SIZES: [&str; 3] = ["year", "month", "day"];
const ASSET_TYPES: [&str; 4] = ["IMAGE", "VIDEO", "AUDIO", "OTHER"];
const ORDERS: [&str; 2] = ["asc", "desc"];
const ORDER_BYS: [&str; 2] = ["takenAt", "createdAt"];
const VISIBILITIES: [&str; 4] = ["archive", "timeline", "hidden", "locked"];

const UUID: &str = "[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}";
pub static PERSON_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("^(?:{UUID}|person:{UUID}|space-person:{UUID})$")).unwrap());
pub static PERSON_TOKEN_PATTERN: LazyLock<String> =
    LazyLock::new(|| format!("/^(?:{UUID}|person:{UUID}|space-person:{UUID})$/"));

/// `TimeBucketDto`, fields in the order gallery declares them.
#[derive(Debug, Default, Clone)]
pub struct TimeBucketQuery {
    pub bucket_size: String,
    pub user_id: Option<Uuid>,
    pub album_id: Option<Uuid>,
    pub person_id: Option<Uuid>,
    pub tag_id: Option<Uuid>,
    pub is_favorite: Option<bool>,
    pub is_not_in_album: Option<bool>,
    pub is_in_album: Option<bool>,
    pub is_trashed: Option<bool>,
    pub with_stacked: Option<bool>,
    pub with_partners: Option<bool>,
    pub with_shared_spaces: Option<bool>,
    pub space_id: Option<Uuid>,
    pub space_person_id: Option<Uuid>,
    pub person_ids: Option<Vec<String>>,
    pub space_person_ids: Option<Vec<Uuid>>,
    pub tag_ids: Option<Vec<Uuid>>,
    pub city: Option<String>,
    pub country: Option<String>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub lens_model: Option<String>,
    pub state: Option<String>,
    pub owner_id: Option<Uuid>,
    pub original_file_name: Option<String>,
    pub description: Option<String>,
    pub ocr: Option<String>,
    pub rating: Option<i64>,
    pub asset_type: Option<String>,
    pub taken_after: Option<String>,
    pub taken_before: Option<String>,
    pub order: Option<String>,
    pub order_by: Option<String>,
    pub visibility: Option<String>,
    pub with_coordinates: Option<bool>,
    #[expect(dead_code, reason = "validated only, shared links are not supported yet")]
    pub key: Option<String>,
    #[expect(dead_code, reason = "validated only, shared links are not supported yet")]
    pub slug: Option<String>,
    pub bbox: Option<[f64; 4]>,
}

impl Dto for TimeBucketQuery {
    fn validate(v: &mut Validator) -> Self {
        Self {
            bucket_size: v.optional_enum("bucketSize", &BUCKET_SIZES).unwrap_or_else(|| "month".into()),
            user_id: v.optional_uuid("userId"),
            album_id: v.optional_uuid("albumId"),
            person_id: v.optional_uuid("personId"),
            tag_id: v.optional_uuid("tagId"),
            is_favorite: v.optional_stringbool("isFavorite"),
            is_not_in_album: v.optional_stringbool("isNotInAlbum"),
            is_in_album: v.optional_stringbool("isInAlbum"),
            is_trashed: v.optional_stringbool("isTrashed"),
            with_stacked: v.optional_stringbool("withStacked"),
            with_partners: v.optional_stringbool("withPartners"),
            with_shared_spaces: v.optional_stringbool("withSharedSpaces"),
            space_id: v.optional_uuid("spaceId"),
            space_person_id: v.optional_uuid("spacePersonId"),
            person_ids: v.optional_regex_array("personIds", &PERSON_TOKEN, &PERSON_TOKEN_PATTERN),
            space_person_ids: v.optional_uuid_array("spacePersonIds"),
            tag_ids: v.optional_uuid_array("tagIds"),
            city: v.optional_string("city"),
            country: v.optional_string("country"),
            make: v.optional_string("make"),
            model: v.optional_string("model"),
            lens_model: v.optional_string("lensModel"),
            state: v.optional_string("state"),
            owner_id: v.optional_uuid("ownerId"),
            original_file_name: v.optional_bounded_text("originalFileName"),
            description: v.optional_bounded_text("description"),
            ocr: v.optional_bounded_text("ocr"),
            rating: v.optional_coerced_int("rating", 1, 5),
            asset_type: v.optional_enum("type", &ASSET_TYPES),
            taken_after: v.optional_string("takenAfter"),
            taken_before: v.optional_string("takenBefore"),
            order: v.optional_enum("order", &ORDERS),
            order_by: v.optional_enum("orderBy", &ORDER_BYS),
            visibility: v.optional_enum("visibility", &VISIBILITIES),
            with_coordinates: v.optional_stringbool("withCoordinates"),
            key: v.optional_string("key"),
            slug: v.optional_string("slug"),
            bbox: v.optional_bbox("bbox"),
        }
    }
}

/// `TimeBucketAssetDto`, the bucket dto with the requested `timeBucket`.
pub struct TimeBucketAssetQuery {
    pub query: TimeBucketQuery,
    pub time_bucket: String,
}

impl Dto for TimeBucketAssetQuery {
    fn validate(v: &mut Validator) -> Self {
        let query = TimeBucketQuery::validate(v);
        Self { query, time_bucket: v.string("timeBucket") }
    }
}

/// `TimeBucketCoverDto`, the bucket dto with the `timeBuckets` to resolve.
pub struct TimeBucketCoverQuery {
    pub query: TimeBucketQuery,
    pub time_buckets: Vec<String>,
}

impl Dto for TimeBucketCoverQuery {
    fn validate(v: &mut Validator) -> Self {
        let query = TimeBucketQuery::validate(v);
        Self { query, time_buckets: v.string_array("timeBuckets") }
    }
}

/// the resolved filters of a timeline request, `TimeBucketOptions` in gallery.
struct Options {
    query: TimeBucketQuery,
    user_ids: Option<Vec<Uuid>>,
    person_ids: Vec<Uuid>,
    identity_ids: Vec<Uuid>,
    /// a person token the caller cannot reach empties the timeline instead of widening it.
    force_empty: bool,
    tag_ids: Vec<Uuid>,
}

/// what gallery does with shared spaces is not implemented, so requests that
/// would involve one fail instead of answering with a different asset set.
fn unsupported(what: &str) -> ApiError {
    ApiError::internal(format_args!("timeline {what} is not implemented"))
}

async fn has_space_membership(db: &mut toasty::Db, user: Uuid) -> ApiResult<bool> {
    let mut sql = Sql::default();
    let user = sql.param(user);
    sql.push(&format!(r#"select "spaceId" from shared_space_member where "userId" = {user}::uuid limit 1"#));
    Ok(!sql.uuids_column(db).await?.is_empty())
}

/// `timeBucketChecks`, which also fills in the default `userId`.
async fn checks(db: &mut toasty::Db, auth: &AuthContext, dto: &mut TimeBucketQuery) -> ApiResult<()> {
    let visibility = dto.visibility.as_deref();
    let elevated = auth.session.as_ref().is_some_and(|s| s.has_elevated_permission);
    if visibility == Some("locked") && !elevated {
        return Err(ApiError::unauthorized("Elevated permission is required"));
    }

    let space_browse = dto.space_id.is_some() || dto.space_person_id.is_some() || dto.album_id.is_some();
    if space_browse && matches!(visibility, Some("hidden" | "locked")) {
        return Err(ApiError::bad_request(
            "Hidden and locked assets are not available when browsing a shared space or album",
        ));
    }
    if space_browse && dto.is_trashed == Some(true) {
        return Err(ApiError::bad_request("Trashed assets are not available when browsing a shared space or album"));
    }

    if let Some(album_id) = dto.album_id {
        access::require(db, auth, Permission::AlbumRead, &[album_id]).await?;
    }
    if let Some(space_id) = dto.space_id {
        access::require(db, auth, Permission::SharedSpaceRead, &[space_id]).await?;
    }

    if dto.album_id.is_none() && dto.space_id.is_none() && dto.user_id.is_none() {
        dto.user_id = Some(auth.user.id);
    }

    if let Some(user_id) = dto.user_id {
        access::require(db, auth, Permission::TimelineRead, &[user_id]).await?;
        if visibility == Some("archive") {
            access::require(db, auth, Permission::ArchiveRead, &[user_id]).await?;
        }
        if visibility == Some("locked") && user_id != auth.user.id {
            return Err(ApiError::bad_request("You may not access another user's locked timeline"));
        }
    }

    if !auth.shows_metadata() {
        dto.with_coordinates = Some(false);
    }

    let archived = matches!(visibility, Some("archive") | None);
    let favorite = dto.is_favorite.is_some();
    let trashed = dto.is_trashed == Some(true);
    if dto.with_partners == Some(true) && (visibility == Some("locked") || archived || favorite || trashed) {
        return Err(ApiError::bad_request(
            "withPartners is only supported for non-archived, non-trashed, non-favorited, non-locked assets",
        ));
    }
    if dto.with_shared_spaces == Some(true) && (archived || favorite || trashed) {
        return Err(ApiError::bad_request(
            "withSharedSpaces is only supported for non-archived, non-trashed, non-favorited assets",
        ));
    }

    Ok(())
}

pub async fn partner_ids(db: &mut toasty::Db, user: Uuid) -> ApiResult<Vec<Uuid>> {
    sharing_partners(db, user, true).await
}

/// `getMyPartnerIds`: the users sharing with `user`, only those shown on the timeline when asked.
pub async fn sharing_partners(db: &mut toasty::Db, user: Uuid, timeline_only: bool) -> ApiResult<Vec<Uuid>> {
    let mut sql = Sql::default();
    let user = sql.param(user);
    let timeline = if timeline_only { r#" and partner."inTimeline" = true"# } else { "" };
    sql.push(&format!(
        r#"select distinct partner."sharedById" from partner
        inner join "user" as "sharedBy" on partner."sharedById" = "sharedBy".id and "sharedBy"."deletedAt" is null
        inner join "user" as "sharedWith" on partner."sharedWithId" = "sharedWith".id and "sharedWith"."deletedAt" is null
        where partner."sharedWithId" = {user}::uuid{timeline}"#
    ));
    sql.uuids_column(db).await
}

/// `buildTimeBucketOptions` and `resolveScopedPersonFilters`.
async fn options(db: &mut toasty::Db, auth: &AuthContext, dto: TimeBucketQuery) -> ApiResult<Options> {
    let mut person_tokens = dto.person_ids.clone().unwrap_or_default();
    if let (Some(person_id), true) = (dto.person_id, person_tokens.is_empty()) {
        person_tokens = vec![person_id.to_string()];
    }
    let mut space_person_ids = dto.space_person_ids.clone().unwrap_or_default();
    if let (Some(id), true) = (dto.space_person_id, space_person_ids.is_empty()) {
        space_person_ids = vec![id];
    }
    let mut tag_ids = dto.tag_ids.clone().unwrap_or_default();
    if let (Some(tag_id), true) = (dto.tag_id, tag_ids.is_empty()) {
        tag_ids = vec![tag_id];
    }

    let spaces = has_space_membership(db, auth.user.id).await?;
    if !space_person_ids.is_empty() {
        return Err(unsupported("filtering by shared space people"));
    }
    if dto.space_id.is_some() {
        return Err(unsupported("browsing a shared space"));
    }
    if dto.ocr.is_some() {
        return Err(unsupported("ocr filtering"));
    }
    // a link reads contributions from the one space it was created from, `getAlbumSpaceIds`.
    let album_spaces = match &auth.shared_link {
        Some(link) => link.space_id.is_some(),
        None => spaces,
    };
    if dto.album_id.is_some() && album_spaces {
        return Err(unsupported("browsing albums linked to shared spaces"));
    }

    let mut user_ids = None;
    if let Some(user_id) = dto.user_id {
        let mut ids = vec![user_id];
        if dto.with_partners == Some(true) {
            ids.extend(partner_ids(db, auth.user.id).await?);
        }
        // shared space timelines and the hidden from timeline scope need space membership.
        if spaces {
            return Err(unsupported("for members of shared spaces"));
        }
        user_ids = Some(ids);
    }

    let scoped = person_tokens.iter().any(|token| token.contains(':'));
    let (mut person_ids, mut identity_ids, mut force_empty) = (Vec::new(), Vec::new(), false);
    if !person_tokens.is_empty() && (dto.with_shared_spaces == Some(true) || scoped) {
        let resolved = crate::people::resolve_person_tokens(
            db,
            auth.user.id,
            &person_tokens,
            dto.with_shared_spaces == Some(true),
        )
        .await?;
        (person_ids, identity_ids, force_empty) = (resolved.person_ids, resolved.identity_ids, resolved.inaccessible);
    } else {
        for id in person_tokens.iter().filter_map(|token| token.parse().ok()) {
            if !person_ids.contains(&id) {
                person_ids.push(id);
            }
        }
    }

    Ok(Options { query: dto, user_ids, person_ids, identity_ids, force_empty, tag_ids })
}

fn escape_like(value: &str) -> String {
    value.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

/// `new Date(input).toISOString()` for the iso formats javascript parses.
pub fn js_date(input: &str) -> Option<String> {
    use jiff::{Timestamp, civil::DateTime, tz::TimeZone};

    static DATE_ONLY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d{4})(?:-(\d{2})(?:-(\d{2}))?)?$").unwrap());
    if let Some(captures) = DATE_ONLY.captures(input) {
        let month = captures.get(2).map_or("01", |m| m.as_str());
        let day = captures.get(3).map_or("01", |m| m.as_str());
        let timestamp: Timestamp = format!("{}-{month}-{day}T00:00:00Z", &captures[1]).parse().ok()?;
        return Some(crate::dto::iso(timestamp));
    }

    let normalized = input.replacen(' ', "T", 1);
    if let Ok(timestamp) = normalized.parse::<Timestamp>() {
        return Some(crate::dto::iso(timestamp));
    }
    // date times without an offset are local time in javascript.
    let local: DateTime = normalized.parse().ok()?;
    let timestamp = local.to_zoned(TimeZone::system()).ok()?.timestamp();
    Some(crate::dto::iso(timestamp))
}

/// the date a bucket is derived from, `truncatedDate` in gallery.
fn truncated(options: &Options) -> String {
    let unit = match options.query.bucket_size.as_str() {
        "year" => "YEAR",
        "day" => "DAY",
        _ => "MONTH",
    };
    let column = if options.query.order_by.as_deref() == Some("createdAt") {
        r#""asset"."createdAt""#
    } else {
        r#""localDateTime""#
    };
    format!("date_trunc('{unit}', {column} AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'")
}

fn order(options: &Options) -> &'static str {
    if options.query.order.as_deref() == Some("asc") { "asc" } else { "desc" }
}

/// `getBoundingCircle` and `withBoundingBox`: a coarse earth box around the
/// circle containing the box, then the exact latitude and longitude ranges.
fn bounding_box(sql: &mut Sql, [west, south, east, north]: [f64; 4]) -> Vec<String> {
    let east_unwrapped = if west <= east { east } else { east + 360.0 };
    let center_longitude = ((west + east_unwrapped) / 2.0 + 540.0) % 360.0 - 180.0;
    let center_latitude = (south + north) / 2.0;
    let mut number = |value: f64| format!("{}::double precision", sql.param(value));
    let center = format!("ll_to_earth_public({}, {})", number(center_latitude), number(center_longitude));
    let corners = [(south, west), (south, east), (north, west), (north, east)]
        .map(|(lat, lng)| format!("earth_distance({center}, ll_to_earth_public({}, {}))", number(lat), number(lng)));
    let mut conditions = vec![format!(
        "earth_box({center}, greatest({})) @> ll_to_earth_public(asset_exif.latitude, asset_exif.longitude)",
        corners.join(", ")
    )];

    conditions.push(format!(r#""asset_exif"."latitude" >= {}"#, number(south)));
    conditions.push(format!(r#""asset_exif"."latitude" <= {}"#, number(north)));
    if west <= east {
        conditions.push(format!(r#""asset_exif"."longitude" >= {}"#, number(west)));
        conditions.push(format!(r#""asset_exif"."longitude" <= {}"#, number(east)));
    } else {
        conditions.push(format!(
            r#"("asset_exif"."longitude" >= {} or "asset_exif"."longitude" <= {})"#,
            number(west),
            number(east)
        ));
    }
    conditions
}

/// `addBucketInterval`: the start of the bucket after `start`, `Date.UTC` style.
fn add_bucket_interval(start: &str, bucket_size: &str) -> Option<String> {
    use jiff::{ToSpan, civil::Date};

    let parts: Vec<f64> = start.split('-').map(crate::http::validate::js_number).collect();
    let [year, month, day] = [parts.first(), parts.get(1), parts.get(2)].map(|p| p.copied().unwrap_or(f64::NAN));
    if [year, month, day].iter().any(|n| !n.is_finite()) {
        return None;
    }
    let (year, month, day) = (year.trunc() as i64, month.trunc() as i64, day.trunc() as i64);
    let january = Date::new(i16::try_from(year).ok()?, 1, 1).ok()?;
    let date = match bucket_size {
        "year" => january.checked_add(1.year()).ok()?,
        "month" => january.checked_add(month.months()).ok()?,
        _ => january.checked_add((month - 1).months()).ok()?.checked_add((day).days()).ok()?,
    };
    Some(date.to_string())
}

/// `withTimeBucketAssetFilters`: the joins and conditions selecting timeline assets.
fn filters(sql: &mut Sql, options: &Options, viewer: Option<Uuid>) -> ApiResult<(String, Vec<String>)> {
    let q = &options.query;
    let mut joins = String::new();
    let mut conditions = Vec::new();

    if options.force_empty {
        conditions.push("false".to_string());
    }
    if q.is_trashed == Some(true) {
        conditions.push(r#""asset"."status" != 'deleted'"#.to_string());
    }
    conditions
        .push(format!(r#""asset"."deletedAt" {} null"#, if q.is_trashed == Some(true) { "is not" } else { "is" }));

    let non_empty = |value: &Option<String>| value.as_deref().filter(|v| !v.is_empty()).map(str::to_string);
    let exif = [
        ("city", non_empty(&q.city)),
        ("country", non_empty(&q.country)),
        ("make", non_empty(&q.make)),
        ("model", non_empty(&q.model)),
        ("lensModel", non_empty(&q.lens_model)),
        ("state", non_empty(&q.state)),
    ];
    let description = non_empty(&q.description);
    if q.bbox.is_some() || exif.iter().any(|(_, v)| v.is_some()) || description.is_some() || q.rating.is_some() {
        joins.push_str(r#" inner join "asset_exif" on "asset"."id" = "asset_exif"."assetId""#);
        if let Some(bbox) = q.bbox {
            conditions.extend(bounding_box(sql, bbox));
        }
        for (column, value) in exif {
            if let Some(value) = value {
                conditions.push(format!(r#""asset_exif"."{column}" = {}"#, sql.param(value)));
            }
        }
        if let Some(rating) = q.rating {
            conditions.push(format!(r#""asset_exif"."rating" >= {}::integer"#, sql.param(rating)));
        }
        if let Some(description) = description {
            let value = sql.param(escape_like(&description));
            conditions.push(format!(
                r#"f_unaccent(asset_exif.description) ilike '%' || f_unaccent({value}) || '%' escape '\'"#
            ));
        }
    }

    match &q.visibility {
        None => conditions.push(r#""asset"."visibility" in ('archive', 'timeline')"#.into()),
        Some(visibility) => {
            conditions.push(format!(r#""asset"."visibility" = {}::asset_visibility_enum"#, sql.param(visibility)))
        }
    }

    if let Some(owner_id) = q.owner_id {
        conditions.push(format!(r#""asset"."ownerId" = {}::uuid"#, sql.param(owner_id)));
    }

    if let Some(album_id) = q.album_id {
        conditions.push(r#""asset"."visibility" in ('archive', 'timeline')"#.into());
        conditions.push(r#""asset"."deletedAt" is null"#.into());
        let album = sql.param(album_id);
        joins.push_str(&format!(
            r#" inner join (select "album_asset"."assetId" as "assetId" from "album_asset" where "album_asset"."albumId" = {album}::uuid) as "album_members" on "album_members"."assetId" = "asset"."id""#
        ));
    } else {
        let in_album = r#"exists (select from "album_asset" where "album_asset"."assetId" = "asset"."id")"#;
        if q.is_not_in_album == Some(true) {
            conditions.push(format!("not {in_album}"));
        }
        if q.is_in_album == Some(true) {
            conditions.push(in_album.into());
        }
    }

    if !options.person_ids.is_empty() {
        let ids = sql.uuids(&options.person_ids);
        joins.push_str(&format!(
            r#" inner join (select "assetId" from "asset_face" where "personGroupId" = any({ids}) and "deletedAt" is null and "isVisible" is true group by "assetId" having count(distinct "personGroupId") = {}) as "has_people" on "has_people"."assetId" = "asset"."id""#,
            options.person_ids.len()
        ));
    }

    if !options.identity_ids.is_empty() {
        let ids = sql.uuids(&options.identity_ids);
        joins.push_str(&format!(
            r#" inner join (select "asset_face"."assetId" from "asset_face" inner join "face_identity_face" on "face_identity_face"."assetFaceId" = "asset_face"."id" where "face_identity_face"."identityId" = any({ids}) and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true group by "asset_face"."assetId" having count(distinct "face_identity_face"."identityId") = {}) as "has_face_identities" on "has_face_identities"."assetId" = "asset"."id""#,
            options.identity_ids.len()
        ));
    }

    if q.with_stacked == Some(true) {
        joins.push_str(
            r#" left join "stack" on "stack"."id" = "asset"."stackId" and "stack"."primaryAssetId" = "asset"."id""#,
        );
        conditions.push(r#"("asset"."stackId" is null or "stack" is not null)"#.into());
    }

    if let Some(user_ids) = &options.user_ids {
        let owner = format!(r#""asset"."ownerId" = any({})"#, sql.uuids(user_ids));
        match viewer.filter(|_| !options.person_ids.is_empty()) {
            Some(viewer) => {
                let viewer = sql.param(viewer);
                conditions.push(format!(
                    r#"({owner} or exists (select 1 as "exists" from "album_asset" inner join "album" on "album"."id" = "album_asset"."albumId" and "album"."deletedAt" is null inner join "album_user" on "album_user"."albumId" = "album"."id" and "album_user"."userId" = {viewer}::uuid where "album_asset"."assetId" = "asset"."id"))"#
                ));
            }
            None => conditions.push(owner),
        }
    }

    if let Some(favorite) = q.is_favorite {
        conditions.push(format!(r#""asset"."isFavorite" = {}::boolean"#, sql.param(favorite)));
    }
    if let Some(asset_type) = &q.asset_type {
        conditions.push(format!(r#""asset"."type" = {}"#, sql.param(asset_type)));
    }
    if !options.tag_ids.is_empty() {
        let ids = sql.uuids(&options.tag_ids);
        conditions.push(format!(
            r#"exists (select from "tag_closure" inner join "tag_asset" on "tag_asset"."tagId" = "tag_closure"."id_descendant" where "tag_asset"."assetId" = "asset"."id" and "tag_closure"."id_ancestor" = any({ids}))"#
        ));
    }
    if let Some(name) = non_empty(&q.original_file_name) {
        let value = sql.param(escape_like(&name));
        conditions.push(format!(
            r#"f_unaccent(asset."originalFileName") ilike '%' || f_unaccent({value}) || '%' escape '\'"#
        ));
    }
    for (bound, operator) in [(&q.taken_after, ">="), (&q.taken_before, "<=")] {
        if let Some(input) = non_empty(bound) {
            // an invalid `Date` fails when gallery serializes it.
            let date = js_date(&input).ok_or_else(|| ApiError::internal(format_args!("invalid date {input}")))?;
            conditions.push(format!(r#""asset"."localDateTime" {operator} {}::timestamptz"#, sql.param(date)));
        }
    }

    Ok((joins, conditions))
}

/// `getTimeBuckets`, answered as the json array gallery sends.
pub async fn buckets(db: &mut toasty::Db, auth: &AuthContext, mut dto: TimeBucketQuery) -> ApiResult<String> {
    checks(db, auth, &mut dto).await?;
    let options = options(db, auth, dto).await?;

    let mut sql = Sql::default();
    let (joins, conditions) = filters(&mut sql, &options, Some(auth.user.id))?;
    let (truncated, order) = (truncated(&options), order(&options));
    sql.push(&format!(
        r#"with "timeline" as (select {truncated} as "timeBucket", "asset"."id" from "asset"{joins} where {}),
        "bucket_counts" as (select "timeBucket", count(*) as "count" from "timeline" group by "timeBucket")
        select '[' || coalesce(string_agg(row_to_json("row")::text, ',' order by "sort" {order}), '') || ']' from (
          select ("timeBucket" AT TIME ZONE 'UTC')::date::text as "timeBucket", "count", "timeBucket" as "sort" from "bucket_counts"
        ) as "rows", lateral (select "rows"."timeBucket", "rows"."count") as "row""#,
        conditions.join(" and ")
    ));
    Ok(sql.text(db).await?.unwrap_or_else(|| "[]".into()))
}

static TIME_BUCKET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([+]?\d{4,6})-(\d{2})-(\d{2})(?:T00:00:00(?:\.000)?Z)?$").unwrap());

/// `normalizeTimeBucketForBucketSize`.
fn normalize_time_bucket(time_bucket: &str, bucket_size: &str) -> ApiResult<String> {
    let invalid = || ApiError::bad_request("Invalid time bucket format");
    let captures = TIME_BUCKET.captures(time_bucket).ok_or_else(invalid)?;
    let year_text = captures[1].trim_start_matches('+').to_string();
    let year: i64 = year_text.parse().map_err(|_| invalid())?;
    let month: u32 = captures[2].parse().map_err(|_| invalid())?;
    let day: u32 = captures[3].parse().map_err(|_| invalid())?;

    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let days_in_month = month.checked_sub(1).and_then(|m| days.get(m as usize)).copied().unwrap_or(0);
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month {
        return Err(invalid());
    }

    if bucket_size == "year" && (month != 1 || day != 1) {
        return Err(ApiError::bad_request("Year time buckets must start on January 1"));
    }
    if bucket_size == "month" && day != 1 {
        return Err(ApiError::bad_request("Month time buckets must start on the first day of the month"));
    }

    Ok(format!("{year_text}-{month:02}-{day:02}"))
}

/// `getTimeBucket`, the columnar asset list as postgres serializes it.
pub async fn bucket(db: &mut toasty::Db, auth: &AuthContext, query: TimeBucketAssetQuery) -> ApiResult<String> {
    let mut dto = query.query;
    checks(db, auth, &mut dto).await?;
    let time_bucket = normalize_time_bucket(&query.time_bucket, &dto.bucket_size)?;
    let options = options(db, auth, dto).await?;

    let mut sql = Sql::default();
    let bucket = sql.param(&time_bucket);
    let (joins, mut conditions) = filters(&mut sql, &options, Some(auth.user.id))?;
    conditions.insert(0, format!("{} = {bucket}::date::timestamp AT TIME ZONE 'UTC'", truncated(&options)));
    let user = sql.param(auth.user.id);
    let order = order(&options);
    let q = &options.query;

    let coordinates = q.with_coordinates == Some(true);
    let stacked = q.with_stacked == Some(true);
    // links hiding metadata leave out where assets were taken.
    let places = auth.shows_metadata();
    let date_order = if q.order_by.as_deref() == Some("createdAt") {
        r#""createdAt""#
    } else {
        r#"(asset."localDateTime" AT TIME ZONE 'UTC')::date"#
    };

    sql.push(&format!(
        r#"with "filtered" as (select "asset"."id" from "asset"{joins} where {conditions}),
        "cte" as (
          select "asset"."duration", "asset"."id", "asset"."visibility",
            asset."isFavorite" and asset."ownerId" = {user}::uuid as "isFavorite",
            asset.type = 'IMAGE' as "isImage",
            asset."deletedAt" is not null as "isTrashed",
            "asset"."livePhotoVideoId",
            extract(epoch from (asset."localDateTime" AT TIME ZONE 'UTC' - asset."fileCreatedAt" at time zone 'UTC'))::real / 3600 as "localOffsetHours",
            "asset"."ownerId", "asset"."status",
            asset."fileCreatedAt" at time zone 'utc' as "fileCreatedAt",
            asset."createdAt" at time zone 'utc' as "createdAt",
            encode("asset"."thumbhash", 'base64') as "thumbhash",
            coalesce(case when asset."height" = 0 or asset."width" = 0 then 1 else round(asset."width"::numeric / asset."height"::numeric, 3) end, 1) as "ratio",
            "asset_exif"."projectionType"{place_columns}{coordinate_columns}{stack_column}
          from "filtered"
          inner join "asset" on "asset"."id" = "filtered"."id"
          inner join "asset_exif" on "asset"."id" = "asset_exif"."assetId"{stack_join}
          order by {date_order} {order}, "asset"."fileCreatedAt" {order}, "asset"."originalFileName" {order}
        ),
        "agg" as (
          select
            coalesce(array_agg("duration"), '{{}}') as "duration",
            coalesce(array_agg("id"), '{{}}') as "id",
            coalesce(array_agg("visibility"), '{{}}') as "visibility",
            coalesce(array_agg("isFavorite"), '{{}}') as "isFavorite",
            coalesce(array_agg("isImage"), '{{}}') as "isImage",
            coalesce(array_agg("isTrashed"), '{{}}') as "isTrashed",
            coalesce(array_agg("livePhotoVideoId"), '{{}}') as "livePhotoVideoId",
            coalesce(array_agg("fileCreatedAt"), '{{}}') as "fileCreatedAt",
            coalesce(array_agg("localOffsetHours"), '{{}}') as "localOffsetHours",
            coalesce(array_agg("createdAt"), '{{}}') as "createdAt",
            coalesce(array_agg("ownerId"), '{{}}') as "ownerId",
            coalesce(array_agg("projectionType"), '{{}}') as "projectionType",
            coalesce(array_agg("ratio"), '{{}}') as "ratio",
            coalesce(array_agg("status"), '{{}}') as "status",
            coalesce(array_agg("thumbhash"), '{{}}') as "thumbhash"{place_aggs}{coordinate_aggs}{stack_agg}
          from "cte"
        )
        select to_json(agg)::text as "assets" from "agg""#,
        conditions = conditions.join(" and "),
        place_columns = if places { r#", "asset_exif"."city", "asset_exif"."country""# } else { "" },
        place_aggs = if places {
            r#", coalesce(array_agg("city"), '{}') as "city", coalesce(array_agg("country"), '{}') as "country""#
        } else {
            ""
        },
        coordinate_columns = if coordinates { r#", "asset_exif"."latitude", "asset_exif"."longitude""# } else { "" },
        stack_column = if stacked { r#", "stack""# } else { "" },
        stack_join = if stacked {
            r#" left join lateral (select array[stacked."stackId"::text, count('stacked')::text] as "stack" from "asset" as "stacked" where "stacked"."stackId" = "asset"."stackId" and "stacked"."deletedAt" is null and "stacked"."visibility" = 'timeline' group by "stacked"."stackId") as "stacked_assets" on true"#
        } else {
            ""
        },
        coordinate_aggs = if coordinates {
            r#", coalesce(array_agg("latitude"), '{}') as "latitude", coalesce(array_agg("longitude"), '{}') as "longitude""#
        } else {
            ""
        },
        stack_agg = if stacked { r#", coalesce(json_agg("stack"), '[]') as "stack""# } else { "" },
    ));

    sql.text(db).await?.ok_or_else(|| ApiError::internal("time bucket query returned nothing"))
}

/// `getTimeBucketCovers`, the first asset of each requested bucket.
pub async fn covers(db: &mut toasty::Db, auth: &AuthContext, query: TimeBucketCoverQuery) -> ApiResult<String> {
    let mut dto = query.query;
    checks(db, auth, &mut dto).await?;
    let options = options(db, auth, dto).await?;
    if query.time_buckets.is_empty() {
        return Ok("[]".into());
    }

    let mut sorted = query.time_buckets.clone();
    sorted.sort();
    let (min_start, max_start) = (sorted[0].clone(), sorted[sorted.len() - 1].clone());

    let mut sql = Sql::default();
    // covers have no viewer in gallery, so person filters keep the plain owner check.
    let (joins, mut conditions) = filters(&mut sql, &options, None)?;
    let column = if options.query.order_by.as_deref() == Some("createdAt") {
        r#""asset"."createdAt""#
    } else {
        r#""localDateTime""#
    };
    // an unparseable bucket fails in gallery while computing the range.
    let max_end = add_bucket_interval(&max_start, &options.query.bucket_size)
        .ok_or_else(|| ApiError::internal(format_args!("invalid time bucket {max_start}")))?;
    let (min, max) = (sql.param(&min_start), sql.param(max_end));
    conditions.push(format!(r#"({column} AT TIME ZONE 'UTC')::date >= {min}::date"#));
    conditions.push(format!(r#"({column} AT TIME ZONE 'UTC')::date < {max}::date"#));
    let requested: Vec<String> = query.time_buckets.iter().map(|tb| sql.param(format!("{tb}T00:00:00Z"))).collect();
    let requested = requested.iter().map(|p| format!("{p}::timestamptz")).collect::<Vec<_>>().join(", ");
    let order = order(&options);

    sql.push(&format!(
        r#"with "timeline" as (
          select {truncated} as "timeBucket", "asset"."id", "asset"."localDateTime", "asset"."fileCreatedAt",
            encode("thumbhash", 'base64') as "representativeThumbhash",
            coalesce(case when asset."height" = 0 or asset."width" = 0 or asset."height" is null or asset."width" is null then 1 else round(asset."width"::numeric / asset."height"::numeric, 3)::float end, 1) as "ratio"
          from "asset"{joins} where {conditions}
        ),
        "covers" as (
          select distinct on ("timeBucket") ("timeBucket" AT TIME ZONE 'UTC')::date::text as "timeBucket",
            "id" as "representativeAssetId", "representativeThumbhash", "ratio" as "representativeRatio", "timeBucket" as "sort"
          from "timeline" where "timeBucket" in ({requested})
          order by "timeBucket" {order}, ("localDateTime" AT TIME ZONE 'UTC')::date {order}, "fileCreatedAt" {order}
        )
        select '[' || coalesce(string_agg(row_to_json("row")::text, ',' order by "covers"."sort" {order}), '') || ']' from "covers",
          lateral (select "covers"."timeBucket", "covers"."representativeAssetId", "covers"."representativeThumbhash", "covers"."representativeRatio") as "row""#,
        truncated = truncated(&options),
        conditions = conditions.join(" and "),
    ));
    Ok(sql.text(db).await?.unwrap_or_else(|| "[]".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_time_buckets_like_gallery() {
        assert_eq!(normalize_time_bucket("2024-03-01T00:00:00.000Z", "month").unwrap(), "2024-03-01");
        assert_eq!(normalize_time_bucket("+2024-03-01", "month").unwrap(), "2024-03-01");
        assert_eq!(normalize_time_bucket("2024-02-29", "day").unwrap(), "2024-02-29");
        assert!(normalize_time_bucket("2023-02-29", "day").is_err());
        assert!(normalize_time_bucket("2024-03-02", "month").is_err());
        assert!(normalize_time_bucket("2024-03-01", "year").is_err());
        assert!(normalize_time_bucket("2024-3-01", "month").is_err());
    }

    #[test]
    fn adds_bucket_intervals_like_date_utc() {
        assert_eq!(add_bucket_interval("2024-06-15", "month").unwrap(), "2024-07-01");
        assert_eq!(add_bucket_interval("2024-12-01", "month").unwrap(), "2025-01-01");
        assert_eq!(add_bucket_interval("2024-06-15", "year").unwrap(), "2025-01-01");
        assert_eq!(add_bucket_interval("2024-02-29", "day").unwrap(), "2024-03-01");
        assert!(add_bucket_interval("nope", "day").is_none());
    }

    #[test]
    fn parses_dates_like_javascript() {
        assert_eq!(js_date("2024").unwrap(), "2024-01-01T00:00:00.000Z");
        assert_eq!(js_date("2024-05-06").unwrap(), "2024-05-06T00:00:00.000Z");
        assert_eq!(js_date("2024-05-06T10:00:00+02:00").unwrap(), "2024-05-06T08:00:00.000Z");
        assert!(js_date("nope").is_none());
    }
}
