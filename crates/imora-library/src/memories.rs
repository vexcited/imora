//! memories, gallery's `MemoryService` for the requests its web and apps make.
//!
//! gallery generates memories in a nightly job that imora has no handler for yet, so it reads and
//! edits the rows gallery wrote.

use std::{borrow::Cow, collections::HashSet};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json, value::RawValue};
use uuid::Uuid;

use imora_core::{
    access::{self, Permission},
    asset_json::{AssetJson, AssetRow, Field},
    asset_response::{MapOptions, map_asset},
    auth::AuthContext,
    db::raw::{Sql, iso_sql},
    error::{ApiError, ApiResult},
    favorites,
    http::{Dto, RawJson, Validator},
    spaces::has_space_membership,
    state::AppState,
    system_config::MemoriesConfig,
};
use imora_js as js;

const TYPES: [&str; 2] = ["on_this_day", "rule"];
const ORDERS: [&str; 3] = ["asc", "desc", "random"];
const DATE_COLUMNS: [&str; 7] = ["createdAt", "updatedAt", "deletedAt", "memoryAt", "seenAt", "showAt", "hideAt"];

/// `MEMORY_TYPE_METADATA`, the type keys and whether they are on by default.
const MEMORY_TYPE_KEYS: [&str; 12] = [
    "on_this_day",
    "birthday",
    "recent_trip",
    "month_recap",
    "favorites_throwback",
    "on_this_day_place",
    "season_recap",
    "people_together",
    "video_moments",
    "trip_anniversary",
    "themed",
    "person_throwback",
];

/// `MemorySearchDto`.
pub struct MemorySearch {
    id: Option<Uuid>,
    kind: Option<String>,
    date: Option<String>,
    is_trashed: Option<bool>,
    is_saved: Option<bool>,
    is_upcoming: Option<bool>,
    size: Option<i64>,
    page: Option<i64>,
    order: Option<String>,
}

impl Dto for MemorySearch {
    fn validate(v: &mut Validator) -> Self {
        Self {
            id: v.optional_uuid("id"),
            kind: v.optional_enum("type", &TYPES),
            date: v.optional_iso_date("for"),
            is_trashed: v.optional_stringbool("isTrashed"),
            is_saved: v.optional_stringbool("isSaved"),
            is_upcoming: v.optional_stringbool("isUpcoming"),
            size: v.optional_coerced_int("size", 1, i64::MAX),
            page: v.optional_coerced_int("page", 1, i64::MAX),
            order: v.optional_enum("order", &ORDERS),
        }
    }
}

/// `MemoryCreateDto`.
pub struct MemoryCreate {
    kind: String,
    data: Map<String, Value>,
    memory_at: String,
    asset_ids: Option<Vec<Uuid>>,
    is_saved: Option<bool>,
    seen_at: Option<String>,
    show_at: Option<String>,
    hide_at: Option<String>,
}

impl Dto for MemoryCreate {
    fn validate(v: &mut Validator) -> Self {
        let dto = Self {
            kind: v.enum_value("type", &TYPES),
            data: v.record("data"),
            memory_at: v.iso_datetime("memoryAt"),
            asset_ids: v.uuid_list("assetIds", true),
            is_saved: v.optional_bool("isSaved"),
            seen_at: v.optional_iso_datetime("seenAt"),
            show_at: v.optional_iso_datetime("showAt"),
            hide_at: v.optional_iso_datetime("hideAt"),
        };
        if !v.has_aborting_issue() {
            let year = dto.data.get("year").and_then(Value::as_f64);
            let valid =
                dto.kind != "on_this_day" || year.is_some_and(|y| y.fract() == 0.0 && (1000.0..=9999.0).contains(&y));
            v.refine_at(&["data".into(), "year".into()], valid, "Invalid input: expected number, received undefined");
        }
        dto
    }
}

/// `MemoryUpdateDto`, at least one field is required.
pub struct MemoryUpdate {
    is_saved: Option<bool>,
    seen_at: Option<String>,
    memory_at: Option<String>,
}

impl Dto for MemoryUpdate {
    fn validate(v: &mut Validator) -> Self {
        let dto = Self {
            is_saved: v.optional_bool("isSaved"),
            seen_at: v.optional_iso_datetime("seenAt"),
            memory_at: v.optional_iso_datetime("memoryAt"),
        };
        if !v.has_aborting_issue() {
            let any = v.raw("isSaved").is_some() || v.raw("seenAt").is_some() || v.raw("memoryAt").is_some();
            v.refine_root(any, "At least one of the following fields is required: isSaved, seenAt, memoryAt");
        }
        dto
    }
}

