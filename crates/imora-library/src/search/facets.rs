//! `getSmartSearchFacets`: the smart search candidates go to a temporary table once, then every
//! facet reads it narrowed by the other active filters.

use std::cmp::Ordering;

use icu_collator::{Collator, options::CollatorOptions};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{AppState, builder, date, distance_threshold, dto::Search, resolve_smart};
use imora_core::{
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
};

/// the facet a list is for, whose own filter it ignores.
#[derive(Clone, Copy, PartialEq)]
enum Exclude {
    Nothing,
    Time,
    People,
    Location,
    City,
    Camera,
    CameraModel,
    Tags,
    Rating,
    Media,
    Favorites,
    Albums,
}

struct Facets<'a> {
    s: &'a Search,
    person_ids: Vec<Uuid>,
    identity_ids: Vec<Uuid>,
    force_empty: bool,
}

impl Facets<'_> {
    /// `buildSmartFacetFilteredAssetIds`.
    fn filtered_ids(&self, sql: &mut Sql, exclude: Exclude) -> String {
        use Exclude::*;
        let s = self.s;
        let country = (exclude != Location).then_some(&s.country).and_then(Option::as_ref);
        let city = (exclude != Location && exclude != City).then_some(&s.city).and_then(Option::as_ref);
        let make = (exclude != Camera).then_some(&s.make).and_then(Option::as_ref);
        let model = (exclude != Camera && exclude != CameraModel).then_some(&s.model).and_then(Option::as_ref);
        let rating = (exclude != Rating).then_some(&s.rating).and_then(Option::as_ref);
        let album_scoped = s.album_ids.as_ref().is_some_and(|ids| !ids.is_empty());

        let mut joins: Vec<String> = Vec::new();
        let mut conditions = vec![
            r#""asset"."id" in (select "candidates"."id" from smart_search_facet_candidates as "candidates")"#
                .to_string(),
        ];
        if exclude != Time {
            if let Some(after) = date(&s.taken_after) {
                conditions.push(format!(r#""asset"."fileCreatedAt" >= {}::timestamptz"#, sql.param(after)));
            }
            if let Some(before) = date(&s.taken_before) {
                conditions.push(format!(r#""asset"."fileCreatedAt" <= {}::timestamptz"#, sql.param(before)));
            }
        }
        if exclude != Media
            && let Some(kind) = s.asset_type.as_deref().filter(|t| !t.is_empty())
        {
            conditions.push(format!(r#""asset"."type" = {}"#, sql.param(kind)));
        }
        if exclude != Favorites
            && let Some(favorite) = s.is_favorite
        {
            conditions.push(format!(r#""asset"."isFavorite" = {}::boolean"#, sql.param(favorite)));
        }
        if exclude != Albums && s.is_not_in_album == Some(true) && !album_scoped {
            conditions
                .push(r#"not exists (select from "album_asset" where "album_asset"."assetId" = "asset"."id")"#.into());
        }
        if exclude != Albums && s.is_in_album == Some(true) && !album_scoped {
            conditions
                .push(r#"exists (select from "album_asset" where "album_asset"."assetId" = "asset"."id")"#.into());
        }
        if country.is_some() || city.is_some() || make.is_some() || model.is_some() || rating.is_some() {
            joins.push(r#"inner join "asset_exif" on "asset_exif"."assetId" = "asset"."id""#.into());
            for (column, value) in [("country", country), ("city", city), ("make", make), ("model", model)] {
                match value {
                    Some(Some(value)) => conditions.push(format!(r#""asset_exif"."{column}" = {}"#, sql.param(value))),
                    Some(None) => conditions.push(format!(r#""asset_exif"."{column}" is null"#)),
                    None => {}
                }
            }
            match rating {
                Some(Some(rating)) => {
                    conditions.push(format!(r#""asset_exif"."rating" >= {}::integer"#, sql.param(rating)))
                }
                Some(None) => conditions.push(r#""asset_exif"."rating" is null"#.into()),
                None => {}
            }
        }
        if exclude != People && !self.person_ids.is_empty() {
            joins.push(builder::has_people(sql, &self.person_ids));
        }
        if exclude != People && !self.identity_ids.is_empty() {
            conditions.push(builder::each_identity(sql, &self.identity_ids));
        }
        if exclude != Tags {
            match &s.tag_ids {
                Some(Some(ids)) if !ids.is_empty() => joins.push(builder::has_tags(sql, ids)),
                Some(None) => conditions.push(builder::NO_TAGS.into()),
                _ => {}
            }
        }
        if self.force_empty {
            conditions.push("false".into());
        }
        format!(r#"select "asset"."id" from "asset" {} where {}"#, joins.join(" "), conditions.join(" and "))
    }
}

async fn strings(tx: &mut dyn imora_core::db::Executor, sql: Sql) -> ApiResult<Vec<String>> {
    Ok(sql.text_rows(tx).await?.into_iter().filter_map(|row| row.into_iter().next().flatten()).collect())
}

async fn exif_facet(
    tx: &mut dyn imora_core::db::Executor,
    f: &Facets<'_>,
    exclude: Exclude,
    column: &str,
) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let ids = f.filtered_ids(&mut sql, exclude);
    sql.push(&format!(
        r#"select distinct "{column}"::text from "asset_exif" where "assetId" in ({ids}) and "{column}" is not null and "{column}" != '' order by "{column}"::text"#
    ));
    Ok(strings(tx, sql).await?.into())
}

async fn probe(
    tx: &mut dyn imora_core::db::Executor,
    f: &Facets<'_>,
    exclude: Exclude,
    condition: &str,
) -> ApiResult<bool> {
    let mut sql = Sql::default();
    let ids = f.filtered_ids(&mut sql, exclude);
    sql.push(&format!(
        r#"select "asset"."id"::text from "asset" where "asset"."id" in ({ids}) and {condition} limit 1"#
    ));
    Ok(sql.text(tx).await?.is_some())
}

/// javascript `localeCompare`, icu's root collation.
fn locale_compare(collator: &icu_collator::CollatorBorrowed<'static>, a: &Value, b: &Value) -> Ordering {
    collator.compare(a["name"].as_str().unwrap_or_default(), b["name"].as_str().unwrap_or_default())
}

pub async fn smart_facets(
    state: &AppState,
    db: &mut imora_core::db::Db,
    auth: &AuthContext,
    s: Search,
) -> ApiResult<Value> {
    let resolved = resolve_smart(state, db, auth, &s, true).await?;
    let f = Facets {
        s: &s,
        person_ids: resolved.people.person_ids.clone(),
        identity_ids: resolved.people.identity_ids.clone(),
        force_empty: resolved.people.force_empty,
    };

    // `buildSmartFacetCandidateQuery`: the flat search without the filters the facets apply.
    let mut candidates = resolved.options.clone();
    candidates.city = None;
    candidates.country = None;
    candidates.make = None;
    candidates.model = None;
    candidates.rating = None;
    candidates.asset_type = None;
    candidates.is_favorite = None;
    candidates.is_in_album = false;
    candidates.is_not_in_album = false;
    candidates.taken_after = None;
    candidates.taken_before = None;
    candidates.tag_ids = None;
    let mut create = Sql::default();
    let mut built = builder::build(&mut create, &candidates);
    built.joins.push(r#"inner join "smart_search" on "asset"."id" = "smart_search"."assetId""#.into());
    if f.force_empty {
        built.conditions.push("false".into());
    }
    if distance_threshold(resolved.max_distance) {
        let (embedding, max) = (create.param(&resolved.embedding), create.param(resolved.max_distance));
        built.conditions.push(format!("(smart_search.embedding <=> {embedding}::vector) <= {max}::float8"));
    }
    built.conditions.push(r#""smart_search"."embedding" is not null"#.into());
    create.push(&format!(
        r#"create temporary table smart_search_facet_candidates on commit drop as (select "asset"."id" {})"#,
        built.sql_tail()
    ));

    let mut tx = db.transaction().await?;
    for statement in [
        format!("set local vchordrq.probes = {}", resolved.probes),
        "drop table if exists smart_search_facet_candidates".to_string(),
    ] {
        let mut sql = Sql::default();
        sql.push(&statement);
        sql.try_execute(&mut tx).await.map_err(ApiError::internal)?;
    }
    create.try_execute(&mut tx).await.map_err(ApiError::internal)?;
    let mut index = Sql::default();
    index.push(r#"create index smart_search_facet_candidates_asset_id_idx on smart_search_facet_candidates ("id")"#);
    index.try_execute(&mut tx).await.map_err(ApiError::internal)?;

    let mut sql = Sql::default();
    let ids = f.filtered_ids(&mut sql, Exclude::Nothing);
    sql.push(&format!(r#"select count(*)::text from ({ids}) as "filtered""#));
    let total: i64 = sql.text(&mut tx).await?.and_then(|t| t.parse().ok()).unwrap_or_default();

    let mut sql = Sql::default();
    let ids = f.filtered_ids(&mut sql, Exclude::Time);
    sql.push(&format!(
        r#"select json_build_object('timeBucket', t."timeBucket", 'count', t."count")::text from (with "asset" as (select date_trunc('MONTH', "localDateTime" AT TIME ZONE 'UTC') AT TIME ZONE 'UTC' as "timeBucket" from "asset" where "asset"."id" in ({ids})) select ("timeBucket" AT TIME ZONE 'UTC')::date::text as "timeBucket", count(*) as "count" from "asset" group by "timeBucket" order by "timeBucket" desc) as t"#
    ));
    let time_buckets = sql.json_rows(&mut tx).await?;

    let countries = exif_facet(&mut tx, &f, Exclude::Location, "country").await?;
    let cities = exif_facet(&mut tx, &f, Exclude::City, "city").await?;
    let makes = exif_facet(&mut tx, &f, Exclude::Camera, "make").await?;
    let models = exif_facet(&mut tx, &f, Exclude::CameraModel, "model").await?;

    let mut sql = Sql::default();
    let ids = f.filtered_ids(&mut sql, Exclude::Tags);
    sql.push(&format!(
        r#"select json_build_object('id', t."id", 'value', t."value")::text from (select distinct "tag"."id", "tag"."value" from "tag" inner join "tag_asset" on "tag"."id" = "tag_asset"."tagId" where "tag_asset"."assetId" in ({ids}) order by "tag"."value") as t"#
    ));
    let tags = sql.json_rows(&mut tx).await?;

    let visible_face = |ids: &str| {
        format!(
            r#"exists (select from "asset_face" where "asset_face"."personGroupId" = "person"."personGroupId" and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true and "asset_face"."assetId" in ({ids}))"#
        )
    };
    let mut sql = Sql::default();
    let ids = f.filtered_ids(&mut sql, Exclude::People);
    sql.push(&format!(
        r#"select json_build_object('id', t."id", 'name', t."name", 'primaryProfile', json_build_object('type', 'user-person', 'id', t."id"))::text from (select "person"."personGroupId" as "id", "person"."name" from "person" where "person"."name" != '' and "person"."isHidden" = false and {} order by "person"."name") as t"#,
        visible_face(&ids)
    ));
    let mut people = sql.json_rows(&mut tx).await?;
    let mut sql = Sql::default();
    let ids = f.filtered_ids(&mut sql, Exclude::People);
    sql.push(&format!(
        r#"select 1::text from "person" where ("person"."name" = '' or "person"."name" is null) and "person"."isHidden" = false and {} limit 1"#,
        visible_face(&ids)
    ));
    let unnamed = sql.text(&mut tx).await?.is_some();

    let mut sql = Sql::default();
    let ids = f.filtered_ids(&mut sql, Exclude::Rating);
    sql.push(&format!(
        r#"select distinct "rating"::text from "asset_exif" where "assetId" in ({ids}) and "rating" is not null and "rating" > 0"#
    ));
    let mut ratings: Vec<i64> = strings(&mut tx, sql).await?.iter().filter_map(|r| r.parse().ok()).collect();
    ratings.sort_unstable();

    let mut sql = Sql::default();
    let ids = f.filtered_ids(&mut sql, Exclude::Media);
    sql.push(&format!(r#"select distinct "type" from "asset" where "id" in ({ids}) order by "type""#));
    let media_types = strings(&mut tx, sql).await?;

    let has_favorites = probe(&mut tx, &f, Exclude::Favorites, r#""asset"."isFavorite" = true"#).await?;
    let in_album = r#"exists (select from "album_asset" where "album_asset"."assetId" = "asset"."id")"#;
    let has_in_album = probe(&mut tx, &f, Exclude::Albums, in_album).await?;
    let has_not_in_album = probe(&mut tx, &f, Exclude::Albums, &format!("not {in_album}")).await?;
    tx.commit().await?;

    // the service sorts the people once more, with `localeCompare`.
    let collator = Collator::try_new(Default::default(), CollatorOptions::default()).map_err(ApiError::internal)?;
    people.sort_by(|a, b| locale_compare(&collator, a, b));

    Ok(json!({
        "total": total,
        "timeBuckets": time_buckets,
        "countries": countries,
        "cities": cities,
        "cameraMakes": makes,
        "cameraModels": models,
        "tags": tags,
        "people": people,
        "ratings": ratings,
        "mediaTypes": media_types,
        "hasUnnamedPeople": unnamed,
        "hasFavorites": has_favorites,
        "hasAssetsInAlbum": has_in_album,
        "hasAssetsNotInAlbum": has_not_in_album}))
}
