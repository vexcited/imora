//! gallery's `SearchService`: metadata, smart and random search, statistics, explore, places and
//! the filter suggestions. every path runs gallery's flat search, the structured filter tree is
//! refused like the fork does, and callers with shared spaces are refused before any query runs.

pub mod asset_filter;
pub mod builder;
pub mod dto;
pub mod facets;
pub mod filter;
pub mod options;

pub mod suggestions;

use imora_assets::{asset_columns, use_iso_dates};
use imora_core::{
    access::{self, Permission},
    asset_json::{AssetJson, AssetRow},
    asset_response::{MapOptions, map_asset},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    favorites,
    http::RawJson,
    spaces::has_timeline_spaces,
    state::AppState,
    system_config::SystemConfig,
};
use imora_js as js;

use crate::timeline::partner_ids;

use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use self::{
    builder::{Options, Visibility},
    dto::Search,
};

/// what gallery does with shared spaces is not implemented, requests that would reach one fail
/// instead of answering with a different asset set.
pub fn unsupported(what: &str) -> ApiError {
    ApiError::unsupported(&format!("search {what}"))
}

fn new_shape_unsupported() -> ApiError {
    ApiError::bad_request(
        "Structured search (filter/orderBy/cursor) is not supported on this server. Use the flat search fields.",
    )
}

pub fn elevated(auth: &AuthContext) -> bool {
    auth.session.as_ref().is_some_and(|session| session.has_elevated_permission)
}

fn require_elevated(auth: &AuthContext) -> ApiResult<()> {
    if elevated(auth) { Ok(()) } else { Err(ApiError::unauthorized("Elevated permission is required")) }
}

/// `dto.visibility ?? (elevated ? undefined : 'not-locked')`.
pub fn resolved_visibility(visibility: Option<&str>, auth: &AuthContext) -> Option<Visibility> {
    match visibility {
        Some(visibility) => Some(Visibility::Exact(visibility.into())),
        None if elevated(auth) => None,
        None => Some(Visibility::NotLocked),
    }
}

/// `getUserIdsToSearch`: the caller and the partners on their timeline, only the caller for locked.
pub async fn user_ids(
    db: &mut imora_core::db::Db,
    auth: &AuthContext,
    visibility: Option<&str>,
) -> ApiResult<Vec<Uuid>> {
    if visibility == Some("locked") {
        return Ok(vec![auth.user.id]);
    }
    let mut ids = vec![auth.user.id];
    ids.extend(partner_ids(db, auth.user.id).await?);
    Ok(ids)
}

/// `getTimelineSpaceIds`, which only matters when the caller has a space on their timeline.
pub async fn timeline_spaces(db: &mut imora_core::db::Db, auth: &AuthContext, wanted: bool) -> ApiResult<()> {
    scoped_spaces(db, auth, wanted, false).await
}

/// `timeline_spaces` of a search, which `favoriteScoped` widens to every space the caller belongs to.
pub(crate) async fn scoped_spaces(
    db: &mut imora_core::db::Db,
    auth: &AuthContext,
    wanted: bool,
    favorite: bool,
) -> ApiResult<()> {
    if !wanted {
        return Ok(());
    }
    let spaces = if favorite {
        imora_core::spaces::has_space_membership(db, auth.user.id).await?
    } else {
        has_timeline_spaces(db, auth.user.id).await?
    };
    if spaces {
        return Err(unsupported("across shared spaces"));
    }
    Ok(())
}

/// the `SharedSpaceRead` check of a `spaceId` scope, a space the caller can read is unsupported.
pub async fn space_scope(db: &mut imora_core::db::Db, auth: &AuthContext, space: Uuid) -> ApiResult<()> {
    access::require(db, auth, Permission::SharedSpaceRead, &[space]).await?;
    Err(unsupported("in a shared space"))
}

/// `rejectTrashParamsForSpaceScope`.
fn reject_trash_for_space(s: &Search) -> ApiResult<()> {
    let space_scope = s.space_id.is_some() || s.with_shared_spaces == Some(true);
    let wants_trash = s.with_deleted == Some(true)
        || s.trashed_after.is_some()
        || s.trashed_before.is_some()
        || s.is_offline == Some(true);
    if space_scope && wants_trash {
        return Err(ApiError::bad_request(
            "Trashed and offline assets are not available when searching a shared space",
        ));
    }
    Ok(())
}