/// `new Date(input)` stored by gallery, which keeps milliseconds.
/// `new Date(input).toISOString()`, a 500 when javascript would get an invalid date.
fn parse_date(input: &str) -> ApiResult<String> {
    js::parse_date(input).ok_or_else(|| ApiError::internal(format_args!("invalid date {input}")))
}

fn js_now() -> String {
    js::iso(Timestamp::now())
}

/// `asLocalTime(DateTime.now())`: `showAt` holds a calendar date as utc midnight, so "now" is the
/// server's wall clock read as utc.
fn local_now() -> String {
    as_local_time(Timestamp::now(), &jiff::tz::TimeZone::system())
}

fn as_local_time(at: Timestamp, zone: &jiff::tz::TimeZone) -> String {
    js::iso(at.to_zoned(zone.clone()).datetime().to_zoned(jiff::tz::TimeZone::UTC).map_or(at, |z| z.timestamp()))
}

/// `memory.*` with its dates in their javascript form under `iso:` keys.
fn memory_columns() -> String {
    let dates: Vec<String> =
        DATE_COLUMNS.iter().map(|c| format!(r#"{} as "iso:{c}""#, iso_sql(&format!(r#""memory"."{c}""#)))).collect();
    format!(r#""memory".*, {}"#, dates.join(", "))
}

/// the assets of a memory as `jsonArrayFrom` hands them over, oldest first, `favorite` is their
/// [`favorites::column`].
fn assets_column(hide_hidden_people: bool, favorite: &str) -> String {
    let people = if hide_hidden_people {
        r#" and not exists (select 1 as "one" from "asset_face"
              inner join "person" on "person"."personGroupId" = "asset_face"."personGroupId" and "person"."ownerId" = "memory"."ownerId"
              where "asset_face"."assetId" = "asset"."id" and "person"."isHidden" = true)"#
    } else {
        ""
    };
    format!(
        r#"(select coalesce(json_agg(agg), '[]') from (
          select "asset".*, coalesce((select "asset_video_trim"."duration" from "asset_video_trim" where "asset_video_trim"."assetId" = "asset"."id"), "asset"."duration") as "projectedDuration", {favorite} from "asset" inner join "memory_asset" on "asset"."id" = "memory_asset"."assetId"
          where "memory_asset"."memoriesId" = "memory"."id" and "asset"."visibility" = 'timeline'
            and "asset"."deletedAt" is null{people}
          order by "asset"."localDateTime" asc
        ) as agg) as "assets""#
    )
}

