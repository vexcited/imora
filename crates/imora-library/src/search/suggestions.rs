//! the suggestion endpoints: exif value lists, accessible tags and the faceted filter panel.
//! each list is narrowed by every other active filter but its own, `without(...)` in gallery.

use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    builder::{self, SPACE_VISIBILITY_GATE, Visibility},
    date, elevated, resolve_people, space_scope, timeline_spaces, user_ids,
};
use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
};

use crate::search::dto::Suggestions;

/// `FilterSuggestionsOptions` once the person tokens were resolved.
#[derive(Clone, Default)]
struct Filters {
    visibility: Option<Visibility>,
    album_id: Option<Uuid>,
    taken_after: Option<String>,
    taken_before: Option<String>,
    country: Option<String>,
    state: Option<String>,
    city: Option<String>,
    make: Option<String>,
    model: Option<String>,
    lens_model: Option<String>,
    owner_id: Option<Uuid>,
    person_ids: Vec<Uuid>,
    identity_ids: Vec<Uuid>,
    force_empty: bool,
    tag_ids: Vec<Uuid>,
    rating: Option<i64>,
    media_type: Option<String>,
    is_favorite: Option<bool>,
    is_not_in_album: bool,
    is_in_album: bool,
}

fn non_empty(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|v| !v.is_empty())
}