/// the space checks every flat search shares.
async fn space_checks(db: &mut imora_core::db::Db, auth: &AuthContext, s: &Search) -> ApiResult<()> {
    if s.space_id.is_some() && s.with_shared_spaces == Some(true) {
        return Err(ApiError::bad_request("Cannot use both spaceId and withSharedSpaces"));
    }
    if s.space_person_ids.as_ref().is_some_and(|ids| !ids.is_empty()) && s.space_id.is_none() {
        return Err(ApiError::bad_request("spacePersonIds requires spaceId"));
    }
    if let Some(space) = s.space_id {
        space_scope(db, auth, space).await?;
    }
    Ok(())
}

/// the person filters after `resolveScopedPersonFilters`.
#[derive(Default)]
pub struct People {
    /// plain tokens when nothing had to be resolved, which may repeat.
    pub person_ids: Vec<Uuid>,
    pub identity_ids: Vec<Uuid>,
    pub force_empty: bool,
}

/// `resolveScopedPersonFilters`, person tokens become identities in a shared scope.
pub async fn resolve_people(
    db: &mut imora_core::db::Db,
    auth: &AuthContext,
    tokens: Option<&[String]>,
    shared_scope: bool,
) -> ApiResult<People> {
    let tokens: Vec<String> = tokens.unwrap_or_default().iter().filter(|t| !t.is_empty()).cloned().collect();
    let scoped = tokens.iter().any(|token| token.contains(':'));
    if tokens.is_empty() || !(shared_scope || scoped) {
        let person_ids = tokens.iter().filter_map(|token| token.parse().ok()).collect();
        return Ok(People { person_ids, ..Default::default() });
    }
    let resolved = imora_people::resolve_person_tokens(db, auth.user.id, &tokens, shared_scope).await?;
    Ok(People {
        person_ids: resolved.person_ids,
        identity_ids: resolved.identity_ids,
        force_empty: resolved.inaccessible,
    })
}

/// javascript `new Date(iso)` bound as a timestamp, iso strings always carry an offset here.
pub fn date(value: &Option<String>) -> Option<String> {
    value.as_deref().and_then(js::parse_date)
}

/// node's `Buffer.from(value, encoding)`, lenient like it: hex stops at the first bad pair.
fn decode_checksum(value: &str) -> Vec<u8> {
    if value.encode_utf16().count() == 28 {
        let digit = |c: u8| match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        };
        let sextets: Vec<u8> = value.bytes().take_while(|c| *c != b'=').filter_map(digit).collect();
        let mut bytes = Vec::new();
        for chunk in sextets.chunks(4) {
            let bits = chunk.iter().fold(0u32, |acc, s| (acc << 6) | u32::from(*s)) << (6 * (4 - chunk.len()));
            let count = (chunk.len() * 6) / 8;
            for i in 0..count {
                bytes.push((bits >> (16 - 8 * i)) as u8);
            }
        }
        bytes
    } else {
        let mut bytes = Vec::new();
        let raw = value.as_bytes();
        for pair in raw.chunks(2) {
            let parsed =
                std::str::from_utf8(pair).ok().filter(|p| p.len() == 2).and_then(|p| u8::from_str_radix(p, 16).ok());
            match parsed {
                Some(byte) if pair.iter().all(u8::is_ascii_hexdigit) => bytes.push(byte),
                _ => break,
            }
        }
        bytes
    }
}

