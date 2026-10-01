//! gallery's asset service for viewing: `asset.service.ts` get, update, bulk update
//! and delete, `trash.service.ts` restore, the ocr and stack reads, on top of the
//! sql kysely builds for them. background work is queued on gallery's workers.

pub mod asset_files;
pub mod asset_metadata;
pub mod download;
pub mod duplicates;
pub mod edits;
pub mod geodata;
pub mod hls;
pub mod profile_image;
pub mod stacks;
use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};
use uuid::Uuid;

use imora_core::{
    access::{self, Permission},
    asset_response::{MapOptions, map_asset},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    jobs::JobItem,
    state::AppState,
};
use imora_js as js;

const VISIBILITIES: [&str; 4] = ["archive", "timeline", "hidden", "locked"];
const RATING_ERROR: &str = "Rating must be -1 (rejected), 1–5 (starred), or null (unrated); 0 is not valid";
const PAIR_ERROR: &str = "Latitude and longitude must be provided together";

// requests.

#[derive(Default)]
pub struct UpdateFields {
    pub is_favorite: Option<bool>,
    pub visibility: Option<String>,
    pub date_time_original: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub rating: Option<Option<i64>>,
    pub description: Option<String>,
}

/// `UpdateAssetBaseSchema`, with its rating refinement.
fn update_fields(v: &mut Validator) -> UpdateFields {
    let fields = UpdateFields {
        is_favorite: v.optional_bool("isFavorite"),
        visibility: v.optional_enum("visibility", &VISIBILITIES),
        date_time_original: v.optional_string("dateTimeOriginal"),
        latitude: v.optional_number_range("latitude", -90.0, 90.0),
        longitude: v.optional_number_range("longitude", -180.0, 180.0),
        rating: v.optional_nullable_int_range("rating", -1, 5),
        description: v.optional_string("description"),
    };
    v.refine("rating", fields.rating != Some(Some(0)), RATING_ERROR);
    fields
}

/// the object refinement, which zod skips once a type or option check failed.
fn check_pair(v: &mut Validator) {
    if !v.has_aborting_issue() {
        let present = |key| v.raw(key).is_some();
        let valid = present("latitude") == present("longitude");
        v.refine_root(valid, PAIR_ERROR);
    }
}

pub struct UpdateAsset {
    pub fields: UpdateFields,
    pub live_photo_video_id: Option<Option<Uuid>>,
}

impl Dto for UpdateAsset {
    fn validate(v: &mut Validator) -> Self {
        let fields = update_fields(v);
        let live_photo_video_id = v.optional_nullable_uuid("livePhotoVideoId");
        check_pair(v);
        Self { fields, live_photo_video_id }
    }
}

pub struct BulkUpdate {
    pub fields: UpdateFields,
    pub ids: Vec<Uuid>,
    pub duplicate_id: Option<Option<String>>,
    pub date_time_relative: Option<i64>,
    pub time_zone: Option<String>,
}

impl Dto for BulkUpdate {
    fn validate(v: &mut Validator) -> Self {
        let fields = update_fields(v);
        let dto = Self {
            ids: v.uuid_list("ids", false).unwrap_or_default(),
            duplicate_id: v.optional_raw_nullable_string("duplicateId"),
            date_time_relative: v.optional_int("dateTimeRelative"),
            time_zone: v.optional_string("timeZone"),
            fields,
        };
        check_pair(v);
        // `IsNotSiblingOf` is piped after the object, it only runs once everything else passed.
        if !v.has_issues() && dto.date_time_relative.is_some() && dto.fields.date_time_original.is_some() {
            v.refine_root(false, "dateTimeRelative cannot exist alongside dateTimeOriginal");
        }
        dto
    }
}

pub struct BulkDelete {
    pub ids: Vec<Uuid>,
    pub force: Option<bool>,
}

impl Dto for BulkDelete {
    fn validate(v: &mut Validator) -> Self {
        Self { ids: v.uuid_list("ids", false).unwrap_or_default(), force: v.optional_bool("force") }
    }
}

// reading.

