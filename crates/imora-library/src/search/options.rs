use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

use futures_util::{
    FutureExt,
    future::{BoxFuture, Shared, join_all},
};
use icu_collator::{Collator, CollatorBorrowed, options::CollatorOptions};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::{Db, Executor, raw::Sql},
    error::{ApiError, ApiResult},
    favorites, person_sidecar,
    state::AppState,
};

use super::{
    asset_filter::{self, AssetFilter},
    builder::{self, Options},
    date,
    dto::{DIMENSIONS, Search, SearchOptions},
    elevated,
    facets::create_candidates,
    resolve_smart, scoped_spaces, space_scope,
};
use crate::timeline::{self, TimeBucketQuery};

/// a key recomputes at most this often while its watermark keeps moving.
const REFRESH_INTERVAL: Duration = Duration::from_secs(30);
/// a result computed longer ago than this is never served stale.
const MAX_STALE: Duration = Duration::from_secs(10 * 60);
const CACHE_SIZE: usize = 2000;

const IN_ALBUM: &str = r#"exists (select from "album_asset" where "album_asset"."assetId" = "asset"."id")"#;
const FACET_EXIF: &str = r#"inner join "asset_exif" as "facet_exif" on "facet_exif"."assetId" = "asset"."id""#;
/// the faces of the asset and their people, the viewer's or the face owner's.
fn facet_people(sql: &mut Sql, viewer: Uuid) -> String {
    format!(
        r#"inner join "asset_face" as "facet_face" on "facet_face"."assetId" = "asset"."id" inner join "person" as "facet_person" on "facet_person"."personGroupId" = "facet_face"."personGroupId" and "facet_person"."ownerId" in ({}::uuid, "facet_face"."ownerId")"#,
        sql.param(viewer)
    )
}
const LIVE_PERSON_FACE: [&str; 2] =
    [r#""facet_person"."isHidden" = false"#, r#""facet_face"."deletedAt" is null and "facet_face"."isVisible""#];

/// the filter a list ignores, so the user can switch value or widen a union.
#[derive(Clone, Copy, PartialEq)]
enum Facet {
    Time,
    Places,
    Cameras,
    Tags,
    Ratings,
    MediaTypes,
    Favorites,
    Albums,
}

/// the request filters without the mode fields, `SearchOptionsFilters`.
#[derive(Clone)]
struct Filters {
    s: Search,
    with_partners: Option<bool>,
}

/// the exif filters asking for no value, which `/timeline/buckets` cannot express.
#[derive(Clone, Default)]
struct Nulls {
    country: bool,
    state: bool,
    city: bool,
    make: bool,
    model: bool,
    lens_model: bool,
    rating: bool,
}

impl Nulls {
    fn conditions(&self, sql: &mut Sql) -> Vec<String> {
        let none = |null: bool| null.then_some(None);
        AssetFilter {
            country: none(self.country),
            state: none(self.state),
            city: none(self.city),
            make: none(self.make),
            model: none(self.model),
            lens_model: none(self.lens_model),
            rating: self.rating.then_some(None),
            ..Default::default()
        }
        .conditions(sql)
    }
}

/// the ocr filter of `withTimeBucketAssetFilters`, which imora's timeline leaves out.
fn with_ocr(sql: &mut Sql, ocr: &Option<String>, joins: &mut String, conditions: &mut Vec<String>) {
    if let Some(ocr) = ocr.as_deref().filter(|ocr| !ocr.is_empty()) {
        joins.push_str(r#" inner join "ocr_search" on "asset"."id" = "ocr_search"."assetId""#);
        let text = sql.param(imora_core::text::tokenize_for_search(ocr).join(" "));
        conditions.push(format!("f_unaccent(ocr_search.text) %>> f_unaccent({text})"));
    }
}

/// a request resolved as its results call resolves it.
enum Resolved {
    /// `/timeline/buckets`: tags match any, rating is a minimum.
    Browse { timeline: timeline::Options, nulls: Nulls, ocr: Option<String>, untagged: bool },
    /// `/search/smart` over the smart search candidates: tags match all.
    Query { options: Options },
}

/// a request's asset set, before any select.
struct Set {
    joins: String,
    conditions: Vec<String>,
}

impl Set {
    fn from(&self, joins: &str, conditions: &[&str]) -> String {
        let all: Vec<&str> = self.conditions.iter().map(String::as_str).chain(conditions.iter().copied()).collect();
        format!(r#"from "asset"{}{joins} where {}"#, self.joins, all.join(" and "))
    }

    fn exists(&self, joins: &str, conditions: &[&str]) -> String {
        format!("exists (select 1 {})", self.from(joins, conditions))
    }
}

impl Resolved {
    /// the set with `facet`'s own filter dropped.
    fn set(&self, sql: &mut Sql, facet: Option<Facet>, viewer: Uuid) -> ApiResult<Set> {
        match self {
            Resolved::Browse { timeline, nulls, ocr, untagged } => {
                let (mut options, mut nulls) = (timeline.clone(), nulls.clone());
                let q = &mut options.query;
                match facet {
                    Some(Facet::Time) => (q.taken_after, q.taken_before) = (None, None),
                    Some(Facet::Places) => {
                        (q.country, q.state, q.city) = (None, None, None);
                        (nulls.country, nulls.state, nulls.city) = (false, false, false);
                    }
                    Some(Facet::Cameras) => {
                        (q.make, q.model) = (None, None);
                        (nulls.make, nulls.model) = (false, false);
                    }
                    Some(Facet::Tags) => options.tag_ids.clear(),
                    Some(Facet::Ratings) => (q.rating, nulls.rating) = (None, false),
                    Some(Facet::MediaTypes) => q.asset_type = None,
                    Some(Facet::Albums) => (q.is_in_album, q.is_not_in_album) = (None, None),
                    Some(Facet::Favorites) | None => {}
                }
                let (mut joins, mut conditions) = timeline::filters(sql, &options, Some(viewer))?;
                conditions.extend(nulls.conditions(sql));
                with_ocr(sql, ocr, &mut joins, &mut conditions);
                if *untagged && facet != Some(Facet::Tags) {
                    conditions.push(builder::NO_TAGS.into());
                }
                Ok(Set { joins, conditions })
            }
            Resolved::Query { options } => {
                let mut o = options.clone();
                match facet {
                    Some(Facet::Time) => (o.taken_after, o.taken_before) = (None, None),
                    Some(Facet::Places) => (o.country, o.state, o.city) = (None, None, None),
                    Some(Facet::Cameras) => (o.make, o.model) = (None, None),
                    // untagged goes, choosing a tag replaces it. the tags themselves are all of them.
                    Some(Facet::Tags) if o.tag_ids == Some(None) => o.tag_ids = None,
                    Some(Facet::Ratings) => o.rating = None,
                    Some(Facet::MediaTypes) => o.asset_type = None,
                    Some(Facet::Favorites) => o.is_favorite = None,
                    Some(Facet::Albums) => (o.is_in_album, o.is_not_in_album) = (false, false),
                    _ => {}
                }
                let built = asset_filter::build_with_local_taken(sql, &o);
                let mut conditions = built.conditions;
                conditions.push(
                    r#""asset"."id" in (select "candidates"."id" from smart_search_facet_candidates as "candidates")"#
                        .into(),
                );
                Ok(Set { joins: built.joins.iter().map(|join| format!(" {join}")).collect(), conditions })
            }
        }
    }

    /// the favorites probe's set: browse asks the favorites request itself, query drops the filter.
    fn favorites(&self, sql: &mut Sql, viewer: Uuid) -> ApiResult<(Set, Option<String>)> {
        match self {
            Resolved::Browse { timeline, nulls, ocr, .. } => {
                let mut options = timeline.clone();
                options.query.is_favorite = Some(true);
                let (mut joins, mut conditions) = timeline::filters(sql, &options, Some(viewer))?;
                conditions.extend(nulls.conditions(sql));
                with_ocr(sql, ocr, &mut joins, &mut conditions);
                Ok((Set { joins, conditions }, None))
            }
            Resolved::Query { .. } => {
                let set = self.set(sql, Some(Facet::Favorites), viewer)?;
                Ok((set, Some(favorites::filter(sql, viewer, true))))
            }
        }
    }

    fn tag_ids(&self) -> Vec<Uuid> {
        match self {
            Resolved::Browse { timeline, .. } => timeline.tag_ids.clone(),
            Resolved::Query { options } => options.tag_ids.clone().flatten().unwrap_or_default(),
        }
    }

    fn person_ids(&self) -> &[Uuid] {
        match self {
            Resolved::Browse { timeline, .. } => &timeline.person_ids,
            Resolved::Query { options } => &options.person_ids,
        }
    }
}

fn collator() -> ApiResult<CollatorBorrowed<'static>> {
    Collator::try_new(Default::default(), CollatorOptions::default()).map_err(ApiError::internal)
}

fn count(value: &Value) -> i64 {
    value["count"].as_i64().unwrap_or_default()
}

/// `groupCounts`: `(parent, child, count)` rows folded into parents with their children, most
/// assets first. a parent counts its rows with no child too, only named children are listed.
fn group_counts(rows: &[Value], collator: &CollatorBorrowed<'_>, parent: &str, child: &str, children: &str) -> Value {
    let mut groups: Vec<(String, i64)> = Vec::new();
    let mut named: HashMap<String, Vec<(String, i64)>> = HashMap::new();
    for row in rows {
        let key = row["key"].as_str().unwrap_or_default();
        match groups.iter_mut().find(|group| group.0 == key) {
            Some(group) => group.1 += count(row),
            None => groups.push((key.to_string(), count(row))),
        }
        if let Some(name) = row["child"].as_str().filter(|name| !name.is_empty()) {
            named.entry(key.to_string()).or_default().push((name.to_string(), count(row)));
        }
    }
    let by_count = |a: &(String, i64), b: &(String, i64)| b.1.cmp(&a.1).then_with(|| collator.compare(&a.0, &b.0));
    groups.sort_by(by_count);
    groups
        .into_iter()
        .map(|(key, total)| {
            let mut list = named.remove(&key).unwrap_or_default();
            list.sort_by(by_count);
            let list: Vec<Value> = list.into_iter().map(|(name, n)| json!({ child: name, "count": n })).collect();
            json!({ parent: key, "count": total, children: list })
        })
        .collect()
}

async fn availability(db: &mut dyn Executor, resolved: &Resolved, viewer: Uuid) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let mut probes: Vec<(&str, String)> = Vec::new();
    let base = resolved.set(&mut sql, None, viewer)?;
    probes.push(("hasAssets", base.exists("", &[])));
    let mut people = LIVE_PERSON_FACE.to_vec();
    people.push(r#"nullif("facet_person"."name", '') is not null"#);
    let joins = format!(" {}", facet_people(&mut sql, viewer));
    probes.push(("hasPeople", base.exists(&joins, &people)));
    let tags = resolved.set(&mut sql, Some(Facet::Tags), viewer)?;
    let tagged = r#"exists (select from "tag_asset" where "tag_asset"."assetId" = "asset"."id")"#;
    probes.push(("hasTags", tags.exists("", &[tagged])));
    for (name, facet, condition) in [
        ("hasPlaces", Facet::Places, r#"nullif("facet_exif"."country", '') is not null"#),
        ("hasCameras", Facet::Cameras, r#"nullif("facet_exif"."make", '') is not null"#),
        ("hasRatings", Facet::Ratings, r#""facet_exif"."rating" > 0"#),
    ] {
        let set = resolved.set(&mut sql, Some(facet), viewer)?;
        probes.push((name, set.exists(&format!(" {FACET_EXIF}"), &[condition])));
    }
    let types = resolved.set(&mut sql, Some(Facet::MediaTypes), viewer)?;
    probes.push(("hasImages", types.exists("", &[r#""asset"."type" = 'IMAGE'"#])));
    probes.push(("hasVideos", types.exists("", &[r#""asset"."type" = 'VIDEO'"#])));
    let (favorite, condition) = resolved.favorites(&mut sql, viewer)?;
    probes.push(("hasFavorites", favorite.exists("", &condition.iter().map(String::as_str).collect::<Vec<_>>())));
    let albums = resolved.set(&mut sql, Some(Facet::Albums), viewer)?;
    probes.push(("hasAssetsInAlbum", albums.exists("", &[IN_ALBUM])));
    let not_in_album = format!("not {IN_ALBUM}");
    probes.push(("hasAssetsNotInAlbum", albums.exists("", &[&not_in_album])));

    let fields: Vec<String> = probes.iter().map(|(name, probe)| format!("'{name}', {probe}")).collect();
    sql.push(&format!("select json_build_object({})::text", fields.join(", ")));
    Ok(sql.json_row(db).await?.unwrap_or_default())
}

/// `getSearchOptions` of the repository: the requested dimensions over the resolved request.
async fn compute(
    db: &mut dyn Executor,
    resolved: &Resolved,
    dimensions: &[&str],
    viewer: Uuid,
) -> ApiResult<Map<String, Value>> {
    let want = |dimension: &str| dimensions.contains(&dimension);
    let collator = collator()?;
    let mut out = Map::new();

    if want("availability") {
        out.insert("availability".into(), availability(db, resolved, viewer).await?);
    }

    if want("total") {
        let mut sql = Sql::default();
        let set = resolved.set(&mut sql, None, viewer)?;
        sql.push(&format!("select count(*)::text {}", set.from("", &[])));
        let total: i64 = sql.text(db).await?.and_then(|total| total.parse().ok()).unwrap_or_default();
        out.insert("total".into(), total.into());
    }

    if want("time") {
        let mut sql = Sql::default();
        let set = resolved.set(&mut sql, Some(Facet::Time), viewer)?;
        let bucket = r#"(date_trunc('MONTH', "asset"."localDateTime" AT TIME ZONE 'UTC') AT TIME ZONE 'UTC' AT TIME ZONE 'UTC')::date::text"#;
        sql.push(&format!(
            r#"select json_build_object('timeBucket', t."timeBucket", 'count', t."count")::text from (select {bucket} as "timeBucket", count(*) as "count" {} group by 1 order by 1 desc) as t"#,
            set.from("", &[])
        ));
        out.insert("timeBuckets".into(), sql.json_rows(db).await?.into());
    }

    for (dimension, key, parent, child, children, facet) in [
        ("places", "countries", "country", "city", "cities", Facet::Places),
        ("cameras", "cameraMakes", "make", "model", "models", Facet::Cameras),
    ] {
        if !want(dimension) {
            continue;
        }
        let mut sql = Sql::default();
        let set = resolved.set(&mut sql, Some(facet), viewer)?;
        let not_empty = format!(r#""facet_exif"."{parent}" is not null and "facet_exif"."{parent}" != ''"#);
        sql.push(&format!(
            r#"select json_build_object('key', "facet_exif"."{parent}", 'child', "facet_exif"."{child}", 'count', count(*))::text {} group by "facet_exif"."{parent}", "facet_exif"."{child}""#,
            set.from(&format!(" {FACET_EXIF}"), &[&not_empty])
        ));
        let rows = sql.json_rows(db).await?;
        out.insert(key.into(), group_counts(&rows, &collator, parent, child, children));
    }

    if want("ratings") {
        let mut sql = Sql::default();
        let set = resolved.set(&mut sql, Some(Facet::Ratings), viewer)?;
        sql.push(&format!(
            r#"select json_build_object('rating', "facet_exif"."rating", 'count', count(*))::text {} group by "facet_exif"."rating" order by "facet_exif"."rating""#,
            set.from(&format!(" {FACET_EXIF}"), &[r#""facet_exif"."rating" > 0"#])
        ));
        out.insert("ratings".into(), sql.json_rows(db).await?.into());
    }

    if want("mediaTypes") {
        let mut sql = Sql::default();
        let set = resolved.set(&mut sql, Some(Facet::MediaTypes), viewer)?;
        sql.push(&format!(
            r#"select json_build_object('type', "asset"."type", 'count', count(*))::text {} group by "asset"."type" order by "asset"."type""#,
            set.from("", &[])
        ));
        out.insert("mediaTypes".into(), sql.json_rows(db).await?.into());
    }

    if want("tags") {
        let mut sql = Sql::default();
        let set = resolved.set(&mut sql, Some(Facet::Tags), viewer)?;
        // a tag counts the assets carrying it or a child of it, what filtering by it matches.
        let joins = r#" inner join "tag_asset" as "facet_tag_asset" on "facet_tag_asset"."assetId" = "asset"."id" inner join "tag_closure" as "facet_closure" on "facet_closure"."id_descendant" = "facet_tag_asset"."tagId" inner join "tag" as "facet_tag" on "facet_tag"."id" = "facet_closure"."id_ancestor""#;
        sql.push(&format!(
            r#"select json_build_object('id', "facet_tag"."id", 'value', "facet_tag"."value", 'count', count(distinct "asset"."id"))::text {} group by "facet_tag"."id", "facet_tag"."value""#,
            set.from(joins, &[])
        ));
        let selected = resolved.tag_ids();
        let mut tags = sql.json_rows(db).await?;
        for tag in &mut tags {
            let id = tag["id"].as_str().and_then(|id| id.parse::<Uuid>().ok());
            tag["isSelected"] = id.is_some_and(|id| selected.contains(&id)).into();
        }
        tags.sort_by(|a, b| {
            count(b).cmp(&count(a)).then_with(|| {
                collator.compare(a["value"].as_str().unwrap_or_default(), b["value"].as_str().unwrap_or_default())
            })
        });
        out.insert("tags".into(), tags.into());
    }

    if want("people") {
        let mut sql = Sql::default();
        let set = resolved.set(&mut sql, None, viewer)?;
        let joins = format!(" {}", facet_people(&mut sql, viewer));
        let viewer = sql.param(viewer);
        // one entry per group, named by the viewer's person when they have one.
        sql.push(&format!(
            r#"select json_build_object('id', "facet_person"."personGroupId", 'name', (array_agg("facet_person"."name" order by "facet_person"."ownerId" = {viewer}::uuid desc, "facet_person"."ownerId"))[1], 'isPet', {is_pet}, 'count', count(distinct "asset"."id"))::text {from} group by "facet_person"."personGroupId""#,
            is_pet = person_sidecar::is_pet(r#""facet_person""#),
            from = set.from(&joins, &LIVE_PERSON_FACE)
        ));
        let rows = sql.json_rows(db).await?;
        let selected = resolved.person_ids();
        let name = |row: &Value| row["name"].as_str().unwrap_or_default().to_string();
        let unnamed = rows.iter().any(|row| name(row).is_empty());
        let mut people: Vec<Value> = rows
            .iter()
            .filter(|row| !name(row).is_empty())
            .map(|row| {
                let id = &row["id"];
                let selected =
                    id.as_str().and_then(|id| id.parse::<Uuid>().ok()).is_some_and(|id| selected.contains(&id));
                json!({
                    "id": id,
                    "filterId": id,
                    "name": row["name"],
                    "primaryProfile": { "type": "user-person", "id": id },
                    "count": row["count"],
                    "isSelected": selected,
                    "isPet": row["isPet"]})
            })
            .collect();
        let text = |row: &Value, key: &str| row[key].as_str().unwrap_or_default().to_string();
        people.sort_by(|a, b| {
            count(b)
                .cmp(&count(a))
                .then_with(|| collator.compare(&text(a, "name"), &text(b, "name")))
                .then_with(|| collator.compare(&text(a, "id"), &text(b, "id")))
        });
        out.insert("people".into(), people.into());
        out.insert("hasUnnamedPeople".into(), unnamed.into());
    }

    Ok(out)
}

/// `checkBrowseRequest`, the checks `/timeline/buckets` makes before any access check.
fn check_browse(f: &Filters, album_ids: Option<&[Uuid]>) -> ApiResult<()> {
    let s = &f.s;
    let visibility = s.visibility.as_deref();
    if album_ids.is_some_and(|ids| ids.len() > 1) {
        return Err(ApiError::bad_request("Browse mode takes at most one album"));
    }
    if (s.space_id.is_some() || album_ids.is_some()) && matches!(visibility, Some("hidden" | "locked")) {
        return Err(ApiError::bad_request(
            "Hidden and locked assets are not available when browsing a shared space or album",
        ));
    }
    // the favorites screen may leave the visibility unset, `isFavoritesAcrossScope`.
    let favorites_across = s.is_favorite == Some(true) && visibility.is_none();
    let archive_or_unset = visibility == Some("archive") || (visibility.is_none() && !favorites_across);
    if f.with_partners == Some(true) && (archive_or_unset || visibility == Some("locked")) {
        return Err(ApiError::bad_request(
            "withPartners is only supported for non-archived, non-trashed, non-locked assets",
        ));
    }
    if s.with_shared_spaces == Some(true) && archive_or_unset {
        return Err(ApiError::bad_request("withSharedSpaces is only supported for non-archived, non-trashed assets"));
    }
    Ok(())
}

fn album_ids(s: &Search) -> Option<&[Uuid]> {
    s.album_ids.as_deref().filter(|ids| !ids.is_empty())
}

/// `resolveBrowse`: the `/timeline/buckets` request with the same filters.
async fn resolve_browse(db: &mut Db, auth: &AuthContext, f: &Filters) -> ApiResult<Resolved> {
    let s = &f.s;
    let album_id = album_ids(s).map(|ids| ids[0]);
    // only the unscoped timeline defaults to the caller's assets, an album or space states its own.
    let user_id = (s.space_id.is_none() && album_id.is_none()).then_some(auth.user.id);
    let value = |value: &Option<Option<String>>| value.clone().flatten();
    let null = |value: &Option<Option<String>>| matches!(value, Some(None));
    let query = TimeBucketQuery {
        bucket_size: "month".into(),
        user_id,
        album_id,
        is_favorite: s.is_favorite,
        is_not_in_album: s.is_not_in_album,
        is_in_album: s.is_in_album,
        with_stacked: s.with_stacked,
        with_partners: f.with_partners,
        with_shared_spaces: s.with_shared_spaces,
        space_id: s.space_id,
        person_ids: s.person_ids.clone(),
        space_person_ids: s.space_person_ids.clone(),
        tag_ids: s.tag_ids.clone().flatten(),
        city: value(&s.city),
        country: value(&s.country),
        make: value(&s.make),
        model: value(&s.model),
        lens_model: value(&s.lens_model),
        state: value(&s.state),
        owner_id: s.owner_id,
        original_file_name: s.original_file_name.clone(),
        description: s.description.clone(),
        rating: s.rating.flatten(),
        asset_type: s.asset_type.clone(),
        taken_after: date(&s.taken_after),
        taken_before: date(&s.taken_before),
        visibility: s.visibility.clone(),
        ..Default::default()
    };
    let nulls = Nulls {
        country: null(&s.country),
        state: null(&s.state),
        city: null(&s.city),
        make: null(&s.make),
        model: null(&s.model),
        lens_model: null(&s.lens_model),
        rating: matches!(s.rating, Some(None)),
    };
    let timeline = timeline::options(db, auth, query).await?;
    let ocr = s.ocr.clone();
    Ok(Resolved::Browse { timeline, nulls, ocr, untagged: matches!(s.tag_ids, Some(None)) })
}

/// `resolveQuery`: the `/search/smart` request with the same filters, its candidates created on `tx`.
async fn resolve_query(
    state: &AppState,
    db: &mut Db,
    tx: &mut dyn Executor,
    auth: &AuthContext,
    f: &Filters,
) -> ApiResult<Resolved> {
    let mut s = f.s.clone();
    s.with_stacked = None;
    let resolved = resolve_smart(state, db, auth, &s, false).await?;
    // `withFavoriteSpaces`, the favorites probe spans every space the caller belongs to.
    scoped_spaces(db, auth, s.with_shared_spaces == Some(true), true).await?;
    create_candidates(tx, &resolved).await?;
    let mut options = resolved.options.clone();
    options.person_ids = resolved.people.person_ids.clone();
    options.identity_ids = resolved.people.identity_ids.clone();
    options.force_empty = resolved.people.force_empty;
    Ok(Resolved::Query { options })
}

async fn compute_browse(
    state: AppState,
    auth: AuthContext,
    f: Filters,
    dimensions: Vec<&'static str>,
) -> ApiResult<Map<String, Value>> {
    let mut db = state.db();
    let resolved = resolve_browse(&mut db, &auth, &f).await?;
    compute(&mut db, &resolved, &dimensions, auth.user.id).await
}

/// `isUnfiltered`: nothing but the scope, what every search opens on.
fn is_unfiltered(f: &Filters) -> bool {
    let s = &f.s;
    let list = |ids: Option<usize>| ids.is_none_or(|len| len == 0);
    list(s.person_ids.as_ref().map(Vec::len))
        && list(s.space_person_ids.as_ref().map(Vec::len))
        && s.tag_ids.as_ref().is_none_or(|ids| ids.as_ref().is_some_and(Vec::is_empty))
        && [&s.country, &s.state, &s.city, &s.make, &s.model, &s.lens_model].iter().all(|value| value.is_none())
        && s.rating.is_none()
        && s.asset_type.is_none()
        && [s.is_favorite, s.is_in_album, s.is_not_in_album].iter().all(Option::is_none)
        && [&s.ocr, &s.description, &s.original_file_name, &s.taken_after, &s.taken_before].iter().all(|v| v.is_none())
}

/// `ownFilterKeys`, the filters a list ignores in browse mode.
fn without_own(f: &Filters, dimension: &str) -> Option<Filters> {
    let mut f = f.clone();
    let s = &mut f.s;
    match dimension {
        "time" => (s.taken_after, s.taken_before) = (None, None),
        "places" => (s.country, s.state, s.city) = (None, None, None),
        "cameras" => (s.make, s.model) = (None, None),
        "ratings" => s.rating = None,
        "mediaTypes" => s.asset_type = None,
        "tags" => s.tag_ids = None,
        _ => return None,
    }
    Some(f)
}

/// the keys of a result one dimension owns.
fn pick(result: &Map<String, Value>, dimension: &str) -> Map<String, Value> {
    let keys: &[&str] = match dimension {
        "availability" => &["availability"],
        "total" => &["total"],
        "time" => &["timeBuckets"],
        "people" => &["people", "hasUnnamedPeople"],
        "tags" => &["tags"],
        "places" => &["countries"],
        "cameras" => &["cameraMakes"],
        "ratings" => &["ratings"],
        _ => &["mediaTypes"],
    };
    keys.iter().filter_map(|key| Some((key.to_string(), result.get(*key)?.clone()))).collect()
}

type Part = Shared<BoxFuture<'static, Result<Map<String, Value>, String>>>;

struct Entry {
    id: u64,
    watermark: String,
    value: Part,
    settled: Option<Map<String, Value>>,
    computed_at: Instant,
    refreshed_at: Option<Instant>,
    refreshing: bool,
    used: u64,
}

#[derive(Default)]
struct Cache {
    entries: HashMap<String, Entry>,
    tick: u64,
}

impl Cache {
    fn next(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    fn insert(&mut self, key: String, mut entry: Entry) {
        entry.used = self.next();
        self.entries.insert(key, entry);
        if self.entries.len() > CACHE_SIZE
            && let Some(oldest) = self.entries.iter().min_by_key(|(_, entry)| entry.used).map(|(key, _)| key.clone())
        {
            self.entries.remove(&oldest);
        }
    }
}

/// per process, like gallery's per worker cache.
static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);

/// `getSearchOptionsWatermark`: the newest write of every table the options read, the write
/// counters for the tables without an indexed update column. global, so it only ever invalidates
/// too often.
async fn watermark(db: &mut Db) -> ApiResult<String> {
    let latest =
        |table: &str, column: &str| format!(r#"(SELECT "{column}" FROM {table} ORDER BY "{column}" DESC LIMIT 1)"#);
    let mut parts: Vec<String> = [
        "asset",
        "asset_exif",
        "asset_favorite",
        "album",
        "album_asset",
        "album_user",
        "album_space_asset",
        "partner",
        "person",
        "tag",
        "face_identity",
        "face_identity_face",
        "shared_space",
        "shared_space_member",
        "shared_space_asset",
        "shared_space_album",
        "shared_space_album_hidden",
        "shared_space_library",
        "shared_space_person",
        "library",
    ]
    .iter()
    .map(|table| latest(table, "updateId"))
    .collect();
    parts.extend(
        [
            "asset_audit",
            "asset_face_audit",
            "asset_favorite_audit",
            "album_asset_audit",
            "album_space_asset_audit",
            "partner_audit",
            "person_audit",
            "shared_space_asset_audit",
            "shared_space_member_audit",
            "shared_space_album_audit",
            "shared_space_album_hidden_audit",
            "shared_space_library_audit",
        ]
        .iter()
        .map(|table| latest(table, "id")),
    );
    parts.push(
        r#"(SELECT string_agg(relname || ':' || (n_tup_ins + n_tup_upd + n_tup_del), ',' ORDER BY relname) FROM pg_stat_user_tables WHERE relname IN ('tag_asset', 'tag_closure', 'asset_face', 'shared_space_person_face', 'ocr_search'))"#.into(),
    );
    let mut sql = Sql::default();
    sql.push(&format!("SELECT concat_ws('|', {})", parts.join(", ")));
    Ok(sql.text(db).await?.unwrap_or_default())
}

/// `fromCache`: the unfiltered state per user, scope and dimension, valid while the watermark holds.
/// after a change the last result is served at once, flagged `stale`, while one background
/// computation per key refreshes it.
async fn from_cache(
    state: &AppState,
    auth: &AuthContext,
    f: &Filters,
    dimensions: &[&'static str],
) -> ApiResult<Map<String, Value>> {
    let watermark = watermark(&mut state.db()).await?;
    let s = &f.s;
    let scope = json!([
        s.with_shared_spaces,
        f.with_partners,
        s.with_stacked,
        s.visibility,
        s.space_id,
        s.album_ids,
        s.owner_id
    ]);
    let key = |dimension: &str| format!("{}|{scope}|{dimension}", auth.user.id);
    let now = Instant::now();

    enum Slot {
        Pending(Part),
        Ready(Map<String, Value>),
    }
    let mut slots: HashMap<&str, Slot> = HashMap::new();
    let (mut missing, mut refresh, mut stale) = (Vec::new(), Vec::new(), false);
    {
        let mut cache = CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let tick = cache.next();
        for &dimension in dimensions {
            match cache.entries.get_mut(&key(dimension)) {
                Some(entry) if entry.watermark == watermark => {
                    entry.used = tick;
                    slots.insert(dimension, Slot::Pending(entry.value.clone()));
                }
                Some(entry) if entry.settled.is_some() && now.duration_since(entry.computed_at) <= MAX_STALE => {
                    entry.used = tick;
                    slots.insert(dimension, Slot::Ready(entry.settled.clone().unwrap_or_default()));
                    stale = true;
                    let due = entry.refreshed_at.is_none_or(|at| now.duration_since(at) >= REFRESH_INTERVAL);
                    if !entry.refreshing && due {
                        entry.refreshing = true;
                        entry.refreshed_at = Some(now);
                        refresh.push(dimension);
                    }
                }
                _ => missing.push(dimension),
            }
        }
    }

    let store = |wanted: Vec<&'static str>, refreshing: bool| -> Vec<(&'static str, Part)> {
        static ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let computed = compute_browse(state.clone(), auth.clone(), f.clone(), wanted.clone())
            .map(|result| result.map_err(|error| error.message))
            .boxed()
            .shared();
        let parts: Vec<(&'static str, Part)> = wanted
            .iter()
            .map(|&dimension| {
                let part = computed.clone().map(move |result| result.map(|map| pick(&map, dimension))).boxed().shared();
                (dimension, part)
            })
            .collect();
        let keys: Vec<(&'static str, String)> = wanted.iter().map(|&dimension| (dimension, key(dimension))).collect();
        if !refreshing {
            let mut cache = CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            for ((_, key), (_, part)) in keys.iter().zip(&parts) {
                let entry = Entry {
                    id,
                    watermark: watermark.clone(),
                    value: part.clone(),
                    settled: None,
                    computed_at: now,
                    refreshed_at: None,
                    refreshing: false,
                    used: 0,
                };
                cache.insert(key.clone(), entry);
            }
        }
        // spawned so the computation finishes and lands in the cache even when the request goes away.
        let (watermark, settle) = (watermark.clone(), parts.clone());
        tokio::spawn(async move {
            let result = computed.await;
            let mut cache = CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            for ((dimension, key), (_, part)) in keys.into_iter().zip(settle) {
                match &result {
                    Ok(map) if refreshing => {
                        let entry = Entry {
                            id,
                            watermark: watermark.clone(),
                            value: part,
                            settled: Some(pick(map, dimension)),
                            computed_at: Instant::now(),
                            refreshed_at: Some(now),
                            refreshing: false,
                            used: 0,
                        };
                        cache.insert(key, entry);
                    }
                    Ok(map) => {
                        if let Some(entry) = cache.entries.get_mut(&key).filter(|entry| entry.id == id) {
                            entry.settled = Some(pick(map, dimension));
                            entry.computed_at = Instant::now();
                        }
                    }
                    // a failure is not cached, a failed refresh keeps the previous result.
                    Err(_) if refreshing => {
                        if let Some(entry) = cache.entries.get_mut(&key) {
                            entry.refreshing = false;
                        }
                    }
                    Err(_) => {
                        if cache.entries.get(&key).is_some_and(|entry| entry.id == id) {
                            cache.entries.remove(&key);
                        }
                    }
                }
            }
        });
        parts
    };

    if !missing.is_empty() {
        for (dimension, part) in store(missing, false) {
            slots.insert(dimension, Slot::Pending(part));
        }
    }
    if !refresh.is_empty() {
        store(refresh, true);
    }

    let results = join_all(dimensions.iter().map(|dimension| async {
        match slots.get(dimension) {
            Some(Slot::Pending(part)) => part.clone().await.map_err(ApiError::internal),
            Some(Slot::Ready(map)) => Ok(map.clone()),
            None => Ok(Map::new()),
        }
    }))
    .await;
    let mut out = Map::new();
    for result in results {
        out.extend(result?);
    }
    if stale {
        out.insert("stale".into(), true.into());
    }
    Ok(out)
}

/// `getSearchOptions`: the filter options of a search with how many assets each leaves, counted
/// over the query its results call runs.
pub async fn search_options(state: &AppState, auth: &AuthContext, dto: SearchOptions) -> ApiResult<Value> {
    // the route refuses shared links already, refused here too so one never reads its owner's scope.
    if auth.shared_link.is_some() {
        return Err(ApiError::forbidden("Forbidden"));
    }
    let mut dimensions: Vec<&'static str> = Vec::new();
    for dimension in dto.dimensions.iter().flatten() {
        if let Some(known) = DIMENSIONS.iter().find(|known| **known == dimension)
            && !dimensions.contains(known)
        {
            dimensions.push(known);
        }
    }
    if dimensions.is_empty() {
        dimensions.push("availability");
    }
    let f = Filters { s: dto.search, with_partners: dto.with_partners };
    let s = &f.s;
    let albums = album_ids(s);
    let with_shared = s.with_shared_spaces == Some(true);

    if albums.is_some() && s.space_id.is_some() {
        return Err(ApiError::bad_request("Cannot use albumId with spaceId"));
    }
    if albums.is_some() && with_shared {
        return Err(ApiError::bad_request("Cannot use albumId with withSharedSpaces"));
    }
    if s.space_id.is_some() && with_shared {
        return Err(ApiError::bad_request("Cannot use both spaceId and withSharedSpaces"));
    }
    if s.space_person_ids.as_ref().is_some_and(|ids| !ids.is_empty()) && s.space_id.is_none() {
        return Err(ApiError::bad_request("spacePersonIds requires spaceId"));
    }
    if s.visibility.as_deref() == Some("locked") && !elevated(auth) {
        return Err(ApiError::unauthorized("Elevated permission is required"));
    }
    let browse = s.query.as_deref().is_none_or(str::is_empty) && s.query_asset_id.is_none();
    if browse {
        check_browse(&f, albums)?;
    }
    let mut db = state.db();
    if let Some(space) = s.space_id {
        space_scope(&mut db, auth, space).await?;
    }
    if let Some(albums) = albums {
        access::require(&mut db, auth, Permission::AlbumRead, albums).await?;
    }

    if !browse {
        let mut tx = db.transaction().await?;
        let resolved = resolve_query(state, &mut db, &mut tx, auth, &f).await?;
        let out = compute(&mut tx, &resolved, &dimensions, auth.user.id).await?;
        tx.commit().await?;
        return Ok(out.into());
    }
    if is_unfiltered(&f) {
        return Ok(from_cache(state, auth, &f, &dimensions).await?.into());
    }

    // a list ignores its own filter, so when that filter is the only one the list is the unfiltered
    // list, served from the cache. only the selection marks differ.
    let cached: Vec<&'static str> = dimensions
        .iter()
        .copied()
        .filter(|dimension| without_own(&f, dimension).is_some_and(|f| is_unfiltered(&f)))
        .collect();
    let computed: Vec<&'static str> = dimensions.iter().copied().filter(|d| !cached.contains(d)).collect();
    let unfiltered = cached.iter().fold(f.clone(), |f, dimension| without_own(&f, dimension).unwrap_or(f));
    let mut out = if cached.is_empty() { Map::new() } else { from_cache(state, auth, &unfiltered, &cached).await? };
    if let Some(Value::Array(tags)) = out.get_mut("tags") {
        let selected: Vec<String> =
            s.tag_ids.clone().flatten().unwrap_or_default().iter().map(Uuid::to_string).collect();
        for tag in tags {
            let id = tag["id"].as_str().unwrap_or_default();
            tag["isSelected"] = selected.iter().any(|selected| selected == id).into();
        }
    }
    if !computed.is_empty() {
        out.extend(compute_browse(state.clone(), auth.clone(), f.clone(), computed).await?);
    }
    Ok(out.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_children_under_their_parent() {
        let collator = collator().unwrap();
        let rows = [
            json!({ "key": "France", "child": "Lyon", "count": 2 }),
            json!({ "key": "Germany", "child": "Berlin", "count": 2 }),
            json!({ "key": "France", "child": null, "count": 1 }),
            json!({ "key": "France", "child": "Paris", "count": 3 }),
        ];
        assert_eq!(
            group_counts(&rows, &collator, "country", "city", "cities"),
            json!([
                { "country": "France", "count": 6, "cities": [{ "city": "Paris", "count": 3 }, { "city": "Lyon", "count": 2 }] },
                { "country": "Germany", "count": 2, "cities": [{ "city": "Berlin", "count": 2 }] },
            ])
        );
    }

    #[test]
    fn only_scope_keys_leave_a_request_unfiltered() {
        let scoped = Filters {
            s: Search { with_shared_spaces: Some(true), owner_id: Some(Uuid::nil()), ..Default::default() },
            with_partners: Some(true),
        };
        assert!(is_unfiltered(&scoped));
        let untagged = Filters { s: Search { tag_ids: Some(None), ..Default::default() }, with_partners: None };
        assert!(!is_unfiltered(&untagged));
        let no_tags =
            Filters { s: Search { tag_ids: Some(Some(Vec::new())), ..Default::default() }, with_partners: None };
        assert!(is_unfiltered(&no_tags));
        let dated =
            Filters { s: Search { taken_after: Some("2024".into()), ..Default::default() }, with_partners: None };
        assert!(!is_unfiltered(&dated));
        assert!(is_unfiltered(&without_own(&dated, "time").unwrap()));
    }
}