/// the builder options every flat search shares.
fn options(s: &Search, auth: &AuthContext, people: &People) -> Options {
    Options {
        visibility: resolved_visibility(s.visibility.as_deref(), auth),
        force_empty: people.force_empty,
        album_ids: s.album_ids.clone().unwrap_or_default(),
        person_ids: people.person_ids.clone(),
        identity_ids: people.identity_ids.clone(),
        tag_ids: s.tag_ids.clone(),
        created_before: date(&s.created_before),
        created_after: date(&s.created_after),
        updated_before: date(&s.updated_before),
        updated_after: date(&s.updated_after),
        trashed_before: date(&s.trashed_before),
        trashed_after: date(&s.trashed_after),
        taken_before: date(&s.taken_before),
        taken_after: date(&s.taken_after),
        city: s.city.clone(),
        state: s.state.clone(),
        country: s.country.clone(),
        make: s.make.clone(),
        model: s.model.clone(),
        lens_model: s.lens_model.clone(),
        owner_id: s.owner_id,
        rating: s.rating,
        id: s.id,
        library_id: s.library_id.flatten(),
        encoded_video_path: s.encoded_video_path.clone(),
        original_path: s.original_path.clone(),
        original_file_name: s.original_file_name.clone(),
        description: s.description.clone(),
        ocr: s.ocr.clone(),
        asset_type: s.asset_type.clone(),
        is_favorite: s.is_favorite,
        is_offline: s.is_offline,
        is_encoded: s.is_encoded,
        is_motion: s.is_motion,
        is_not_in_album: s.is_not_in_album == Some(true),
        is_in_album: s.is_in_album == Some(true),
        with_stacked: s.with_stacked,
        with_exif: s.with_exif == Some(true),
        with_people: s.with_people == Some(true),
        with_deleted: s.with_deleted == Some(true),
        viewing_user_id: Some(auth.user.id),
        auth_user_id: auth.shared_link.is_none().then_some(auth.user.id),
        ..Default::default()
    }
}

/// asset rows as json, with the dates javascript would print.
pub async fn asset_rows(db: &mut dyn imora_core::db::Executor, sql: Sql) -> ApiResult<Vec<Value>> {
    let mut rows = sql.json_rows(db).await?;
    rows.iter_mut().for_each(use_iso_dates);
    Ok(rows)
}

/// `select row_to_json(t)` around a query, keeping its order.
pub fn wrap(sql: &mut Sql, query: &str) {
    sql.push(&format!("select row_to_json(t)::text from ({query}) as t"));
}

/// the rows of an asset query as postgres printed them, for the typed mapping.
async fn asset_texts(db: &mut dyn imora_core::db::Executor, sql: Sql) -> ApiResult<Vec<String>> {
    Ok(sql.text_rows(db).await?.into_iter().filter_map(|row| row.into_iter().next().flatten()).collect())
}

/// `mapAsset` over row texts, borrowing from them.
fn parse_rows(texts: &[String]) -> ApiResult<Vec<AssetRow<'_>>> {
    texts.iter().map(|text| AssetRow::parse(text).map_err(ApiError::from)).collect()
}

fn viewer_options(auth: Option<&AuthContext>) -> MapOptions {
    auth.map(MapOptions::for_auth).unwrap_or_default()
}

/// `searchAssets`'s answer with no albums.
#[derive(Serialize)]
struct SearchResponse<'a> {
    albums: EmptyPage,
    assets: AssetPage<'a>,
}

#[derive(Serialize)]
struct EmptyPage {
    total: u8,
    count: u8,
    items: [(); 0],
    facets: [(); 0],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AssetPage<'a> {
    total: usize,
    count: usize,
    items: Vec<AssetJson<'a>>,
    facets: [(); 0],
    next_page: Option<String>,
    next_cursor: Option<()>,
}

/// `mapResponse`.
fn search_response(texts: &[String], auth: &AuthContext, next_page: Option<String>) -> ApiResult<RawJson> {
    let rows = parse_rows(texts)?;
    let options = viewer_options(Some(auth));
    RawJson::of(&SearchResponse {
        albums: EmptyPage { total: 0, count: 0, items: [], facets: [] },
        assets: AssetPage {
            total: rows.len(),
            count: rows.len(),
            items: rows.iter().map(|row| row.map(&options)).collect(),
            facets: [],
            next_page,
            next_cursor: None,
        },
    })
}

/// a plain list of mapped assets.
fn asset_list(texts: &[String], auth: Option<&AuthContext>) -> ApiResult<RawJson> {
    let rows = parse_rows(texts)?;
    let options = viewer_options(auth);
    RawJson::of(&rows.iter().map(|row| row.map(&options)).collect::<Vec<_>>())
}