/// a timestamp column formatted like javascript `Date.toISOString`.
fn iso(expression: &str) -> String {
    format!(r#"to_char(({expression}) at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"')"#)
}

const DATE_COLUMNS: [&str; 6] =
    ["createdAt", "updatedAt", "deletedAt", "fileCreatedAt", "fileModifiedAt", "localDateTime"];

/// `asset.*` with the dates a javascript `Date` would print, under `iso:` keys.
pub fn asset_columns() -> String {
    let dates: Vec<String> =
        DATE_COLUMNS.iter().map(|c| format!(r#"{} as "iso:{c}""#, iso(&format!(r#""asset"."{c}""#)))).collect();
    format!(r#""asset".*, {}"#, dates.join(", "))
}

/// swaps the postgres json dates of the asset row for their javascript form.
pub fn use_iso_dates(asset: &mut Value) {
    for column in DATE_COLUMNS {
        if let Some(value) = asset.as_object_mut().and_then(|a| a.shift_remove(&format!("iso:{column}"))) {
            asset[column] = value;
        }
    }
}

/// `getById` with exif, owner, faces with people, stack with its assets, tags and edits.
pub async fn find_full(db: &mut imora_core::db::Db, id: Uuid, viewer: Uuid) -> ApiResult<Option<Value>> {
    let mut sql = Sql::default();
    let (viewer, id) = (sql.param(viewer), sql.param(id));
    sql.push(&format!(
        r#"select row_to_json(t)::text from (
        select {columns}, to_json("asset_exif") as "exifInfo",
          (select coalesce(json_agg(agg), '[]') from (
            select "asset_face".*, "person" as "person" from "asset_face"
            left join lateral (
              select "person".* from "person" where "person"."personGroupId" = "asset_face"."personGroupId"
              order by case when "person"."ownerId" = {viewer}::uuid then 0 when "person"."ownerId" = "asset"."ownerId" then 1 else 2 end
              limit 1
            ) as "person" on true
            where "asset_face"."assetId" = "asset"."id" and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true
          ) as agg) as "faces",
          (select to_json(obj) from (
            select "id", "name", "email", "avatarColor", "profileImagePath", "profileChangedAt" from "user"
            where "user"."id" = "asset"."ownerId"
          ) as obj) as "owner",
          to_json("stacked_assets") as "stack",
          (select coalesce(json_agg(agg), '[]') from (
            select "tag"."id", "tag"."value", "tag"."createdAt", "tag"."updatedAt", "tag"."color", "tag"."parentId" from "tag"
            inner join "tag_asset" on "tag"."id" = "tag_asset"."tagId" where "asset"."id" = "tag_asset"."assetId"
          ) as agg) as "tags"
        from "asset"
        left join "asset_exif" on "asset"."id" = "asset_exif"."assetId"
        left join "stack" on "stack"."id" = "asset"."stackId"
        left join lateral (
          select "stack".*, array_agg(to_json(stacked) order by stacked."fileCreatedAt" asc) as "assets"
          from "asset" as "stacked"
          where "stacked"."stackId" = "stack"."id" and "stacked"."id" != "stack"."primaryAssetId"
            and "stacked"."deletedAt" is null and "stacked"."visibility" = 'timeline'
          group by "stack"."id"
        ) as "stacked_assets" on "stack"."id" is not null
        where "asset"."id" = {id}::uuid
        limit 1
      ) as t"#,
        columns = asset_columns()
    ));
    let Some(text) = sql.text(db).await? else { return Ok(None) };
    let mut asset: Value = serde_json::from_str(&text)?;
    use_iso_dates(&mut asset);
    Ok(Some(asset))
}

/// the asset rows with javascript dates, with their exif when asked: `getByIds`, or what
/// `assetRepository.update` returns, whose faces and edits never reach `mapAsset`'s output.
async fn find_rows(db: &mut imora_core::db::Db, ids: &[Uuid], exif: bool) -> ApiResult<Vec<Value>> {
    let mut sql = Sql::default();
    let list = sql.uuids(ids);
    let (column, join) = if exif {
        (
            r#", to_json("asset_exif") as "exifInfo""#,
            r#" left join "asset_exif" on "asset"."id" = "asset_exif"."assetId""#,
        )
    } else {
        ("", "")
    };
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select {}{column} from "asset"{join} where "asset"."id" = any({list})) as t"#,
        asset_columns()
    ));
    let mut rows = sql.json_rows(db).await?;
    rows.iter_mut().for_each(use_iso_dates);
    Ok(rows)
}