/// `baseSearchBuilder` for `GET /memories`, which only hides upcoming memories on request.
fn filters(sql: &mut Sql, dto: &MemorySearch, now: &str) -> Vec<String> {
    let mut wheres = Vec::new();
    if let Some(saved) = dto.is_saved {
        wheres.push(format!(r#""isSaved" = {}"#, saved));
    }
    if let Some(kind) = &dto.kind {
        wheres.push(format!(r#""type" = {}"#, sql.param(kind)));
    }
    let date = dto.date.as_deref().map(|d| format!("{d}T00:00:00.000Z"));
    if dto.is_upcoming.is_none()
        && let Some(date) = &date
    {
        wheres.push(format!(r#"("showAt" is null or "showAt" <= {}::timestamptz)"#, sql.param(date)));
    }
    if let Some(date) = &date {
        wheres.push(format!(r#"("hideAt" is null or "hideAt" >= {}::timestamptz)"#, sql.param(date)));
    }
    match dto.is_upcoming {
        Some(true) => wheres.push(format!(r#""showAt" > {}::timestamptz"#, sql.param(now))),
        Some(false) => wheres.push(format!(r#"("showAt" is null or "showAt" <= {}::timestamptz)"#, sql.param(now))),
        None => {}
    }
    let trashed = if dto.is_trashed == Some(true) { "is not" } else { "is" };
    wheres.push(format!(r#""deletedAt" {trashed} null"#));
    wheres
}

/// `accessibleSearchBuilder`: owned memories, and memories holding a timeline asset the caller
/// owns or sees through a partner. the shared space arms never match without a space membership.
fn accessible(sql: &mut Sql, user: Uuid) -> String {
    let user = sql.param(user);
    format!(
        r#"("memory"."ownerId" = {user}::uuid or exists (select "memory_asset"."assetId" from "memory_asset"
          inner join "asset" on "asset"."id" = "memory_asset"."assetId"
          where "memory_asset"."memoriesId" = "memory"."id" and "asset"."visibility" = 'timeline'
            and "asset"."deletedAt" is null
            and ("asset"."ownerId" = {user}::uuid or exists (select "partner"."sharedById" from "partner"
              where "partner"."sharedWithId" = {user}::uuid and "partner"."sharedById" = "asset"."ownerId"))))"#
    )
}

/// `getAdminAvailableMemoryTypeKeys`, in registry order.
pub fn available_type_list(config: &MemoriesConfig) -> Vec<&'static str> {
    let available = available_types(config);
    MEMORY_TYPE_KEYS.into_iter().filter(|key| available.contains(key)).collect()
}

/// `getAdminAvailableMemoryTypeKeys`.
fn available_types(config: &MemoriesConfig) -> HashSet<&'static str> {
    MEMORY_TYPE_KEYS
        .into_iter()
        .filter(|key| {
            if let Some(explicit) = config.types.get(*key) {
                return *explicit;
            }
            let legacy = match *key {
                "birthday" => config.birthday,
                "recent_trip" => config.recent_trips,
                _ => None,
            };
            legacy.unwrap_or(true)
        })
        .collect()
}

/// the columns of a memory row the list reads, with its assets as rows.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MemoryRow<'a> {
    #[serde(borrow, default)]
    id: Field<'a>,
    #[serde(borrow, default, rename = "iso:createdAt")]
    created_at: Field<'a>,
    #[serde(borrow, default, rename = "iso:updatedAt")]
    updated_at: Field<'a>,
    #[serde(borrow, default, rename = "iso:deletedAt")]
    deleted_at: Field<'a>,
    #[serde(borrow, default, rename = "iso:memoryAt")]
    memory_at: Field<'a>,
    #[serde(borrow, default, rename = "iso:seenAt")]
    seen_at: Field<'a>,
    #[serde(borrow, default, rename = "iso:showAt")]
    show_at: Field<'a>,
    #[serde(borrow, default, rename = "iso:hideAt")]
    hide_at: Field<'a>,
    #[serde(borrow, default)]
    owner_id: Field<'a>,
    #[serde(borrow, default, rename = "type")]
    kind: Field<'a>,
    #[serde(borrow)]
    data: &'a RawValue,
    #[serde(borrow, default)]
    is_saved: Field<'a>,
    #[serde(borrow, default)]
    assets: Vec<AssetRow<'a>>,
}

/// the keys of a memory's `data` the list looks at.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct MemoryData<'a> {
    #[serde(borrow, default)]
    rule_id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    title: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    subtitle: Option<Cow<'a, str>>,
}

/// [`map_memory`] for a list, written without building json values.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MemoryJson<'a> {
    id: Field<'a>,
    created_at: Field<'a>,
    updated_at: Field<'a>,
    #[serde(skip_serializing_if = "Field::is_null")]
    deleted_at: Field<'a>,
    memory_at: Field<'a>,
    #[serde(skip_serializing_if = "Field::is_null")]
    seen_at: Field<'a>,
    #[serde(skip_serializing_if = "Field::is_null")]
    show_at: Field<'a>,
    #[serde(skip_serializing_if = "Field::is_null")]
    hide_at: Field<'a>,
    owner_id: Field<'a>,
    #[serde(rename = "type")]
    kind: Field<'a>,
    /// `jsonb` keeps a number's scale, `JSON.parse` does not.
    data: Box<RawValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<Cow<'a, str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subtitle: Option<Cow<'a, str>>,
    is_saved: Field<'a>,
    assets: Vec<AssetJson<'a>>,
}

impl<'a> MemoryRow<'a> {
    fn data(&self) -> MemoryData<'a> {
        serde_json::from_str(self.data.get()).unwrap_or_default()
    }

    /// whether the admin and the user show this kind of memory; saved ones always show.
    fn visible(&self, available: &HashSet<&str>, user_types: &Map<String, Value>) -> bool {
        if self.is_saved.is_true() {
            return true;
        }
        let kind = self.kind.str();
        let rule = self.data().rule_id;
        let key = match kind.as_deref() {
            Some("on_this_day") => "on_this_day",
            Some("rule") => match rule.as_deref() {
                Some(rule) => rule,
                None => return true,
            },
            _ => return true,
        };
        let Some(key) = MEMORY_TYPE_KEYS.iter().find(|k| **k == key) else { return true };
        available.contains(key) && user_types.get(*key).and_then(Value::as_bool).unwrap_or(true)
    }

    fn map(&'a self, options: &MapOptions) -> ApiResult<MemoryJson<'a>> {
        let rule = self.kind.str().is_some_and(|kind| kind == "rule");
        let data = if rule { self.data() } else { MemoryData::default() };
        Ok(MemoryJson {
            id: self.id,
            created_at: self.created_at,
            updated_at: self.updated_at,
            deleted_at: self.deleted_at,
            memory_at: self.memory_at,
            seen_at: self.seen_at,
            show_at: self.show_at,
            hide_at: self.hide_at,
            owner_id: self.owner_id,
            kind: self.kind,
            data: RawValue::from_string(js::restringify(self.data.get())?)?,
            title: data.title,
            subtitle: data.subtitle,
            is_saved: self.is_saved,
            assets: self.assets.iter().map(|asset| asset.map(options)).collect(),
        })
    }
}

/// `mapMemory`, keys gallery leaves `undefined` are left out.
fn map_memory(memory: &Value) -> Value {
    let date = |key: &str| memory[format!("iso:{key}")].clone();
    let mut out = Map::new();
    out.insert("id".into(), memory["id"].clone());
    out.insert("createdAt".into(), date("createdAt"));
    out.insert("updatedAt".into(), date("updatedAt"));
    for key in ["deletedAt", "memoryAt", "seenAt", "showAt", "hideAt"] {
        let value = date(key);
        if key == "memoryAt" || !value.is_null() {
            out.insert(key.into(), value);
        }
    }
    out.insert("ownerId".into(), memory["ownerId"].clone());
    out.insert("type".into(), memory["type"].clone());
    out.insert("data".into(), memory["data"].clone());
    if memory["type"] == "rule" {
        for key in ["title", "subtitle"] {
            if let Some(text) = memory["data"][key].as_str() {
                out.insert(key.into(), text.into());
            }
        }
    }
    out.insert("isSaved".into(), memory["isSaved"].clone());
    let options = MapOptions::default();
    let assets: Vec<Value> =
        memory["assets"].as_array().into_iter().flatten().map(|asset| map_asset(asset, &options)).collect();
    out.insert("assets".into(), assets.into());
    Value::Object(out)
}

async fn user_memory_types(db: &mut imora_core::db::Db, user: Uuid) -> ApiResult<Map<String, Value>> {
    let mut sql = Sql::default();
    let user = sql.param(user);
    sql.push(&format!(
        r#"select coalesce(value -> 'memories' -> 'types', '{{}}')::text from user_metadata
          where "userId" = {user}::uuid and key = 'preferences'"#
    ));
    let text = sql.text(db).await?;
    Ok(text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
}

/// `searchAccessible` then the type and asset access filters of `search`.
pub async fn search(state: &AppState, auth: &AuthContext, dto: MemorySearch) -> ApiResult<RawJson> {
    let mut db = state.db();
    let user = auth.user.id;
    if has_space_membership(&mut db, user).await? {
        return Err(ApiError::unsupported("memories with shared spaces"));
    }

    let mut sql = Sql::default();
    let favorite = favorites::column(&mut sql, Some(user));
    let now = local_now();
    let mut wheres = filters(&mut sql, &dto, &now);
    wheres.push(accessible(&mut sql, user));
    if let Some(id) = dto.id {
        wheres.push(format!(r#""id" = {}::uuid"#, sql.param(id)));
    }
    let order = match dto.order.as_deref() {
        Some("random") => "RANDOM()".to_string(),
        other => {
            let direction = other.unwrap_or("desc");
            format!(r#""showAt" {direction} nulls last, "memoryAt" {direction}"#)
        }
    };
    let mut paging = String::new();
    if let Some(size) = dto.size {
        paging.push_str(&format!(" limit {size}"));
        if let Some(page) = dto.page {
            paging.push_str(&format!(" offset {}", (page - 1) * size));
        }
    }
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select {assets}, {columns} from "memory" where {wheres}
          order by {order}{paging}) as t"#,
        assets = assets_column(true, &favorite),
        columns = memory_columns(),
        wheres = wheres.join(" and "),
    ));
    let texts: Vec<String> =
        sql.text_rows(&mut db).await?.into_iter().filter_map(|row| row.into_iter().next().flatten()).collect();
    let mut memories =
        texts.iter().map(|text| serde_json::from_str::<MemoryRow>(text)).collect::<Result<Vec<_>, _>>()?;

    let ids: HashSet<Uuid> = memories.iter().flat_map(|memory| memory.assets.iter().filter_map(AssetRow::id)).collect();
    let allowed = access::check(&mut db, auth, Permission::AssetView, &ids).await?;
    let config = imora_core::system_config::SystemConfig::load_cached(&mut db).await?;
    let available = available_types(&config.memories);
    let user_types = user_memory_types(&mut db, user).await?;

    memories.retain_mut(|memory| {
        if !memory.visible(&available, &user_types) {
            return false;
        }
        memory.assets.retain(|asset| asset.id().is_some_and(|id| allowed.contains(&id)));
        !memory.assets.is_empty()
    });
    let options = MapOptions::default();
    let out = memories.iter().map(|memory| memory.map(&options)).collect::<ApiResult<Vec<_>>>()?;
    RawJson::of(&out)
}

/// `statisticsAccessible`.
pub async fn statistics(db: &mut imora_core::db::Db, auth: &AuthContext, dto: MemorySearch) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let now = local_now();
    let mut wheres = filters(&mut sql, &dto, &now);
    wheres.push(accessible(&mut sql, auth.user.id));
    sql.push(&format!(r#"select count(*)::text from "memory" where {}"#, wheres.join(" and ")));
    let total: i64 = sql.text(db).await?.and_then(|t| t.parse().ok()).unwrap_or(0);
    Ok(json!({ "total": total }))
}

/// `getByIdBuilder`.
async fn find(db: &mut imora_core::db::Db, id: Uuid, viewer: Uuid) -> ApiResult<Option<Value>> {
    let mut sql = Sql::default();
    let favorite = favorites::column(&mut sql, Some(viewer));
    let id = sql.param(id);
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select {columns}, {assets} from "memory"
          where "id" = {id}::uuid and "deletedAt" is null) as t"#,
        columns = memory_columns(),
        assets = assets_column(false, &favorite),
    ));
    sql.json_row(db).await
}

/// `findOrFail(..., 'Memory')`, the viewer's hidden space scope is empty without memberships.
async fn find_or_fail(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Value> {
    if has_space_membership(db, auth.user.id).await? {
        return Err(ApiError::unsupported("memories with shared spaces"));
    }
    find(db, id, auth.user.id).await?.ok_or_else(|| ApiError::bad_request("Memory not found"))
}

async fn find_or_throw(db: &mut imora_core::db::Db, id: Uuid, viewer: Uuid) -> ApiResult<Value> {
    find(db, id, viewer).await?.ok_or_else(|| ApiError::internal("no result"))
}

pub async fn get(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Value> {
    access::require(db, auth, Permission::MemoryRead, &[id]).await?;
    Ok(map_memory(&find_or_fail(db, auth, id).await?))
}

/// `create`: only the caller's own assets are added.
pub async fn create(db: &mut imora_core::db::Db, auth: &AuthContext, dto: MemoryCreate) -> ApiResult<Value> {
    let mut unique = Vec::new();
    for id in dto.asset_ids.unwrap_or_default() {
        if !unique.contains(&id) {
            unique.push(id);
        }
    }
    let elevated = auth.session.as_ref().is_some_and(|s| s.has_elevated_permission);
    let allowed = access::asset_owner(db, auth.user.id, &unique.iter().copied().collect(), elevated).await?;
    let assets: Vec<Uuid> = unique.into_iter().filter(|id| allowed.contains(id)).collect();

    let mut sql = Sql::default();
    let mut columns = vec![r#""ownerId""#, r#""type""#, r#""data""#];
    let mut values = vec![
        format!("{}::uuid", sql.param(auth.user.id)),
        sql.param(&dto.kind),
        format!("{}::jsonb", sql.param(Value::Object(dto.data))),
    ];
    if let Some(saved) = dto.is_saved {
        columns.push(r#""isSaved""#);
        values.push(saved.to_string());
    }
    columns.push(r#""memoryAt""#);
    values.push(format!("{}::timestamptz", sql.param(parse_date(&dto.memory_at)?)));
    for (column, value) in [(r#""showAt""#, &dto.show_at), (r#""hideAt""#, &dto.hide_at), (r#""seenAt""#, &dto.seen_at)]
    {
        if let Some(value) = value {
            columns.push(column);
            values.push(format!("{}::timestamptz", sql.param(parse_date(value)?)));
        }
    }
    sql.push(&format!(
        r#"insert into "memory" ({}) values ({}) returning "id""#,
        columns.join(", "),
        values.join(", ")
    ));

    let id = {
        let mut tx = db.transaction().await?;
        let id = *sql.uuids_column(&mut tx).await?.first().ok_or_else(|| ApiError::internal("no memory id"))?;
        if !assets.is_empty() {
            let mut sql = Sql::default();
            let memory = sql.param(id);
            let rows: Vec<String> =
                assets.iter().map(|a| format!("({memory}::uuid, {}::uuid)", sql.param(a))).collect();
            sql.push(&format!(
                r#"insert into "memory_asset" ("memoriesId", "assetId") values {} returning "assetId""#,
                rows.join(", ")
            ));
            sql.uuids_column(&mut tx).await?;
        }
        tx.commit().await?;
        id
    };
    Ok(map_memory(&find_or_throw(db, id, auth.user.id).await?))
}

pub async fn update(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid, dto: MemoryUpdate) -> ApiResult<Value> {
    access::require(db, auth, Permission::MemoryUpdate, &[id]).await?;
    let mut sql = Sql::default();
    let mut sets = Vec::new();
    if let Some(saved) = dto.is_saved {
        sets.push(format!(r#""isSaved" = {saved}"#));
    }
    if let Some(memory_at) = &dto.memory_at {
        sets.push(format!(r#""memoryAt" = {}::timestamptz"#, sql.param(parse_date(memory_at)?)));
    }
    if let Some(seen_at) = &dto.seen_at {
        sets.push(format!(r#""seenAt" = {}::timestamptz"#, sql.param(parse_date(seen_at)?)));
    }
    touch(db, sql, id, sets).await?;
    Ok(map_memory(&find_or_throw(db, id, auth.user.id).await?))
}

async fn touch(db: &mut imora_core::db::Db, mut sql: Sql, id: Uuid, sets: Vec<String>) -> ApiResult<()> {
    let id = sql.param(id);
    sql.push(&format!(r#"update "memory" set {} where "id" = {id}::uuid returning "id""#, sets.join(", ")));
    sql.uuids_column(db).await?;
    Ok(())
}

pub async fn remove(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    access::require(db, auth, Permission::MemoryDelete, &[id]).await?;
    let mut sql = Sql::default();
    let id = sql.param(id);
    sql.push(&format!(r#"delete from "memory" where "id" = {id}::uuid returning "id""#));
    sql.uuids_column(db).await?;
    Ok(())
}

async fn memory_asset_ids(db: &mut imora_core::db::Db, id: Uuid, assets: &[Uuid]) -> ApiResult<HashSet<Uuid>> {
    if assets.is_empty() {
        return Ok(HashSet::new());
    }
    let mut sql = Sql::default();
    let (id, list) = (sql.param(id), sql.uuids(assets));
    sql.push(&format!(
        r#"select "assetId" from "memory_asset" where "memoriesId" = {id}::uuid and "assetId" = any({list})"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

fn bulk_result(id: Uuid, error: Option<&str>) -> Value {
    match error {
        None => json!({ "id": id, "success": true }),
        Some(error) => json!({ "id": id, "success": false, "error": error }),
    }
}

/// `addAssets`, owner only like gallery.
pub async fn add_assets(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid, ids: Vec<Uuid>) -> ApiResult<Value> {
    access::require(db, auth, Permission::MemoryRead, &[id]).await?;
    let mut existing = memory_asset_ids(db, id, &ids).await?;
    let missing: HashSet<Uuid> = ids.iter().copied().filter(|a| !existing.contains(a)).collect();
    let elevated = auth.session.as_ref().is_some_and(|s| s.has_elevated_permission);
    let allowed = if missing.is_empty() {
        HashSet::new()
    } else {
        access::asset_owner(db, auth.user.id, &missing, elevated).await?
    };

    let mut results = Vec::new();
    let mut added = Vec::new();
    for asset in ids {
        if existing.contains(&asset) {
            results.push(bulk_result(asset, Some("duplicate")));
        } else if !allowed.contains(&asset) {
            results.push(bulk_result(asset, Some("no_permission")));
        } else {
            existing.insert(asset);
            added.push(asset);
            results.push(bulk_result(asset, None));
        }
    }
    if !added.is_empty() {
        let mut sql = Sql::default();
        let memory = sql.param(id);
        let rows: Vec<String> = added.iter().map(|a| format!("({memory}::uuid, {}::uuid)", sql.param(a))).collect();
        sql.push(&format!(
            r#"insert into "memory_asset" ("memoriesId", "assetId") values {} returning "assetId""#,
            rows.join(", ")
        ));
        sql.uuids_column(db).await?;
        let mut sql = Sql::default();
        let now = sql.param(js_now());
        touch(db, sql, id, vec![format!(r#""updatedAt" = {now}::timestamptz"#)]).await?;
    }
    Ok(results.into())
}

/// `removeAssets`, the owner removes anything, others only assets they may share.
pub async fn remove_assets(
    db: &mut imora_core::db::Db,
    auth: &AuthContext,
    id: Uuid,
    ids: Vec<Uuid>,
) -> ApiResult<Value> {
    access::require(db, auth, Permission::MemoryUpdate, &[id]).await?;
    let can_always = !access::check(db, auth, Permission::MemoryDelete, &HashSet::from([id])).await?.is_empty();
    let mut existing = memory_asset_ids(db, id, &ids).await?;
    let allowed =
        if can_always { existing.clone() } else { access::check(db, auth, Permission::AssetShare, &existing).await? };

    let mut results = Vec::new();
    let mut removed = Vec::new();
    for asset in ids {
        if !existing.contains(&asset) {
            results.push(bulk_result(asset, Some("not_found")));
        } else if !allowed.contains(&asset) {
            results.push(bulk_result(asset, Some("no_permission")));
        } else {
            existing.remove(&asset);
            removed.push(asset);
            results.push(bulk_result(asset, None));
        }
    }
    if !removed.is_empty() {
        let mut sql = Sql::default();
        let (memory, list) = (sql.param(id), sql.uuids(&removed));
        sql.push(&format!(
            r#"delete from "memory_asset" where "memoriesId" = {memory}::uuid and "assetId" = any({list}) returning "assetId""#
        ));
        sql.uuids_column(db).await?;
        let mut sql = Sql::default();
        let now = sql.param(js_now());
        touch(db, sql, id, vec![format!(r#""updatedAt" = {now}::timestamptz"#)]).await?;
    }
    Ok(results.into())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn local_time_keeps_the_wall_clock_as_utc() {
        let zone = jiff::tz::TimeZone::get("America/New_York").unwrap();
        let at: Timestamp = "2026-10-06T12:00:00Z".parse().unwrap();
        assert_eq!(as_local_time(at, &zone), "2026-10-06T08:00:00.000Z");
    }

    #[test]
    fn legacy_switches_apply_without_explicit_types() {
        let config = MemoriesConfig {
            birthday: Some(false),
            recent_trips: Some(true),
            types: HashMap::from([("recent_trip".to_string(), false)]),
        };
        let available = available_types(&config);
        assert!(!available.contains("birthday"));
        assert!(!available.contains("recent_trip"));
        assert!(available.contains("on_this_day"));
    }

    #[test]
    fn hides_disabled_types_but_keeps_saved_and_unknown_ones() {
        let available = available_types(&MemoriesConfig { birthday: None, recent_trips: None, types: HashMap::new() });
        let prefs: Map<String, Value> = serde_json::from_value(json!({ "on_this_day": false })).unwrap();
        let visible = |memory: Value| {
            let text = memory.to_string();
            let row: MemoryRow<'_> = serde_json::from_str(&text).unwrap();
            row.visible(&available, &prefs)
        };
        let rule = |saved: bool, rule: &str| json!({ "isSaved": saved, "type": "rule", "data": { "ruleId": rule } });
        assert!(visible(rule(false, "themed")));
        assert!(visible(rule(false, "made_up")));
        assert!(!visible(json!({ "isSaved": false, "type": "on_this_day", "data": { "year": 2020 } })));
        assert!(visible(json!({ "isSaved": true, "type": "on_this_day", "data": {} })));
    }
}