fn map_all(items: &[Value], auth: Option<&AuthContext>) -> Vec<Value> {
    let options = viewer_options(auth);
    items.iter().map(|item| map_asset(item, &options)).collect()
}

/// `paginationHelper`: one row past the page tells there is a next one.
fn paginate<T>(mut items: Vec<T>, size: i64, page: i64) -> (Vec<T>, Option<String>) {
    let has_next = items.len() as i64 > size;
    items.truncate(size as usize);
    (items, has_next.then(|| (page + 1).to_string()))
}

fn built_query(sql: &mut Sql, options: &Options, extra: &[&str], tail: &str) -> String {
    let built = asset_filter::build_with_local_taken(sql, options);
    let mut selects = built.selects.clone();
    selects.push(asset_columns());
    selects.push(favorites::column(sql, options.auth_user_id));
    selects.extend(extra.iter().map(|s| s.to_string()));
    format!("select {} {}{tail}", selects.join(", "), built.sql_tail())
}

pub async fn metadata(db: &mut imora_core::db::Db, auth: &AuthContext, s: Search) -> ApiResult<RawJson> {
    if s.structured {
        return Err(new_shape_unsupported());
    }
    reject_trash_for_space(&s)?;
    if s.visibility.as_deref() == Some("locked") {
        require_elevated(auth)?;
    }
    space_checks(db, auth, &s).await?;

    let checksum = s.checksum.as_deref().filter(|c| !c.is_empty()).map(decode_checksum);
    let album_ids = s.album_ids.clone().unwrap_or_default();
    let users = if !album_ids.is_empty() {
        access::require(db, auth, Permission::AlbumRead, &album_ids).await?;
        None
    } else if auth.shared_link.is_some() {
        return Err(ApiError::bad_request("Shared link access is only allowed in combination with an albumIds filter"));
    } else {
        Some(user_ids(db, auth, s.visibility.as_deref()).await?)
    };

    let page = s.page.unwrap_or(1);
    favorites::reject_shared_link_filter(auth.shared_link.is_some(), s.is_favorite)?;
    let favorite = s.is_favorite == Some(true);
    scoped_spaces(db, auth, s.with_shared_spaces == Some(true) || !album_ids.is_empty(), favorite).await?;
    let people = resolve_people(db, auth, s.person_ids.as_deref(), shared_scope(&s)).await?;
    let mut options = options(&s, auth, &people);
    options.user_ids = users;
    options.checksum = checksum;

    let direction = s.order.as_deref().unwrap_or("desc");
    let mut sql = Sql::default();
    let tail = format!(
        r#" order by "asset"."localDateTime" {direction}, "asset"."id" {direction} limit {} offset {}"#,
        s.size + 1,
        (page - 1) * s.size
    );
    let query = built_query(&mut sql, &options, &[], &tail);
    wrap(&mut sql, &query);
    let (items, next_page) = paginate(asset_texts(db, sql).await?, s.size, page);
    search_response(&items, auth, next_page)
}

fn shared_scope(s: &Search) -> bool {
    s.with_shared_spaces == Some(true) || s.album_ids.as_ref().is_some_and(|ids| !ids.is_empty())
}