/// the plain asset row, `getById` without relations.
async fn find_plain(db: &mut imora_core::db::Db, id: Uuid) -> ApiResult<Option<Value>> {
    let mut sql = Sql::default();
    let id = sql.param(id);
    sql.push(&format!(r#"select row_to_json("asset")::text from "asset" where "asset"."id" = {id}::uuid limit 1"#));
    Ok(sql.text(db).await?.map(|text| serde_json::from_str(&text)).transpose()?)
}

async fn has_timeline_spaces(db: &mut imora_core::db::Db, user: Uuid) -> ApiResult<bool> {
    let mut sql = Sql::default();
    let user = sql.param(user);
    sql.push(&format!(
        r#"select "spaceId" from "shared_space_member" where "userId" = {user}::uuid and "showInTimeline" = true limit 1"#
    ));
    Ok(!sql.uuids_column(db).await?.is_empty())
}

/// `findSpaceForAssetAndUser`.
async fn space_for_asset(db: &mut imora_core::db::Db, asset: Uuid, user: Uuid) -> ApiResult<bool> {
    let mut sql = Sql::default();
    let (asset, user) = (sql.param(asset), sql.param(user));
    sql.push(&format!(
        r#"select "combined"."spaceId" from (
          select "shared_space_asset"."spaceId" from "shared_space_asset"
          inner join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_asset"."spaceId"
          inner join "asset" on "asset"."id" = "shared_space_asset"."assetId" and "asset"."deletedAt" is null
          where "shared_space_asset"."assetId" = {asset}::uuid and "shared_space_member"."userId" = {user}::uuid
          union
          select "shared_space_library"."spaceId" from "shared_space_library"
          inner join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_library"."spaceId"
          inner join "asset" on "asset"."libraryId" = "shared_space_library"."libraryId" and "asset"."id" = {asset}::uuid
            and "asset"."deletedAt" is null and "asset"."isOffline" = false
          where "shared_space_member"."userId" = {user}::uuid
        ) as "combined" limit 1"#
    ));
    Ok(!sql.uuids_column(db).await?.is_empty())
}

/// `AssetService.get`, `space` is the raw `spaceId` query value.
pub async fn get(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid, space: Option<&str>) -> ApiResult<Value> {
    access::require(db, auth, Permission::AssetRead, &[id]).await?;
    let asset = find_full(db, id, auth.user.id).await?.ok_or_else(|| ApiError::bad_request("Asset not found"))?;

    if !auth.shows_metadata() {
        return Ok(map_asset(&asset, &MapOptions { strip_metadata: true, with_stack: true, ..Default::default() }));
    }

    let mut data =
        map_asset(&asset, &MapOptions { viewer: Some(auth.user.id), with_stack: true, ..Default::default() });

    if auth.shared_link.is_some() {
        data.as_object_mut().map(|d| d.shift_remove("owner"));
        data["people"] = json!([]);
    } else if let Some(space) = space.filter(|s| !s.is_empty()) {
        let space: Uuid = space
            .parse()
            .map_err(|_| ApiError::internal(format_args!("invalid input syntax for type uuid: \"{space}\"")))?;
        let mut sql = Sql::default();
        let (space, user) = (sql.param(space), sql.param(auth.user.id));
        sql.push(&format!(
            r#"select "shared_space_member"."spaceId" from "shared_space_member"
            inner join "user" on "user"."id" = "shared_space_member"."userId" and "user"."deletedAt" is null
            where "shared_space_member"."spaceId" = {space}::uuid and "shared_space_member"."userId" = {user}::uuid"#
        ));
        if sql.uuids_column(db).await?.is_empty() {
            return Err(ApiError::forbidden("Not a member of this space"));
        }
        return Err(ApiError::unsupported("viewing an asset inside a shared space"));
    } else if data["ownerId"].as_str() == Some(&auth.user.id.to_string()) {
        // names and birthdays resolve through face identities, which only differ with space profiles.
        let people = data["people"].as_array().is_some_and(|p| !p.is_empty());
        let identities = asset["faces"].as_array().is_some_and(|faces| {
            faces.iter().any(|f| !f["person"]["personGroupId"].is_null() && !f["person"]["identityId"].is_null())
        });
        if people && identities && has_timeline_spaces(db, auth.user.id).await? {
            return Err(ApiError::unsupported("people resolved across shared spaces"));
        }
    } else if space_for_asset(db, id, auth.user.id).await? {
        return Err(ApiError::unsupported("people of an asset shared through a space"));
    } else if let Some(people) = data["people"].as_array_mut() {
        people.retain(|person| person["isHidden"] != true);
    }

    Ok(data)
}

// updating.

/// geonames' country names by alpha 2 and alpha 3 code, from its `countryInfo.txt` like immich 3.3.
fn country_name(code: &str) -> Option<&'static str> {
    static COUNTRIES: std::sync::LazyLock<HashMap<String, &'static str>> = std::sync::LazyLock::new(|| {
        let mut map = HashMap::new();
        for line in include_str!("country_info.tsv").lines() {
            let mut parts = line.split('\t');
            if let (Some(alpha2), Some(alpha3), Some(name)) = (parts.next(), parts.next(), parts.next()) {
                map.insert(alpha2.to_ascii_uppercase(), name);
                map.insert(alpha3.to_ascii_uppercase(), name);
            }
        }
        map
    });
    COUNTRIES.get(&code.to_ascii_uppercase()).copied()
}

/// the i18n-iso-countries names gallery stored and the geonames names that replace them, immich's
/// `RenameGeoNamesCountries` migration.
pub const GEONAMES_RENAMES: [(&str, &str); 32] = [
    ("Åland Islands", "Aland Islands"),
    ("Bonaire, Sint Eustatius and Saba", "Bonaire, Saint Eustatius and Saba"),
    ("Brunei Darussalam", "Brunei"),
    ("Cape Verde", "Cabo Verde"),
    ("Cocos (Keeling) Islands", "Cocos Islands"),
    ("Cote d'Ivoire", "Ivory Coast"),
    ("Cote D'Ivoire", "Ivory Coast"),
    ("Curaçao", "Curacao"),
    ("Czech Republic", "Czechia"),
    ("Falkland Islands (Malvinas)", "Falkland Islands"),
    ("Holy See (Vatican City State)", "Vatican"),
    ("Islamic Republic of Iran", "Iran"),
    ("Lao People's Democratic Republic", "Laos"),
    ("Micronesia, Federated States of", "Micronesia"),
    ("Moldova, Republic of", "Moldova"),
    ("Netherlands", "The Netherlands"),
    ("People's Republic of China", "China"),
    ("Republic of The Gambia", "Gambia"),
    ("Russian Federation", "Russia"),
    ("Saint Barthélemy", "Saint Barthelemy"),
    ("Saint Martin (French part)", "Saint Martin"),
    ("Sint Maarten (Dutch part)", "Sint Maarten"),
    ("State of Palestine", "Palestinian Territory"),
    ("Syrian Arab Republic", "Syria"),
    ("Taiwan, Province of China", "Taiwan"),
    ("The Republic of North Macedonia", "North Macedonia"),
    ("Timor-Leste", "Timor Leste"),
    ("Türkiye", "Turkey"),
    ("United Republic of Tanzania", "Tanzania"),
    ("United States of America", "United States"),
    ("Virgin Islands, British", "British Virgin Islands"),
    ("Virgin Islands, U.S.", "U.S. Virgin Islands"),
];

/// rewrites the stored country names to geonames' ones, or back with `revert`. gallery only ever
/// wrote `Cote d'Ivoire`, so that is the name a revert gives back. returns the rows changed.
pub async fn rename_countries(db: &mut imora_core::db::Db, revert: bool) -> ApiResult<usize> {
    let pairs = GEONAMES_RENAMES.iter().filter(|(old, _)| !revert || *old != "Cote D'Ivoire");
    let mut sql = Sql::default();
    let values: Vec<String> = pairs
        .map(|(old, new)| {
            let (from, to) = if revert { (new, old) } else { (old, new) };
            format!("({}, {})", sql.param(from), sql.param(to))
        })
        .collect();
    sql.push(&format!(
        r#"with "renames" ("old", "new") as (values {}),
        "exif" as (update "asset_exif" set "country" = "renames"."new" from "renames"
            where "country" = "renames"."old" returning 1),
        "steps" as (update "workflow_step"
            set "config" = jsonb_set("config", '{{region,country}}', to_jsonb("renames"."new"))
            from "renames" where "config"->'region'->>'country' = "renames"."old" returning 1)
        select 1 from "exif" union all select 1 from "steps""#,
        values.join(", ")
    ));
    sql.execute(db).await
}