/// `applySuggestionScope` without spaces: the album's visible assets, or the caller's own.
fn scope(sql: &mut Sql, users: &[Uuid], album: Option<Uuid>) -> String {
    match album {
        Some(album) => {
            let (first, owners, second) = (sql.param(album), sql.uuids(users), sql.param(album));
            format!(
                r#"(exists (select from "album_asset" where "album_asset"."assetId" = "asset"."id" and "album_asset"."albumId" = {first}::uuid) and (({SPACE_VISIBILITY_GATE} and "asset"."ownerId" = any({owners})) or ({SPACE_VISIBILITY_GATE} and exists (select from "album_user" where "album_user"."userId" = "asset"."ownerId" and "album_user"."albumId" = {second}::uuid))))"#
            )
        }
        None => format!(r#""asset"."ownerId" = any({})"#, sql.uuids(users)),
    }
}

fn visibility_condition(sql: &mut Sql, visibility: &Option<Visibility>) -> Option<String> {
    visibility.as_ref().map(|visibility| match visibility {
        Visibility::NotLocked => r#""asset"."visibility" != 'locked'"#.to_string(),
        Visibility::Exact(value) => format!(r#""asset"."visibility" = {}::asset_visibility_enum"#, sql.param(value)),
        Visibility::TimelineOrArchive => r#""asset"."visibility" in ('archive', 'timeline')"#.to_string(),
    })
}

/// `buildFilteredAssetIds`, the ids of the assets every list draws from.
fn filtered_ids(sql: &mut Sql, users: &[Uuid], f: &Filters) -> String {
    let mut joins = Vec::new();
    let mut conditions: Vec<String> = Vec::new();
    conditions.extend(visibility_condition(sql, &f.visibility));
    conditions.push(r#""asset"."deletedAt" is null"#.into());
    conditions.push(scope(sql, users, f.album_id));
    if f.force_empty {
        conditions.push("false".into());
    }
    if f.is_not_in_album && f.album_id.is_none() {
        conditions
            .push(r#"not exists (select from "album_asset" where "album_asset"."assetId" = "asset"."id")"#.into());
    }
    if f.is_in_album && f.album_id.is_none() {
        conditions.push(r#"exists (select from "album_asset" where "album_asset"."assetId" = "asset"."id")"#.into());
    }
    if let Some(after) = date(&f.taken_after) {
        conditions.push(format!(r#""asset"."fileCreatedAt" >= {}::timestamptz"#, sql.param(after)));
    }
    if let Some(before) = date(&f.taken_before) {
        conditions.push(format!(r#""asset"."fileCreatedAt" < {}::timestamptz"#, sql.param(before)));
    }
    let exif = [
        ("country", non_empty(&f.country)),
        ("state", non_empty(&f.state)),
        ("city", non_empty(&f.city)),
        ("make", non_empty(&f.make)),
        ("model", non_empty(&f.model)),
        ("lensModel", non_empty(&f.lens_model)),
    ];
    let rating = f.rating.filter(|r| *r != 0);
    if exif.iter().any(|(_, v)| v.is_some()) || rating.is_some() {
        joins.push(r#"inner join "asset_exif" on "asset_exif"."assetId" = "asset"."id""#.to_string());
        for (column, value) in exif {
            if let Some(value) = value {
                conditions.push(format!(r#""asset_exif"."{column}" = {}"#, sql.param(value)));
            }
        }
        if let Some(rating) = rating {
            conditions.push(format!(r#""asset_exif"."rating" >= {}::integer"#, sql.param(rating)));
        }
    }
    if let Some(owner) = f.owner_id {
        conditions.push(format!(r#""asset"."ownerId" = {}::uuid"#, sql.param(owner)));
    }
    if !f.person_ids.is_empty() {
        joins.push(builder::has_people(sql, &f.person_ids));
    }
    if !f.identity_ids.is_empty() {
        conditions.push(builder::each_identity(sql, &f.identity_ids));
    }
    if !f.tag_ids.is_empty() {
        let tags = sql.uuids(&f.tag_ids);
        conditions.push(format!(
            r#"exists (select from "tag_asset" where "tag_asset"."assetId" = "asset"."id" and "tag_asset"."tagId" = any({tags}))"#
        ));
    }
    if let Some(kind) = non_empty(&f.media_type) {
        conditions.push(format!(r#""asset"."type" = {}"#, sql.param(kind)));
    }
    if let Some(favorite) = f.is_favorite {
        conditions.push(format!(r#""asset"."isFavorite" = {}::boolean"#, sql.param(favorite)));
    }
    format!(r#"select "asset"."id" from "asset" {} where {}"#, joins.join(" "), conditions.join(" and "))
}

/// the distinct non empty values of an exif column over the filtered assets.
async fn exif_values(db: &mut imora_core::db::Db, users: &[Uuid], f: &Filters, column: &str) -> ApiResult<Vec<String>> {
    let mut sql = Sql::default();
    let ids = filtered_ids(&mut sql, users, f);
    sql.push(&format!(
        r#"select distinct "{column}"::text from "asset_exif" where "assetId" in ({ids}) and "{column}" is not null and "{column}" != '' order by "{column}"::text"#
    ));
    Ok(sql.text_rows(db).await?.into_iter().filter_map(|row| row.into_iter().next().flatten()).collect())
}

/// `resolveScopedPersonFilters` and the rest of the dto, as the filters the lists read.
async fn filters(db: &mut imora_core::db::Db, auth: &AuthContext, s: &Suggestions) -> ApiResult<Filters> {
    let shared = s.with_shared_spaces == Some(true) || s.album_id.is_some();
    let people = resolve_people(db, auth, s.person_ids.as_deref(), shared).await?;
    Ok(Filters {
        visibility: (!elevated(auth)).then_some(Visibility::NotLocked),
        album_id: s.album_id,
        taken_after: s.taken_after.clone(),
        taken_before: s.taken_before.clone(),
        country: s.country.clone(),
        state: s.state.clone(),
        city: s.city.clone(),
        make: s.make.clone(),
        model: s.model.clone(),
        lens_model: s.lens_model.clone(),
        owner_id: s.owner_id,
        person_ids: people.person_ids,
        identity_ids: people.identity_ids,
        force_empty: people.force_empty,
        tag_ids: s.tag_ids.clone().unwrap_or_default(),
        rating: s.rating,
        media_type: s.media_type.clone(),
        is_favorite: s.is_favorite,
        is_not_in_album: s.is_not_in_album == Some(true),
        is_in_album: s.is_in_album == Some(true),
    })
}

/// the scope checks `getSearchSuggestions` and `getFilterSuggestions` share.
async fn checks(db: &mut imora_core::db::Db, auth: &AuthContext, s: &Suggestions) -> ApiResult<Vec<Uuid>> {
    let with_shared = s.with_shared_spaces == Some(true);
    if s.album_id.is_some() && s.space_id.is_some() {
        return Err(ApiError::bad_request("Cannot use albumId with spaceId"));
    }
    if s.album_id.is_some() && with_shared {
        return Err(ApiError::bad_request("Cannot use albumId with withSharedSpaces"));
    }
    if s.space_id.is_some() && with_shared {
        return Err(ApiError::bad_request("Cannot use both spaceId and withSharedSpaces"));
    }
    if let Some(album) = s.album_id {
        access::require(db, auth, Permission::AlbumRead, &[album]).await?;
    } else if let Some(space) = s.space_id {
        space_scope(db, auth, space).await?;
    }
    let users = user_ids(db, auth, None).await?;
    timeline_spaces(db, auth, with_shared || s.album_id.is_some()).await?;
    Ok(users)
}

/// `getSearchSuggestions`.
pub async fn search_suggestions(db: &mut imora_core::db::Db, auth: &AuthContext, s: Suggestions) -> ApiResult<Value> {
    let users = checks(db, auth, &s).await?;
    let f = filters(db, auth, &s).await?;
    let without = |clear: &dyn Fn(&mut Filters)| {
        let mut f = f.clone();
        clear(&mut f);
        f
    };
    let (column, f) = match s.kind.as_str() {
        "country" => (
            "country",
            without(&|f| {
                f.country = None;
                f.state = None;
                f.city = None;
            }),
        ),
        "state" => (
            "state",
            without(&|f| {
                f.state = None;
                f.city = None;
            }),
        ),
        "city" => ("city", without(&|f| f.city = None)),
        "camera-make" => ("make", without(&|f| f.make = None)),
        "camera-model" => ("model", without(&|f| f.model = None)),
        _ => ("lensModel", without(&|f| f.lens_model = None)),
    };
    let mut values: Vec<Value> = exif_values(db, &users, &f, column).await?.into_iter().map(Value::from).collect();
    if s.include_null == Some(true) {
        values.push(Value::Null);
    }
    Ok(values.into())
}

/// `getTagSuggestions`, the tags on the assets the caller may see.
pub async fn tag_suggestions(db: &mut imora_core::db::Db, auth: &AuthContext, s: Suggestions) -> ApiResult<Value> {
    let with_shared = s.with_shared_spaces == Some(true);
    if s.space_id.is_some() && with_shared {
        return Err(ApiError::bad_request("Cannot use both spaceId and withSharedSpaces"));
    }
    if let Some(space) = s.space_id {
        space_scope(db, auth, space).await?;
    }
    let users = user_ids(db, auth, None).await?;
    timeline_spaces(db, auth, with_shared).await?;

    let mut sql = Sql::default();
    let mut conditions: Vec<String> = Vec::new();
    if !elevated(auth) {
        conditions.push(r#""asset"."visibility" != 'locked'"#.into());
    }
    conditions.push(r#""asset"."deletedAt" is null"#.into());
    conditions.push(format!(r#""asset"."ownerId" = any({})"#, sql.uuids(&users)));
    if let Some(after) = date(&s.taken_after) {
        conditions.push(format!(r#""asset"."fileCreatedAt" >= {}::timestamptz"#, sql.param(after)));
    }
    if let Some(before) = date(&s.taken_before) {
        conditions.push(format!(r#""asset"."fileCreatedAt" < {}::timestamptz"#, sql.param(before)));
    }
    sql.push(&format!(
        r#"select json_build_object('id', t."id", 'value', t."value")::text from (select distinct "tag"."id", "tag"."value" from "tag" inner join "tag_asset" on "tag"."id" = "tag_asset"."tagId" inner join "asset" on "tag_asset"."assetId" = "asset"."id" where {} order by "tag"."value") as t"#,
        conditions.join(" and ")
    ));
    Ok(sql.json_rows(db).await?.into())
}

/// the tags on the filtered assets.
async fn tags(db: &mut imora_core::db::Db, users: &[Uuid], f: &Filters) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let ids = filtered_ids(&mut sql, users, f);
    sql.push(&format!(
        r#"select json_build_object('id', t."id", 'value', t."value")::text from (select distinct "tag"."id", "tag"."value" from "tag" inner join "tag_asset" on "tag"."id" = "tag_asset"."tagId" where "tag_asset"."assetId" in ({ids}) order by "tag"."value") as t"#
    ));
    Ok(sql.json_rows(db).await?.into())
}

/// named, visible people on the filtered assets and whether unnamed ones show up too.
async fn people(db: &mut imora_core::db::Db, users: &[Uuid], f: &Filters) -> ApiResult<(Value, bool)> {
    let mut sql = Sql::default();
    let ids = filtered_ids(&mut sql, users, f);
    sql.push(&format!(
        r#"select json_build_object('id', t."id", 'name', t."name", 'primaryProfile', json_build_object('type', 'user-person', 'id', t."id"))::text from (select "person"."personGroupId" as "id", "person"."name" from "person" where "person"."name" != '' and "person"."isHidden" = false and exists (select from "asset_face" where "asset_face"."personGroupId" = "person"."personGroupId" and "asset_face"."assetId" in ({ids})) order by "person"."isFavorite" desc, "person"."name") as t"#
    ));
    let named = sql.json_rows(db).await?;

    let mut sql = Sql::default();
    let ids = filtered_ids(&mut sql, users, f);
    sql.push(&format!(
        r#"select 1::text from "person" where ("person"."name" = '' or "person"."name" is null) and exists (select from "asset_face" where "asset_face"."personGroupId" = "person"."personGroupId" and "asset_face"."assetId" in ({ids})) limit 1"#
    ));
    let unnamed = sql.text(db).await?.is_some();
    Ok((named.into(), unnamed))
}

async fn ratings(db: &mut imora_core::db::Db, users: &[Uuid], f: &Filters) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let ids = filtered_ids(&mut sql, users, f);
    sql.push(&format!(
        r#"select distinct "rating"::text from "asset_exif" where "assetId" in ({ids}) and "rating" is not null and "rating" > 0 order by "rating"::text"#
    ));
    let mut ratings: Vec<i64> =
        sql.text_rows(db).await?.into_iter().filter_map(|row| row.into_iter().next().flatten()?.parse().ok()).collect();
    ratings.sort_unstable();
    Ok(ratings.into())
}

async fn media_types(db: &mut imora_core::db::Db, users: &[Uuid], f: &Filters) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let ids = filtered_ids(&mut sql, users, f);
    sql.push(&format!(r#"select distinct "type" from "asset" where "id" in ({ids}) order by "type""#));
    let types: Vec<String> =
        sql.text_rows(db).await?.into_iter().filter_map(|row| row.into_iter().next().flatten()).collect();
    Ok(types.into())
}

async fn exists(db: &mut imora_core::db::Db, users: &[Uuid], f: &Filters, condition: &str) -> ApiResult<bool> {
    let mut sql = Sql::default();
    let ids = filtered_ids(&mut sql, users, f);
    sql.push(&format!(
        r#"select "asset"."id"::text from "asset" where "asset"."id" in ({ids}) and {condition} limit 1"#
    ));
    Ok(sql.text(db).await?.is_some())
}

const IN_ALBUM: &str = r#"exists (select from "album_asset" where "album_asset"."assetId" = "asset"."id")"#;

/// `getFilterSuggestions`, every list excluding its own filter.
pub async fn filter_suggestions(db: &mut imora_core::db::Db, auth: &AuthContext, s: Suggestions) -> ApiResult<Value> {
    let users = checks(db, auth, &s).await?;
    let f = filters(db, auth, &s).await?;
    let without = |clear: &dyn Fn(&mut Filters)| {
        let mut f = f.clone();
        clear(&mut f);
        f
    };

    let countries = exif_values(
        db,
        &users,
        &without(&|f| {
            f.country = None;
            f.state = None;
            f.city = None;
        }),
        "country",
    )
    .await?;
    let makes = exif_values(
        db,
        &users,
        &without(&|f| {
            f.make = None;
            f.model = None;
        }),
        "make",
    )
    .await?;
    let tags = tags(db, &users, &without(&|f| f.tag_ids.clear())).await?;
    let (people, unnamed) = people(
        db,
        &users,
        &without(&|f| {
            f.person_ids.clear();
            f.identity_ids.clear();
        }),
    )
    .await?;
    let ratings = ratings(db, &users, &without(&|f| f.rating = None)).await?;
    let media_types = media_types(db, &users, &without(&|f| f.media_type = None)).await?;
    let favorites = without(&|f| f.is_favorite = None);
    let has_favorites = exists(db, &users, &favorites, r#""asset"."isFavorite" = true"#).await?;
    let albums = without(&|f| {
        f.is_in_album = false;
        f.is_not_in_album = false;
    });
    let in_album = exists(db, &users, &albums, IN_ALBUM).await?;
    let not_in_album = exists(db, &users, &albums, &format!("not {IN_ALBUM}")).await?;

    Ok(json!({
        "countries": countries,
        "cameraMakes": makes,
        "tags": tags,
        "people": people,
        "ratings": ratings,
        "mediaTypes": media_types,
        "hasUnnamedPeople": unnamed,
        "hasFavorites": has_favorites,
        "hasAssetsInAlbum": in_album,
        "hasAssetsNotInAlbum": not_in_album}))
}