pub async fn statistics(db: &mut imora_core::db::Db, auth: &AuthContext, s: Search) -> ApiResult<Value> {
    if s.structured {
        return Err(new_shape_unsupported());
    }
    reject_trash_for_space(&s)?;
    space_checks(db, auth, &s).await?;

    let users = user_ids(db, auth, s.visibility.as_deref()).await?;
    if s.visibility.as_deref() == Some("locked") {
        require_elevated(auth)?;
    }
    scoped_spaces(db, auth, shared_scope(&s), s.is_favorite == Some(true)).await?;
    let people = resolve_people(db, auth, s.person_ids.as_deref(), shared_scope(&s)).await?;
    let mut options = options(&s, auth, &people);
    options.user_ids = Some(users);

    let mut sql = Sql::default();
    let built = asset_filter::build_with_local_taken(&mut sql, &options);
    sql.push(&format!(r#"select count(*)::text from (select 1 {}) as t"#, built.sql_tail()));
    let total: i64 = sql.text(db).await?.and_then(|t| t.parse().ok()).unwrap_or_default();
    Ok(json!({ "total": total }))
}

pub async fn random(db: &mut imora_core::db::Db, auth: &AuthContext, s: Search) -> ApiResult<RawJson> {
    if s.structured {
        return Err(new_shape_unsupported());
    }
    reject_trash_for_space(&s)?;
    if s.visibility.as_deref() == Some("locked") {
        require_elevated(auth)?;
    }
    space_checks(db, auth, &s).await?;

    let users = user_ids(db, auth, s.visibility.as_deref()).await?;
    scoped_spaces(db, auth, shared_scope(&s), s.is_favorite == Some(true)).await?;
    let people = resolve_people(db, auth, s.person_ids.as_deref(), shared_scope(&s)).await?;
    let mut options = options(&s, auth, &people);
    options.user_ids = Some(users);

    let mut sql = Sql::default();
    let query = built_query(&mut sql, &options, &[], &format!(" order by random() limit {}", s.size));
    wrap(&mut sql, &query);
    asset_list(&asset_texts(db, sql).await?, Some(auth))
}

pub async fn large_assets(db: &mut imora_core::db::Db, auth: &AuthContext, s: Search) -> ApiResult<RawJson> {
    reject_trash_for_space(&s)?;
    if s.visibility.as_deref() == Some("locked") {
        require_elevated(auth)?;
    }
    space_checks(db, auth, &s).await?;

    let users = user_ids(db, auth, s.visibility.as_deref()).await?;
    scoped_spaces(db, auth, shared_scope(&s), s.is_favorite == Some(true)).await?;
    let people = resolve_people(db, auth, s.person_ids.as_deref(), shared_scope(&s)).await?;
    let mut options = options(&s, auth, &people);
    options.user_ids = Some(users);

    let mut sql = Sql::default();
    let mut built = asset_filter::build_with_local_taken(&mut sql, &options);
    // `withExifInner` once more, its join folds into one already made.
    built.join(builder::EXIF_JOIN.into());
    if !options.with_exif {
        built.selects.push(r#"to_json("asset_exif") as "exifInfo""#.into());
    }
    if s.visibility.as_deref() != Some("hidden") {
        built.conditions.push(r#""asset"."visibility" != 'hidden'"#.into());
    }
    let minimum = sql.param(s.min_file_size.unwrap_or(0));
    built.conditions.push(format!(r#""asset_exif"."fileSizeInByte" > {minimum}::bigint"#));
    let mut selects = built.selects.clone();
    selects.push(asset_columns());
    selects.push(favorites::column(&mut sql, options.auth_user_id));
    let query = format!(
        r#"select {} {} order by "asset_exif"."fileSizeInByte" desc limit {}"#,
        selects.join(", "),
        built.sql_tail(),
        s.size
    );
    wrap(&mut sql, &query);
    asset_list(&asset_texts(db, sql).await?, Some(auth))
}

/// the resolved smart search, `resolveSmartSearch` in gallery.
pub struct Smart {
    pub options: Options,
    pub embedding: String,
    pub max_distance: f64,
    pub people: People,
    pub probes: i64,
}

pub async fn resolve_smart(
    state: &AppState,
    db: &mut imora_core::db::Db,
    auth: &AuthContext,
    s: &Search,
    facets: bool,
) -> ApiResult<Smart> {
    if !facets && s.visibility.as_deref() == Some("locked") {
        require_elevated(auth)?;
    }
    reject_trash_for_space(s)?;
    if s.space_id.is_some() && s.with_shared_spaces == Some(true) {
        return Err(ApiError::bad_request("Cannot use both spaceId and withSharedSpaces"));
    }
    if let Some(space) = s.space_id {
        space_scope(db, auth, space).await?;
    }
    if s.space_person_ids.as_ref().is_some_and(|ids| !ids.is_empty()) && s.space_id.is_none() {
        return Err(ApiError::bad_request("spacePersonIds requires spaceId"));
    }
    let album_ids = s.album_ids.clone().unwrap_or_default();
    let album_scoped = !album_ids.is_empty();
    if album_scoped {
        access::require(db, auth, Permission::AlbumRead, &album_ids).await?;
    }

    let config = SystemConfig::load_cached(db).await?.machine_learning;
    if !config.smart_search() {
        return Err(ApiError::bad_request("Smart search is not enabled"));
    }
    let embedding = if let Some(query) = s.query.as_deref().filter(|q| !q.is_empty()) {
        state
            .machine_learning
            .encode_text(&config.pool(), &config.clip.model_name, query, s.language.as_deref())
            .await?
    } else if let Some(asset) = s.query_asset_id {
        access::require(db, auth, Permission::AssetRead, &[asset]).await?;
        let mut sql = Sql::default();
        let id = sql.param(asset);
        sql.push(&format!(r#"select embedding::text from smart_search where "assetId" = {id}::uuid"#));
        sql.text(db).await?.ok_or_else(|| ApiError::bad_request(format!("Asset {asset} has no embedding")))?
    } else {
        return Err(ApiError::bad_request("Either `query` or `queryAssetId` must be set"));
    };

    // the facets' favorites probe spans every space the caller belongs to, `withFavoriteSpaces`.
    let favorite = s.is_favorite == Some(true) || (facets && s.with_shared_spaces == Some(true));
    scoped_spaces(db, auth, s.with_shared_spaces == Some(true) || album_scoped, favorite).await?;
    let visibility = if facets { None } else { s.visibility.as_deref() };
    let users = if album_scoped { None } else { Some(user_ids(db, auth, visibility).await?) };
    let people = resolve_people(db, auth, s.person_ids.as_deref(), shared_scope(s)).await?;

    let mut options = options(s, auth, &People::default());
    options.visibility = resolved_visibility(visibility, auth);
    options.user_ids = users;
    options.rating_is_minimum = true;
    let probes = imora_core::db::vector::clip_probes(db).await?;
    Ok(Smart { options, embedding, max_distance: config.clip.max_distance, people, probes })
}

/// `isActiveDistanceThreshold`.
pub fn distance_threshold(max_distance: f64) -> bool {
    max_distance > 0.0 && max_distance < 2.0
}

pub async fn smart(state: &AppState, db: &mut imora_core::db::Db, auth: &AuthContext, s: Search) -> ApiResult<RawJson> {
    if s.structured {
        return Err(new_shape_unsupported());
    }
    let resolved = resolve_smart(state, db, auth, &s, false).await?;
    let page = s.page.unwrap_or(1);

    let mut sql = Sql::default();
    let mut built = asset_filter::build_with_local_taken(&mut sql, &resolved.options);
    built.joins.push(r#"inner join "smart_search" on "asset"."id" = "smart_search"."assetId""#.into());
    if resolved.people.force_empty {
        built.conditions.push("false".into());
    }
    let embedding = sql.param(&resolved.embedding);
    if distance_threshold(resolved.max_distance) {
        let max = sql.param(resolved.max_distance);
        built.conditions.push(format!("(smart_search.embedding <=> {embedding}::vector) <= {max}::float8"));
    }
    if !resolved.people.person_ids.is_empty() {
        let parts: Vec<String> = resolved
            .people
            .person_ids
            .iter()
            .map(|id| {
                format!(
                    r#"exists (select from "asset_face" where "asset_face"."assetId" = "asset"."id" and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true and "asset_face"."personGroupId" = {}::uuid)"#,
                    sql.param(id)
                )
            })
            .collect();
        built.conditions.push(if parts.len() == 1 { parts[0].clone() } else { format!("({})", parts.join(" and ")) });
    }
    if !resolved.people.identity_ids.is_empty() {
        let condition = builder::each_identity(&mut sql, &resolved.people.identity_ids);
        built.conditions.push(condition);
    }

    let mut selects = built.selects.clone();
    selects.push(asset_columns());
    selects.push(favorites::column(&mut sql, resolved.options.auth_user_id));
    let base = format!(
        "select {} {} order by smart_search.embedding <=> {embedding}::vector",
        selects.join(", "),
        built.sql_tail()
    );
    let offset = (page - 1) * s.size;
    let query = match s.order.as_deref() {
        Some(direction) => format!(
            r#"select * from ({base} limit 500) as "candidates" order by "candidates"."fileCreatedAt" {direction} nulls last, "candidates"."id" limit {} offset {offset}"#,
            s.size + 1
        ),
        None => format!("{base} limit {} offset {offset}", s.size + 1),
    };
    wrap(&mut sql, &query);

    let mut tx = db.transaction().await?;
    let mut probes = Sql::default();
    probes.push(&format!("set local vchordrq.probes = {}", resolved.probes));
    probes.try_execute(&mut tx).await.map_err(ApiError::internal)?;
    let rows = asset_texts(&mut tx, sql).await?;
    tx.commit().await?;

    let (items, next_page) = paginate(rows, s.size, page);
    search_response(&items, auth, next_page)
}

/// `getExploreData`: a photo per city with enough photos, and the latest uploads.
pub async fn explore(db: &mut imora_core::db::Db, auth: &AuthContext) -> ApiResult<Value> {
    timeline_spaces(db, auth, true).await?;
    let user = auth.user.id;

    let mut sql = Sql::default();
    let owner = sql.param(user);
    sql.push(&format!(
        r#"select json_build_object('data', "assetId", 'value', "asset_exif"."city")::text from (with "cities" as (select "city" from "asset_exif" where "city" is not null group by "city" having count("assetId") >= 5) select distinct on ("asset_exif"."city") "assetId", "asset_exif"."city" from "asset" inner join "asset_exif" on "asset"."id" = "asset_exif"."assetId" inner join "cities" on "asset_exif"."city" = "cities"."city" where "asset"."ownerId" = {owner}::uuid and "visibility" = 'timeline' and "type" = 'IMAGE' and "deletedAt" is null limit 12) as "asset_exif""#
    ));
    let cities = sql.json_rows(db).await?;
    let city_ids: Vec<Uuid> = cities.iter().filter_map(|c| c["data"].as_str()?.parse().ok()).collect();
    let city_assets = with_all_relations(db, &city_ids, user).await?;

    let mut sql = Sql::default();
    let owner = sql.param(user);
    sql.push(&format!(
        r#"select "id" from "asset" where "ownerId" = {owner}::uuid and "asset"."visibility" = 'timeline' and "type" = 'IMAGE' and "deletedAt" is null order by "createdAt" desc limit 12"#
    ));
    let recent_ids = sql.uuids_column(db).await?;
    let recent_assets = with_all_relations(db, &recent_ids, user).await?;

    let options = MapOptions::default();
    let city_items: Vec<Value> = city_assets
        .iter()
        .map(|asset| json!({ "value": asset["exifInfo"]["city"], "data": map_asset(asset, &options) }))
        .collect();
    let recent_items: Vec<Value> = recent_assets
        .iter()
        .map(|asset| json!({ "value": asset["createdAt"], "data": map_asset(asset, &options) }))
        .collect();
    Ok(json!([
        { "fieldName": "exifInfo.city", "items": city_items },
        { "fieldName": "createdAt", "items": recent_items },
    ]))
}

/// `getByIdsWithAllRelationsButStacks`, rows in the order postgres returns them.
async fn with_all_relations(db: &mut imora_core::db::Db, ids: &[Uuid], viewer: Uuid) -> ApiResult<Vec<Value>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut sql = Sql::default();
    let faces = builder::faces_and_people(&mut sql, Some(viewer));
    let favorite = favorites::column(&mut sql, Some(viewer));
    let list = sql.uuids(ids);
    let query = format!(
        r#"select {columns}, {favorite}, {faces}, (select coalesce(json_agg(agg), '[]') from (select "tag"."id", "tag"."value", "tag"."createdAt", "tag"."updatedAt", "tag"."color", "tag"."parentId" from "tag" inner join "tag_asset" on "tag"."id" = "tag_asset"."tagId" where "asset"."id" = "tag_asset"."assetId") as agg) as "tags", to_json("asset_exif") as "exifInfo" from "asset" left join "asset_exif" on "asset"."id" = "asset_exif"."assetId" where "asset"."id" = any({list})"#,
        columns = asset_columns()
    );
    wrap(&mut sql, &query);
    asset_rows(db, sql).await
}

/// `searchPlaces`, trigram matches over the geocoding places.
pub async fn places(db: &mut imora_core::db::Db, name: &str) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let p: Vec<String> = (0..8).map(|_| sql.param(name)).collect();
    let query = format!(
        r#"select * from "geodata_places" where f_unaccent(name) %>> f_unaccent({}) or f_unaccent("admin2Name") %>> f_unaccent({}) or f_unaccent("admin1Name") %>> f_unaccent({}) or f_unaccent("alternateNames") %>> f_unaccent({}) order by coalesce(f_unaccent(name) <->>> f_unaccent({}), 0.1) + coalesce(f_unaccent("admin2Name") <->>> f_unaccent({}), 0.1) + coalesce(f_unaccent("admin1Name") <->>> f_unaccent({}), 0.1) + coalesce(f_unaccent("alternateNames") <->>> f_unaccent({}), 0.1) limit 20"#,
        p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7]
    );
    wrap(&mut sql, &query);
    let rows = sql.json_rows(db).await?;
    let places: Vec<Value> = rows
        .iter()
        .map(|place| {
            let mut out = serde_json::Map::new();
            out.insert("name".into(), place["name"].clone());
            out.insert("latitude".into(), place["latitude"].clone());
            out.insert("longitude".into(), place["longitude"].clone());
            if !place["admin1Name"].is_null() {
                out.insert("admin1name".into(), place["admin1Name"].clone());
            }
            if !place["admin2Name"].is_null() {
                out.insert("admin2name".into(), place["admin2Name"].clone());
            }
            Value::Object(out)
        })
        .collect();
    Ok(places.into())
}

/// `getAssetsByCity`: one photo per city, walking the cities in order with a recursive query.
pub async fn cities(db: &mut imora_core::db::Db, auth: &AuthContext) -> ApiResult<Value> {
    let users = user_ids(db, auth, None).await?;
    timeline_spaces(db, auth, true).await?;

    let mut sql = Sql::default();
    let favorite = favorites::column(&mut sql, Some(auth.user.id));
    let (first, second) = (sql.uuids(&users), sql.uuids(&users));
    let query = format!(
        r#"with recursive "cte" as ((select "city", "assetId" from "asset_exif" inner join "asset" on "asset"."id" = "asset_exif"."assetId" where "asset"."ownerId" = any({first}) and "asset"."visibility" = 'timeline' and "asset"."type" = 'IMAGE' and "asset"."deletedAt" is null order by "city" limit 1) union all (select "l"."city", "l"."assetId" from "cte" inner join lateral (select "city", "assetId" from "asset_exif" inner join "asset" on "asset"."id" = "asset_exif"."assetId" where "asset"."ownerId" = any({second}) and "asset"."visibility" = 'timeline' and "asset"."type" = 'IMAGE' and "asset"."deletedAt" is null and "asset_exif"."city" > "cte"."city" order by "city" limit 1) as "l" on true)) select {columns}, {favorite}, to_jsonb("asset_exif") as "exifInfo" from "asset" inner join "asset_exif" on "asset"."id" = "asset_exif"."assetId" inner join "cte" on "asset"."id" = "cte"."assetId" order by "asset_exif"."city""#,
        columns = asset_columns()
    );
    wrap(&mut sql, &query);
    let items = asset_rows(db, sql).await?;
    Ok(map_all(&items, None).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_checksums_like_node_buffers() {
        assert_eq!(decode_checksum("0a0bzz"), vec![0x0a, 0x0b]);
        assert_eq!(decode_checksum("abc"), vec![0xab]);
        assert_eq!(decode_checksum("AAECAwQFBgcICQoLDA0ODxAREhM="), (0u8..20).collect::<Vec<_>>());
    }

    #[test]
    fn paginates_with_one_extra_row() {
        let rows = vec![json!(1), json!(2), json!(3)];
        assert_eq!(paginate(rows.clone(), 2, 1), (vec![json!(1), json!(2)], Some("2".into())));
        assert_eq!(paginate(rows, 3, 4), (vec![json!(1), json!(2), json!(3)], None));
    }
}