/// `reverseGeocode`: the nearest populated place within 25 km, else the country around the point.
pub async fn reverse_geocode(
    db: &mut imora_core::db::Db,
    latitude: f64,
    longitude: f64,
) -> ApiResult<[Option<String>; 3]> {
    let mut sql = Sql::default();
    let (lat, lon) = (sql.param(latitude), sql.param(longitude));
    sql.push(&format!(
        r#"select "countryCode"::text, "name"::text, "admin1Name"::text from "geodata_places"
        where earth_box(ll_to_earth_public({lat}::float8, {lon}::float8), 25000) @> ll_to_earth_public(latitude, longitude)
        order by (earth_distance(ll_to_earth_public({lat}::float8, {lon}::float8), ll_to_earth_public(latitude, longitude)))
        limit 1"#
    ));
    if let Some(row) = sql.text_rows(db).await?.into_iter().next() {
        let mut columns = row.into_iter();
        let country = columns.next().flatten().and_then(|code| country_name(&code)).map(str::to_string);
        let city = columns.next().flatten();
        let state = columns.next().flatten();
        return Ok([country, state, city]);
    }

    let mut sql = Sql::default();
    let (lat, lon) = (sql.param(latitude), sql.param(longitude));
    sql.push(&format!(
        r#"select "admin_a3"::text from "naturalearth_countries" where "coordinates" @> point({lon}::float8, {lat}::float8) limit 1"#
    ));
    let country = sql.text(db).await?.and_then(|code| country_name(&code)).map(str::to_string);
    Ok([country, None, None])
}

/// luxon's name for the fixed offset of an iso date time, `extractTimeZone`.
fn fixed_zone(date_time: &str) -> Option<String> {
    static ISO: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^\d{4}-?\d{2}-?\d{2}T\d{2}(?::?\d{2}(?::?\d{2}(?:[.,]\d+)?)?)?(Z|[+-]\d{2}(?::?\d{2})?)$")
            .unwrap()
    });
    let offset = ISO.captures(date_time)?.get(1)?.as_str();
    if offset == "Z" {
        return Some("UTC".into());
    }
    let sign = if offset.starts_with('-') { -1 } else { 1 };
    let digits: String = offset[1..].chars().filter(char::is_ascii_digit).collect();
    let hours: i64 = digits.get(0..2)?.parse().ok()?;
    let minutes: i64 = digits.get(2..4).map_or(Ok(0), str::parse).ok()?;
    let total = sign * (hours * 60 + minutes);
    if total == 0 {
        return Some("UTC".into());
    }
    let (h, m) = (total.abs() / 60, total.abs() % 60);
    let sign = if total < 0 { '-' } else { '+' };
    Some(if m == 0 { format!("UTC{sign}{h}") } else { format!("UTC{sign}{h}:{m:02}") })
}

const LOCKABLE: [&str; 7] = ["description", "dateTimeOriginal", "latitude", "longitude", "rating", "timeZone", "tags"];

/// a nullable parameter, `null` when absent.
fn nullable(sql: &mut Sql, value: Option<impl ToString>, cast: &str) -> String {
    value.map_or_else(|| "null".into(), |v| format!("{}{cast}", sql.param(v)))
}

/// `lockedProperties` after appending `columns`, as kysely writes `distinctLocked`.
///
/// the list is a constant in the sql: a text parameter cast to an array hides its length from the
/// planner, which then orders the distinct values differently from gallery's typed parameter.
pub(crate) fn distinct_locked(_sql: &mut Sql, columns: &[&str]) -> String {
    assert!(columns.iter().all(|c| c.chars().all(|ch| ch.is_ascii_alphabetic())), "locked property names are fixed");
    let list = format!("'{{{}}}'", columns.join(","));
    format!(
        r#"nullif(array(select distinct unnest("asset_exif"."lockedProperties" || {list}::character varying[])), '{{}}')"#
    )
}

/// the exif values an update writes, keyed by column in gallery's order.
type Writes = Vec<(&'static str, Option<String>, &'static str)>;

