//! `getSmartSearchFacets`: the smart search candidates go to a temporary table once, then every
//! facet reads it narrowed by the other active filters.

use std::cmp::Ordering;

use icu_collator::{Collator, options::CollatorOptions};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    AppState, Smart, asset_filter::AssetFilter, builder, date, distance_threshold, dto::Search, resolve_smart,
};
use imora_core::{
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    favorites,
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
    /// whose favorites the favorite filter and probe read.
    user: Uuid,
}

impl<'a> Facets<'a> {
    /// `buildSmartFacetFilteredAssetIds`.
    fn filtered_ids(&self, sql: &mut Sql, exclude: Exclude) -> String {
        use Exclude::*;
        let s = self.s;
        let album_scoped = s.album_ids.as_ref().is_some_and(|ids| !ids.is_empty());
        let (taken_after, taken_before) = (date(&s.taken_after), date(&s.taken_before));
        let text = |value: &'a Option<Option<String>>| value.as_ref().map(Option::as_deref);
        let mut filter = AssetFilter {
            taken_after: taken_after.as_deref(),
            taken_before: taken_before.as_deref(),
            country: text(&s.country),
            state: text(&s.state),
            city: text(&s.city),
            make: text(&s.make),
            model: text(&s.model),
            lens_model: text(&s.lens_model),
            rating: s.rating,
        };
        // `smartFacetFilterExcludes`, the filters a facet lists the values of.
        match exclude {
            Time => (filter.taken_after, filter.taken_before) = (None, None),
            Location => (filter.country, filter.city) = (None, None),
            City => filter.city = None,
            Camera => (filter.make, filter.model) = (None, None),
            CameraModel => filter.model = None,
            Rating => filter.rating = None,
            _ => {}
        }

        let mut joins: Vec<String> = Vec::new();
        let mut conditions = vec![
            r#""asset"."id" in (select "candidates"."id" from smart_search_facet_candidates as "candidates")"#
                .to_string(),
        ];
        conditions.extend(filter.conditions(sql));
        if exclude != Media
            && let Some(kind) = s.asset_type.as_deref().filter(|t| !t.is_empty())
        {
            conditions.push(format!(r#""asset"."type" = {}"#, sql.param(kind)));
        }
        if exclude != Favorites
            && let Some(favorite) = s.is_favorite
        {
            conditions.push(favorites::filter(sql, self.user, favorite));
        }
        if exclude != Albums && s.is_not_in_album == Some(true) && !album_scoped {
            conditions
                .push(r#"not exists (select from "album_asset" where "album_asset"."assetId" = "asset"."id")"#.into());
        }
        if exclude != Albums && s.is_in_album == Some(true) && !album_scoped {
            conditions
                .push(r#"exists (select from "album_asset" where "album_asset"."assetId" = "asset"."id")"#.into());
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
    condition: &(dyn Fn(&mut Sql) -> String + Sync),
) -> ApiResult<bool> {
    let mut sql = Sql::default();
    let ids = f.filtered_ids(&mut sql, exclude);
    let condition = condition(&mut sql);
    sql.push(&format!(
        r#"select "asset"."id"::text from "asset" where "asset"."id" in ({ids}) and {condition} limit 1"#
    ));
    Ok(sql.text(tx).await?.is_some())
}

/// javascript `localeCompare`, icu's root collation.
fn locale_compare(collator: &icu_collator::CollatorBorrowed<'static>, a: &Value, b: &Value) -> Ordering {
    collator.compare(a["name"].as_str().unwrap_or_default(), b["name"].as_str().unwrap_or_default())
}

/// `createSmartFacetCandidates`: the smart search without the filters the facets apply, in a
/// temporary table dropped with the transaction.
pub(crate) async fn create_candidates(tx: &mut dyn imora_core::db::Executor, resolved: &Smart) -> ApiResult<()> {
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
    if resolved.people.force_empty {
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

    for statement in [
        format!("set local vchordrq.probes = {}", resolved.probes),
        "drop table if exists smart_search_facet_candidates".to_string(),
    ] {
        let mut sql = Sql::default();
        sql.push(&statement);
        sql.try_execute(tx).await.map_err(ApiError::internal)?;
    }
    create.try_execute(tx).await.map_err(ApiError::internal)?;
    let mut index = Sql::default();
    index.push(r#"create index smart_search_facet_candidates_asset_id_idx on smart_search_facet_candidates ("id")"#);
    index.try_execute(tx).await.map_err(ApiError::internal)?;
    Ok(())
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
        user: auth.user.id,
    };

    let mut tx = db.transaction().await?;
    create_candidates(&mut tx, &resolved).await?;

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

    let visible_face = r#" and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true"#;
    let mut sql = Sql::default();
    let ids = f.filtered_ids(&mut sql, Exclude::People);
    let chosen = builder::people_on(&mut sql, f.user, &ids, visible_face);
    sql.push(&format!(
        r#"select json_build_object('id', t."id", 'name', t."name", 'primaryProfile', json_build_object('type', 'user-person', 'id', t."id"))::text from (select "person"."personGroupId" as "id", "person"."name" from {} where "person"."name" != '' and "person"."isHidden" = false order by "person"."name") as t"#,
        chosen
    ));
    let mut people = sql.json_rows(&mut tx).await?;
    let mut sql = Sql::default();
    let ids = f.filtered_ids(&mut sql, Exclude::People);
    let chosen = builder::people_on(&mut sql, f.user, &ids, visible_face);
    sql.push(&format!(
        r#"select 1::text from {} where ("person"."name" = '' or "person"."name" is null) and "person"."isHidden" = false limit 1"#,
        chosen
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

    let has_favorites = probe(&mut tx, &f, Exclude::Favorites, &|sql| favorites::filter(sql, f.user, true)).await?;
    let in_album = r#"exists (select from "album_asset" where "album_asset"."assetId" = "asset"."id")"#;
    let has_in_album = probe(&mut tx, &f, Exclude::Albums, &|_| in_album.into()).await?;
    let has_not_in_album = probe(&mut tx, &f, Exclude::Albums, &|_| format!("not {in_album}")).await?;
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