/// `updateExif`: upserts the written columns, locks them, and queues the sidecar write.
/// writes the exif fields the request set, and tells whether it wrote any.
async fn update_exif(db: &mut imora_core::db::Db, id: Uuid, fields: &UpdateFields) -> ApiResult<bool> {
    let mut writes: Writes = Vec::new();
    if let Some(description) = &fields.description {
        writes.push(("description", Some(description.clone()), ""));
    }
    if let Some(date) = &fields.date_time_original {
        writes.push(("dateTimeOriginal", Some(date.clone()), "::timestamptz"));
        if let Some(zone) = fixed_zone(date) {
            writes.push(("timeZone", Some(zone), ""));
        }
    }
    if let Some(latitude) = fields.latitude {
        writes.push(("latitude", Some(latitude.to_string()), "::float8"));
    }
    if let Some(longitude) = fields.longitude {
        writes.push(("longitude", Some(longitude.to_string()), "::float8"));
    }
    if let Some(rating) = fields.rating {
        writes.push(("rating", rating.map(|r| r.to_string()), "::integer"));
    }
    if let (Some(latitude), Some(longitude)) = (fields.latitude, fields.longitude) {
        let [country, state, city] = reverse_geocode(db, latitude, longitude).await?;
        writes.push(("country", country, ""));
        writes.push(("state", state, ""));
        writes.push(("city", city, ""));
    }
    if writes.is_empty() {
        return Ok(false);
    }

    let locked: Vec<&str> = LOCKABLE.iter().copied().filter(|c| writes.iter().any(|(w, _, _)| w == c)).collect();
    let mut sql = Sql::default();
    let mut columns = vec![r#""assetId""#.to_string()];
    let mut values = vec![format!("{}::uuid", sql.param(id))];
    for (column, value, cast) in &writes {
        columns.push(format!(r#""{column}""#));
        values.push(nullable(&mut sql, value.as_ref(), cast));
    }
    columns.push(r#""lockedProperties""#.into());
    values.push(format!("{}::character varying[]", sql.param(format!("{{{}}}", locked.join(",")))));

    // the conflict update follows gallery's column list, restricted to what was written.
    const ORDER: [&str; 29] = [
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
    let mut sets: Vec<String> = ORDER
        .iter()
        .filter(|c| writes.iter().any(|(w, _, _)| w == *c))
        .map(|c| format!(r#""{c}" = "excluded"."{c}""#))
        .collect();
    sets.push(format!(r#""lockedProperties" = {}"#, distinct_locked(&mut sql, &locked)));

    sql.push(&format!(
        r#"insert into "asset_exif" ({}) values ({}) on conflict ("assetId") do update set {}"#,
        columns.join(", "),
        values.join(", "),
        sets.join(", ")
    ));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(true)
}

pub(crate) async fn queue(state: &AppState, items: Vec<JobItem>) -> ApiResult<()> {
    state.jobs.queue_all(items).await.map_err(ApiError::internal)
}

/// `applyVisibilityTransitionSideEffects`: space audit rows and, for locked assets, leaving albums.
async fn visibility_side_effects(
    db: &mut imora_core::db::Db,
    ids: &[Uuid],
    next: &str,
    prior: &HashMap<Uuid, String>,
) -> ApiResult<()> {
    let shareable = |v: Option<&String>| matches!(v.map(String::as_str), Some("timeline" | "archive"));
    let run = |statements: Vec<String>, ids: Vec<Uuid>| async move {
        for statement in statements {
            let mut sql = Sql::default();
            let list = sql.uuids(&ids);
            sql.push(&statement.replace("{ids}", &format!("any({list})")));
            sql.try_execute(&mut db.clone()).await.map_err(ApiError::internal)?;
        }
        Ok::<_, ApiError>(())
    };

    if next == "timeline" || next == "archive" {
        let restore: Vec<Uuid> = ids.iter().copied().filter(|id| !shareable(prior.get(id))).collect();
        if !restore.is_empty() {
            run(
                vec![
                    r#"update "shared_space_asset" set "updatedAt" = clock_timestamp() where "assetId" = {ids}"#.into(),
                    r#"update "album_asset" set "updatedAt" = clock_timestamp() where "assetId" = {ids} and "albumId" in (select "shared_space_album"."albumId" from "shared_space_album")"#.into(),
                    r#"update "album_space_asset" set "updatedAt" = clock_timestamp() where "assetId" = {ids}"#.into(),
                    r#"update "asset_exif" set "updatedAt" = clock_timestamp() where "assetId" = {ids} and "assetId" in (select "asset"."id" from "asset" where "asset"."libraryId" is not null and "asset"."libraryId" in (select "shared_space_library"."libraryId" from "shared_space_library"))"#.into(),
                ],
                restore,
            )
            .await?;
        }
        return Ok(());
    }
    if ids.is_empty() {
        return Ok(());
    }

    let mut statements = Vec::new();
    if next == "locked" {
        statements.push(r#"delete from "album_asset" where "album_asset"."assetId" = {ids}"#.to_string());
        statements.push(r#"delete from "album_space_asset" where "album_space_asset"."assetId" = {ids}"#.to_string());
    }
    statements.push(r#"insert into "shared_space_asset_audit" ("spaceId", "assetId") select "shared_space_asset"."spaceId", "shared_space_asset"."assetId" from "shared_space_asset" where "shared_space_asset"."assetId" = {ids}"#.into());
    if next == "hidden" {
        statements.push(r#"insert into "shared_space_album_asset_audit" ("albumId", "assetId") select "album_asset"."albumId", "album_asset"."assetId" from "album_asset" where "album_asset"."assetId" = {ids} and "album_asset"."albumId" in (select "shared_space_album"."albumId" from "shared_space_album")"#.into());
        statements.push(r#"insert into "album_space_asset_audit" ("albumId", "assetId") select "album_space_asset"."albumId", "album_space_asset"."assetId" from "album_space_asset" where "album_space_asset"."assetId" = {ids}"#.into());
    }
    statements.push(r#"insert into "shared_space_library_asset_audit" ("libraryId", "assetId") select "asset"."libraryId" as "libraryId", "asset"."id" as "assetId" from "asset" where "asset"."id" = {ids} and "asset"."libraryId" is not null and "asset"."libraryId" in (select "shared_space_library"."libraryId" from "shared_space_library")"#.into());
    run(statements, ids.to_vec()).await
}

async fn visibilities(db: &mut imora_core::db::Db, ids: &[Uuid]) -> ApiResult<HashMap<Uuid, String>> {
    let mut sql = Sql::default();
    let list = sql.uuids(ids);
    sql.push(&format!(r#"select "asset"."id", "asset"."visibility" from "asset" where "asset"."id" = any({list})"#));
    Ok(sql
        .text_rows(db)
        .await?
        .into_iter()
        .filter_map(|row| {
            let mut columns = row.into_iter();
            Some((columns.next().flatten()?.parse().ok()?, columns.next().flatten()?))
        })
        .collect())
}

/// sets asset columns, `assetRepository.update` for one asset or `updateAll` for many.
pub(crate) async fn set_assets(
    db: &mut imora_core::db::Db,
    ids: &[Uuid],
    sets: &[(&str, Option<String>, &str)],
) -> ApiResult<()> {
    if ids.is_empty() || sets.is_empty() {
        return Ok(());
    }
    let mut sql = Sql::default();
    let assignments: Vec<String> = sets
        .iter()
        .map(|(column, value, cast)| format!(r#""{column}" = {}"#, nullable(&mut sql, value.as_ref(), cast)))
        .collect();
    let list = sql.uuids(ids);
    sql.push(&format!(r#"update "asset" set {} where "id" = any({list})"#, assignments.join(", ")));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(())
}

async fn owns_all(db: &mut imora_core::db::Db, auth: &AuthContext, ids: &[Uuid]) -> ApiResult<bool> {
    let requested: HashSet<Uuid> = ids.iter().copied().collect();
    let owned = access::check(db, auth, Permission::AssetDelete, &requested).await?;
    Ok(owned.len() == requested.len())
}

/// `AssetService.update`.
pub async fn update(state: &AppState, auth: &AuthContext, id: Uuid, dto: UpdateAsset) -> ApiResult<Value> {
    let db = &mut state.db();
    access::require(db, auth, Permission::AssetUpdate, &[id]).await?;

    if (dto.fields.visibility.is_some() || dto.live_photo_video_id.is_some()) && !owns_all(db, auth, &[id]).await? {
        return Err(ApiError::forbidden("Visibility and live-photo linkage can only be changed on assets you own"));
    }

    let user = auth.user.id;
    let mut previous_motion: Option<Uuid> = None;
    match dto.live_photo_video_id {
        Some(Some(motion)) => {
            let video =
                find_plain(db, motion).await?.ok_or_else(|| ApiError::bad_request("Live photo video not found"))?;
            if video["type"] != "VIDEO" {
                return Err(ApiError::bad_request("Live photo video must be a video"));
            }
            if video["ownerId"].as_str() != Some(&user.to_string()) {
                return Err(ApiError::bad_request("Live photo video does not belong to the user"));
            }
            if video["visibility"] == "timeline" {
                set_assets(db, &[motion], &[("visibility", Some("hidden".into()), "::asset_visibility_enum")]).await?;
                // `AssetHide` runs the purge side effects as if the video left the timeline.
                visibility_side_effects(db, &[motion], "hidden", &HashMap::from([(motion, "timeline".into())])).await?;
            }
        }
        Some(None) => {
            let asset = find_plain(db, id).await?.ok_or_else(|| ApiError::bad_request("Asset not found"))?;
            if let Some(motion) = asset["livePhotoVideoId"].as_str().and_then(|m| m.parse::<Uuid>().ok())
                && let Some(video) = find_plain(db, motion).await?
            {
                let android = state.config.media_location.join("encoded-video");
                if video["originalPath"].as_str().is_some_and(|p| p.starts_with(&*android.to_string_lossy())) {
                    return Err(ApiError::bad_request("Cannot unlink Android motion photos"));
                }
                previous_motion = Some(motion);
            }
        }
        None => {}
    }

    let wrote_metadata = update_exif(db, id, &dto.fields).await?;
    if wrote_metadata {
        queue(state, vec![JobItem::new("SidecarWrite", json!({ "id": id }))]).await?;
    }

    let prior = if dto.fields.visibility.is_some() { visibilities(db, &[id]).await? } else { HashMap::new() };

    let mut sets: Vec<(&str, Option<String>, &str)> = Vec::new();
    if let Some(favorite) = dto.fields.is_favorite {
        sets.push(("isFavorite", Some(favorite.to_string()), "::boolean"));
    }
    if let Some(visibility) = &dto.fields.visibility {
        sets.push(("visibility", Some(visibility.clone()), "::asset_visibility_enum"));
    }
    if let Some(motion) = dto.live_photo_video_id {
        sets.push(("livePhotoVideoId", motion.map(|m| m.to_string()), "::uuid"));
    }
    set_assets(db, &[id], &sets).await?;

    let asset = find_rows(db, &[id], true).await?.into_iter().next();
    if let (Some(motion), Some(asset)) = (previous_motion, &asset) {
        let visibility = asset["visibility"].as_str().unwrap_or("timeline").to_string();
        set_assets(db, &[motion], &[("visibility", Some(visibility), "::asset_visibility_enum")]).await?;
        // `AssetShow` restores the video and regenerates its thumbnails.
        visibility_side_effects(db, &[motion], "timeline", &HashMap::from([(motion, "hidden".into())])).await?;
        queue(state, vec![JobItem::new("AssetGenerateThumbnails", json!({ "id": motion, "notify": true }))]).await?;
    }
    let Some(asset) = asset else {
        return Err(ApiError::bad_request("Asset not found"));
    };

    if let Some(visibility) = &dto.fields.visibility {
        visibility_side_effects(db, &[id], visibility, &prior).await?;
    }

    if !wrote_metadata {
        let mapped = map_asset(&asset, &MapOptions { viewer: Some(user), ..Default::default() });
        state.socket.send("on_asset_update", &user.to_string(), vec![mapped]);
    }

    get(db, auth, id, None).await
}

/// `AssetService.updateAll`.
pub async fn update_all(state: &AppState, auth: &AuthContext, dto: BulkUpdate) -> ApiResult<()> {
    let db = &mut state.db();
    let ids = dto.ids.clone();
    access::require(db, auth, Permission::AssetUpdate, &ids).await?;

    if dto.fields.visibility.is_some() && !owns_all(db, auth, &ids).await? {
        return Err(ApiError::forbidden("Visibility can only be changed on assets you own"));
    }

    let fields = &dto.fields;
    let geo = match (fields.latitude, fields.longitude) {
        (Some(latitude), Some(longitude)) => Some(reverse_geocode(db, latitude, longitude).await?),
        _ => None,
    };

    let mut writes: Writes = Vec::new();
    if let Some(latitude) = fields.latitude {
        writes.push(("latitude", Some(latitude.to_string()), "::float8"));
    }
    if let Some(longitude) = fields.longitude {
        writes.push(("longitude", Some(longitude.to_string()), "::float8"));
    }
    if let Some(rating) = fields.rating {
        writes.push(("rating", rating.map(|r| r.to_string()), "::integer"));
    }
    if let Some(description) = &fields.description {
        writes.push(("description", Some(description.clone()), ""));
    }
    if let Some(date) = &fields.date_time_original {
        writes.push(("dateTimeOriginal", Some(date.clone()), "::timestamptz"));
    }
    if let Some([country, state, city]) = geo {
        writes.push(("country", country, ""));
        writes.push(("state", state, ""));
        writes.push(("city", city, ""));
    }
    if !writes.is_empty() && !ids.is_empty() {
        let locked: Vec<&str> = LOCKABLE.iter().copied().filter(|c| writes.iter().any(|(w, _, _)| w == c)).collect();
        let mut sql = Sql::default();
        let mut sets: Vec<String> = writes
            .iter()
            .map(|(column, value, cast)| format!(r#""{column}" = {}"#, nullable(&mut sql, value.as_ref(), cast)))
            .collect();
        sets.push(format!(r#""lockedProperties" = {}"#, distinct_locked(&mut sql, &locked)));
        let list = sql.uuids(&ids);
        sql.push(&format!(r#"update "asset_exif" set {} where "assetId" = any({list})"#, sets.join(", ")));
        sql.try_execute(db).await.map_err(ApiError::internal)?;
    }

    let extracted = fields.date_time_original.as_deref().and_then(fixed_zone);
    let shifted = dto.date_time_relative.is_some_and(|d| d != 0) || dto.time_zone.is_some() || extracted.is_some();
    if shifted && !ids.is_empty() {
        let mut sql = Sql::default();
        let delta = sql.param(format!("{} minute", dto.date_time_relative.unwrap_or(0)));
        let zone = nullable(&mut sql, dto.time_zone.clone().or(extracted), "");
        let locked = distinct_locked(&mut sql, &["dateTimeOriginal", "timeZone"]);
        let list = sql.uuids(&ids);
        sql.push(&format!(
            r#"update "asset_exif" set "dateTimeOriginal" = "dateTimeOriginal" + {delta}::interval, "timeZone" = {zone},
              "lockedProperties" = {locked} where "assetId" = any({list})"#
        ));
        sql.try_execute(db).await.map_err(ApiError::internal)?;
    }

    let prior = if fields.visibility.is_some() { visibilities(db, &ids).await? } else { HashMap::new() };

    let mut sets: Vec<(&str, Option<String>, &str)> = Vec::new();
    if let Some(favorite) = fields.is_favorite {
        sets.push(("isFavorite", Some(favorite.to_string()), "::boolean"));
    }
    if let Some(visibility) = &fields.visibility {
        sets.push(("visibility", Some(visibility.clone()), "::asset_visibility_enum"));
    }
    if let Some(duplicate) = &dto.duplicate_id {
        sets.push(("duplicateId", duplicate.clone(), "::uuid"));
    }
    set_assets(db, &ids, &sets).await?;

    if let Some(visibility) = &fields.visibility {
        visibility_side_effects(db, &ids, visibility, &prior).await?;
    }

    if !writes.is_empty() || shifted {
        return queue(state, ids.iter().map(|id| JobItem::new("SidecarWrite", json!({ "id": id }))).collect()).await;
    }
    if ids.is_empty() {
        return Ok(());
    }
    let user = auth.user.id;
    for asset in find_rows(db, &ids, false).await? {
        let mapped = map_asset(&asset, &MapOptions { viewer: Some(user), ..Default::default() });
        state.socket.send("on_asset_update", &user.to_string(), vec![mapped]);
    }
    Ok(())
}

/// `AssetService.deleteAll`: to the trash, or marked deleted for gallery's trash job.
pub async fn delete_all(state: &AppState, auth: &AuthContext, dto: BulkDelete) -> ApiResult<()> {
    let db = &mut state.db();
    access::require(db, auth, Permission::AssetDelete, &dto.ids).await?;
    let force = dto.force == Some(true);
    set_assets(
        db,
        &dto.ids,
        &[
            ("deletedAt", Some(js::iso(jiff::Timestamp::now())), "::timestamptz"),
            ("status", Some(if force { "deleted" } else { "trashed" }.into()), "::assets_status_enum"),
        ],
    )
    .await?;
    if force {
        // `AssetDeleteAll`: the trash job deletes what is marked deleted.
        queue(state, vec![JobItem::new("AssetEmptyTrash", json!({}))]).await
    } else {
        imora_core::socket::events::assets_trashed(state, auth.user.id, &dto.ids);
        Ok(())
    }
}

/// `TrashService.restoreAssets`.
pub async fn restore(state: &AppState, auth: &AuthContext, ids: Vec<Uuid>) -> ApiResult<Value> {
    let db = &mut state.db();
    if ids.is_empty() {
        return Ok(json!({ "count": 0 }));
    }
    access::require(db, auth, Permission::AssetDelete, &ids).await?;
    let mut sql = Sql::default();
    let list = sql.uuids(&ids);
    sql.push(&format!(
        r#"update "asset" set "status" = 'active', "deletedAt" = null where "status" = 'trashed' and "id" = any({list})"#
    ));
    sql.try_execute(db).await.map_err(ApiError::internal)?;

    let mut sql = Sql::default();
    let (user, list) = (sql.param(auth.user.id), sql.uuids(&ids));
    sql.push(&format!(
        r#"delete from "asset_duplicate_checksum" where "ownerId" = {user}::uuid
          and "checksum" in (select "checksum" from "asset" where "id" = any({list}))"#
    ));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    imora_core::socket::events::assets_restored(state, auth.user.id, &ids);
    Ok(json!({ "count": ids.len() }))
}

// other reads.

/// `getOcr`: the visible text boxes, as stored while the asset is unedited.
pub async fn ocr(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<String> {
    access::require(db, auth, Permission::AssetRead, &[id]).await?;

    let (edits, size) =
        imora_core::transform::edits_and_size(db, id).await?.ok_or_else(|| ApiError::bad_request("Asset not found"))?;

    let mut sql = Sql::default();
    let asset = sql.param(id);
    sql.push(&format!(
        r#"select '[' || coalesce(string_agg(row_to_json(t)::text, ','), '') || ']' from (
          select "id", "assetId", "x1", "y1", "x2", "y2", "x3", "y3", "x4", "y4", "boxScore", "textScore", "text",
            "isVisible", "updateId", {} as "updatedAt"
          from "asset_ocr" where "asset_ocr"."assetId" = {asset}::uuid and "asset_ocr"."isVisible" = true
        ) as t"#,
        iso(r#""asset_ocr"."updatedAt""#)
    ));
    let text = sql.text(db).await?.unwrap_or_else(|| "[]".into());
    if edits.is_empty() {
        return Ok(text);
    }
    // the boxes follow the photo through its edits, like `transformOcrBoundingBox`.
    let mut rows: Vec<Value> = serde_json::from_str(&text).map_err(ApiError::internal)?;
    for row in &mut rows {
        if let Some(item) = row.as_object_mut() {
            imora_core::transform::ocr_box(item, &imora_core::transform::Edits(&edits), size);
        }
    }
    Ok(Value::Array(rows).to_string())
}

/// the `AssetHide` listeners: the owner's clients drop the asset and shared spaces purge it.
pub async fn asset_hidden(state: &AppState, asset: &str, owner: &str) -> anyhow::Result<()> {
    for statement in [
        r#"insert into "shared_space_asset_audit" ("spaceId", "assetId") select "shared_space_asset"."spaceId", "shared_space_asset"."assetId" from "shared_space_asset" where "shared_space_asset"."assetId" in ($1::uuid)"#,
        r#"insert into "shared_space_album_asset_audit" ("albumId", "assetId") select "album_asset"."albumId", "album_asset"."assetId" from "album_asset" where "album_asset"."assetId" in ($1::uuid) and "album_asset"."albumId" in (select "shared_space_album"."albumId" from "shared_space_album")"#,
        r#"insert into "album_space_asset_audit" ("albumId", "assetId") select "album_space_asset"."albumId", "album_space_asset"."assetId" from "album_space_asset" where "album_space_asset"."assetId" in ($1::uuid)"#,
        r#"insert into "shared_space_library_asset_audit" ("libraryId", "assetId") select "asset"."libraryId" as "libraryId", "asset"."id" as "assetId" from "asset" where "asset"."id" in ($1::uuid) and "asset"."libraryId" is not null and "asset"."libraryId" in (select "shared_space_library"."libraryId" from "shared_space_library")"#,
    ] {
        imora_core::jobs::db::execute(state, statement, vec![asset.to_owned()]).await?;
    }
    state.socket.send("on_asset_hidden", owner, vec![json!(asset)]);
    Ok(())
}

/// hides the motion half of a live photo.
pub async fn set_visibility_hidden(state: &AppState, id: &str) -> anyhow::Result<()> {
    imora_core::jobs::db::execute(
        state,
        r#"update "asset" set "id" = $1::uuid, "visibility" = 'hidden' where "id" = $2::uuid"#,
        vec![id.to_owned(), id.to_owned()],
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fixed_zones_like_luxon() {
        assert_eq!(fixed_zone("2024-01-01T10:00:00Z").as_deref(), Some("UTC"));
        assert_eq!(fixed_zone("2024-01-01T10:00:00+02:00").as_deref(), Some("UTC+2"));
        assert_eq!(fixed_zone("2024-01-01T10:00:00.123-05:30").as_deref(), Some("UTC-5:30"));
        assert_eq!(fixed_zone("2024-01-01T10:00:00+00:00").as_deref(), Some("UTC"));
        assert_eq!(fixed_zone("2024-01-01T10:00:00"), None);
        assert_eq!(fixed_zone("nope"), None);
    }

    #[test]
    fn finds_country_names() {
        assert_eq!(country_name("us"), Some("United States"));
        assert_eq!(country_name("GBR"), Some("United Kingdom"));
        assert_eq!(country_name("NL"), Some("The Netherlands"));
        assert_eq!(country_name("XK"), Some("Kosovo"));
        assert_eq!(country_name("XX"), None);
    }
}
