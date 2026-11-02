//! the repository queries memory generation runs, gallery's sql from `asset.repository`,
//! `memory.repository`, `person.repository` and `search.repository`.

use jiff::Timestamp;
use serde_json::Value;

use super::{
    curation::{Asset, DayCount, Face},
    day,
    trip::Cluster,
};
use crate::db;
use imora_core::{db::raw::Sql, favorites, state::AppState};
use imora_js as js;

/// `AssetFileType.Preview`: memories only hold assets that have a preview.
const PREVIEWABLE: &str = r#"exists (select "asset_file"."assetId" from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" = 'preview')"#;

/// hides an asset showing a hidden person of the asset's owner, like the memory lane does.
const NO_HIDDEN_PEOPLE: &str = r#"not exists (select 1 as "one" from "asset_face" inner join "person" on "person"."personGroupId" = "asset_face"."personGroupId" and "person"."ownerId" = "asset"."ownerId" where "asset_face"."assetId" = "asset"."id" and "person"."isHidden" = true)"#;

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn int(value: &Value) -> i64 {
    value.as_i64().or_else(|| value.as_f64().map(|n| n as i64)).unwrap_or(0)
}

fn uuid_array(ids: &[String]) -> String {
    format!("{{{}}}", ids.join(","))
}

fn asset(row: &Value) -> Option<Asset> {
    Some(Asset { id: text(&row["id"])?, local: day::instant(&row["localDateTime"])? })
}

pub struct User {
    pub id: String,
    /// the `memories.types` of the user's preferences.
    pub types: Value,
}

/// `getList({ withDeleted: false })` with the preferences `getPreferences` reads.
pub async fn users(state: &AppState) -> anyhow::Result<Vec<User>> {
    let rows = db::rows(
        state,
        r#"select "id", coalesce((select "user_metadata"."value" -> 'memories' -> 'types' from "user_metadata" where "user_metadata"."userId" = "user"."id" and "user_metadata"."key" = 'preferences'), '{}'::jsonb) as "types" from "user" where "user"."deletedAt" is null order by "createdAt" desc"#,
        vec![],
    )
    .await?;
    Ok(rows.into_iter().filter_map(|row| Some(User { id: text(&row["id"])?, types: row["types"].clone() })).collect())
}

/// `SystemMetadataKey.MemoriesState`.
pub async fn state_get(state: &AppState) -> anyhow::Result<Option<Value>> {
    let rows =
        db::rows(state, r#"select "value" from "system_metadata" where "key" = 'memories-state'"#, vec![]).await?;
    Ok(rows.into_iter().next().map(|row| row["value"].clone()))
}

pub async fn state_set(state: &AppState, value: &Value) -> anyhow::Result<()> {
    db::execute(
        state,
        r#"insert into "system_metadata" ("key", "value") values ('memories-state', $1::jsonb) on conflict ("key") do update set "value" = $1::jsonb"#,
        vec![value.to_string()],
    )
    .await?;
    Ok(())
}

/// `getByDayOfYear`: per past year, up to 20 of the owner's assets taken on this day.
pub async fn by_day_of_year(
    state: &AppState,
    owner: &str,
    year: i64,
    month: i64,
    day: i64,
) -> anyhow::Result<Vec<(i64, Vec<String>)>> {
    let rows = db::rows(
        state,
        r#"with "res" as (with "today" as (select make_date(year::int, $1::int, $2::int) as "date" from generate_series((select date_part('year', min(("localDateTime" at time zone 'UTC')::date))::int from asset), $3::int) as "year") select "a".* from "today" inner join lateral (select "asset"."id", "asset"."localDateTime" from "asset" inner join "asset_job_status" on "asset"."id" = "asset_job_status"."assetId" where (asset."localDateTime" at time zone 'UTC')::date = today.date and "asset"."ownerId" = any($4::uuid[]) and "asset"."visibility" = 'timeline' and exists (select from "asset_file" where "assetId" = "asset"."id" and "asset_file"."type" = 'preview') and "asset"."deletedAt" is null order by (asset."localDateTime" at time zone 'UTC')::date desc limit 20) as "a" on true) select date_part('year', ("localDateTime" at time zone 'UTC')::date)::int as "year", json_agg("res") as "assets" from "res" group by ("localDateTime" at time zone 'UTC')::date order by ("localDateTime" at time zone 'UTC')::date desc"#,
        vec![month.to_string(), day.to_string(), (year - 1).to_string(), uuid_array(&[owner.to_owned()])],
    )
    .await?;
    Ok(rows
        .iter()
        .map(|row| {
            let ids = row["assets"].as_array().into_iter().flatten().filter_map(|a| text(&a["id"])).collect();
            (int(&row["year"]), ids)
        })
        .collect())
}

/// a memory to insert, `Insertable<MemoryTable>`.
pub struct NewMemory<'a> {
    pub owner: &'a str,
    pub kind: &'a str,
    pub data: Value,
    pub memory_at: String,
    pub show_at: String,
    pub hide_at: String,
}

/// `MemoryRepository.create`: the memory and its assets in one transaction.
pub async fn create(state: &AppState, memory: NewMemory<'_>, asset_ids: &[String]) -> anyhow::Result<String> {
    let mut connection = state.db();
    let mut tx = connection.transaction().await?;
    let mut sql = Sql::default();
    let values = [
        sql.param(memory.owner),
        sql.param(memory.kind),
        sql.param(memory.data.to_string()),
        sql.param(&memory.memory_at),
        sql.param(&memory.show_at),
        sql.param(&memory.hide_at),
    ];
    sql.push(&format!(
        r#"insert into "memory" ("ownerId", "type", "data", "memoryAt", "showAt", "hideAt") values ({}::uuid, {}, {}::jsonb, {}::timestamptz, {}::timestamptz, {}::timestamptz) returning "id"::text"#,
        values[0], values[1], values[2], values[3], values[4], values[5]
    ));
    let rows = sql.try_text_rows(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    let id = rows.into_iter().next().and_then(|row| row.into_iter().next().flatten()).unwrap_or_default();

    let mut unique: Vec<String> = Vec::new();
    for asset in asset_ids {
        if !unique.contains(asset) {
            unique.push(asset.clone());
        }
    }
    if !unique.is_empty() {
        let mut sql = Sql::default();
        let (memory, assets) = (sql.param(&id), sql.param(uuid_array(&unique)));
        sql.push(&format!(
            r#"insert into "memory_asset" ("memoriesId", "assetId") select {memory}::uuid, unnest({assets}::uuid[])"#
        ));
        sql.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    }
    tx.commit().await?;
    Ok(id)
}

/// `search(ownerId, { type: rule, for })`, counted: the rule memories visible on a day.
pub async fn rule_memories_visible(state: &AppState, owner: &str, at: Timestamp) -> anyhow::Result<i64> {
    let rows = db::rows(
        state,
        r#"select count(*)::int as "count" from "memory" where "type" = 'rule' and ("showAt" is null or "showAt" <= $1::timestamptz) and ("hideAt" is null or "hideAt" >= $1::timestamptz) and "deletedAt" is null and "ownerId" = $2::uuid"#,
        vec![js::iso(at), owner.to_owned()],
    )
    .await?;
    Ok(rows.first().map_or(0, |row| int(&row["count"])))
}

/// `search(ownerId, { type: rule, size: 20, order: desc })`, the memories `recent_trip` cools down on.
pub async fn latest_rule_memories(state: &AppState, owner: &str) -> anyhow::Result<Vec<(Value, Option<Timestamp>)>> {
    let rows = db::rows(
        state,
        r#"select "data", "memoryAt" from "memory" where "type" = 'rule' and ("showAt" is null or "showAt" <= $1::timestamptz) and "deletedAt" is null and "ownerId" = $2::uuid order by "showAt" desc nulls last, "memoryAt" desc limit 20"#,
        vec![js::iso(Timestamp::now()), owner.to_owned()],
    )
    .await?;
    Ok(rows.into_iter().map(|row| (row["data"].clone(), day::instant(&row["memoryAt"]))).collect())
}

/// `hasRuleMemory`.
pub async fn has_rule_memory(state: &AppState, owner: &str, rule: &str, dedupe_key: &str) -> anyhow::Result<bool> {
    let rows = db::rows(
        state,
        r#"select "id" from "memory" where "ownerId" = $1::uuid and "type" = 'rule' and memory.data ->> 'ruleId' = $2 and memory.data ->> 'dedupeKey' = $3 and "deletedAt" is null limit 1"#,
        vec![owner.to_owned(), rule.to_owned(), dedupe_key.to_owned()],
    )
    .await?;
    Ok(!rows.is_empty())
}

/// `deleteOnThisDay`: the plain memory of `year` a rule memory stands in for.
pub async fn delete_on_this_day(state: &AppState, owner: &str, year: i64, show_at: Timestamp) -> anyhow::Result<()> {
    db::execute(
        state,
        r#"delete from "memory" where "ownerId" = $1::uuid and "type" = 'on_this_day' and "isSaved" = false and "showAt" = $2::timestamptz and memory.data ->> 'year' = $3"#,
        vec![owner.to_owned(), js::iso(show_at), year.to_string()],
    )
    .await?;
    Ok(())
}

/// `MemoryOverlapRow`.
pub struct OverlapRow {
    pub id: String,
    pub kind: String,
    pub data: Value,
    pub saved: bool,
    pub show_at: Option<Timestamp>,
    pub hide_at: Option<Timestamp>,
    pub assets: Vec<String>,
}

/// `getForOverlapReconcile`: the owner's memories visible in the window, with the assets they show.
pub async fn overlap_rows(
    state: &AppState,
    owner: &str,
    from: Timestamp,
    to: Timestamp,
) -> anyhow::Result<Vec<OverlapRow>> {
    let rows = db::rows(
        state,
        &format!(
            r#"select "memory"."id", "memory"."type", "memory"."data", "memory"."isSaved", "memory"."showAt", "memory"."hideAt", (select coalesce(json_agg(agg), '[]') from (select "asset"."id" from "asset" inner join "memory_asset" on "asset"."id" = "memory_asset"."assetId" where "memory_asset"."memoriesId" = "memory"."id" and "asset"."visibility" = 'timeline' and "asset"."deletedAt" is null and {NO_HIDDEN_PEOPLE} order by "asset"."localDateTime" asc) as agg) as "assets" from "memory" where "memory"."ownerId" = $1::uuid and "memory"."deletedAt" is null and ("memory"."showAt" is null or "memory"."showAt" <= $2::timestamptz) and ("memory"."hideAt" is null or "memory"."hideAt" >= $3::timestamptz) order by "memory"."id""#
        ),
        vec![owner.to_owned(), js::iso(to), js::iso(from)],
    )
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| OverlapRow {
            id: text(&row["id"]).unwrap_or_default(),
            kind: text(&row["type"]).unwrap_or_default(),
            saved: row["isSaved"].as_bool() == Some(true),
            show_at: day::instant(&row["showAt"]),
            hide_at: day::instant(&row["hideAt"]),
            assets: row["assets"].as_array().into_iter().flatten().filter_map(|a| text(&a["id"])).collect(),
            data: row["data"].clone(),
        })
        .collect())
}

/// `getOldestMemoryDate`.
pub async fn oldest_memory_date(state: &AppState) -> anyhow::Result<Option<Timestamp>> {
    let rows = db::rows(
        state,
        r#"select min(coalesce("showAt", "createdAt")) as "oldest" from "memory" where "deletedAt" is null"#,
        vec![],
    )
    .await?;
    Ok(rows.first().and_then(|row| day::instant(&row["oldest"])))
}

pub async fn delete(state: &AppState, id: &str) -> anyhow::Result<()> {
    db::execute(state, r#"delete from "memory" where "id" = $1::uuid"#, vec![id.to_owned()]).await?;
    Ok(())
}

/// `removeAssetIds`.
pub async fn remove_asset_ids(state: &AppState, id: &str, asset_ids: &[String]) -> anyhow::Result<()> {
    if asset_ids.is_empty() {
        return Ok(());
    }
    db::execute(
        state,
        r#"delete from "memory_asset" where "memoriesId" = $1::uuid and "assetId" = any($2::uuid[])"#,
        vec![id.to_owned(), uuid_array(asset_ids)],
    )
    .await?;
    Ok(())
}

/// `MemoryRepository.cleanup`: assets that left the timeline leave their memories, then unsaved
/// memories older than the retention go.
pub async fn cleanup(state: &AppState, retention_days: i64) -> anyhow::Result<()> {
    db::execute(
        state,
        r#"delete from "memory_asset" using "asset" where "memory_asset"."assetId" = "asset"."id" and "asset"."visibility" != 'timeline'"#,
        vec![],
    )
    .await?;
    if retention_days == 0 {
        return Ok(());
    }
    // luxon's `DateTime.now().minus({ days })` counts calendar days in the server's zone.
    let before = jiff::Zoned::now().checked_sub(jiff::Span::new().days(retention_days))?.timestamp();
    db::execute(
        state,
        r#"delete from "memory" where coalesce("showAt", "createdAt") < $1::timestamptz and "isSaved" = false"#,
        vec![js::iso(before)],
    )
    .await?;
    Ok(())
}

/// `getMemoryLocationClusters`: the owner's places in a window, busiest first.
pub async fn location_clusters(
    state: &AppState,
    owner: &str,
    after: Timestamp,
    before: Timestamp,
) -> anyhow::Result<Vec<Cluster>> {
    let rows = db::rows(
        state,
        &format!(
            r#"select "asset_exif"."country" as "country", "asset_exif"."city" as "city", count(*)::int as "assetCount", count(distinct (asset."localDateTime" at time zone 'UTC')::date)::int as "dayCount", min(asset."localDateTime") as "firstDate", max(asset."localDateTime") as "lastDate" from "asset" inner join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where "asset"."ownerId" = $1::uuid and "asset"."visibility" = 'timeline' and "asset"."deletedAt" is null and "asset"."localDateTime" >= $2::timestamptz and "asset"."localDateTime" <= $3::timestamptz and "asset_exif"."country" is not null and {PREVIEWABLE} group by "asset_exif"."country", "asset_exif"."city" order by "assetCount" desc"#
        ),
        vec![owner.to_owned(), js::iso(after), js::iso(before)],
    )
    .await?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            Some(Cluster {
                country: text(&row["country"]),
                city: text(&row["city"]),
                asset_count: int(&row["assetCount"]),
                day_count: int(&row["dayCount"]),
                first: day::instant(&row["firstDate"])?,
                last: day::instant(&row["lastDate"])?,
            })
        })
        .collect())
}

/// `getMemoryAssetsForLocation`.
pub async fn assets_for_location(
    state: &AppState,
    owner: &str,
    country: &str,
    city: Option<&str>,
    after: Timestamp,
    before: Timestamp,
) -> anyhow::Result<Vec<Asset>> {
    let mut params = vec![owner.to_owned(), js::iso(after), js::iso(before), country.to_owned()];
    let city = match city {
        Some(city) => {
            params.push(city.to_owned());
            r#""asset_exif"."city" = $5"#
        }
        None => r#""asset_exif"."city" is null"#,
    };
    let rows = db::rows(
        state,
        &format!(
            r#"select "asset"."id", "asset"."localDateTime" from "asset" inner join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where "asset"."ownerId" = $1::uuid and "asset"."visibility" = 'timeline' and "asset"."deletedAt" is null and "asset"."localDateTime" >= $2::timestamptz and "asset"."localDateTime" <= $3::timestamptz and "asset_exif"."country" = $4 and {city} and {PREVIEWABLE} order by "asset"."localDateTime" asc"#
        ),
        params,
    )
    .await?;
    Ok(rows.iter().filter_map(asset).collect())
}

/// `MemoryPeriodAsset`.
#[derive(Clone, Debug)]
pub struct PeriodAsset {
    pub id: String,
    pub local: Timestamp,
    pub year: i64,
    pub country: Option<String>,
    pub city: Option<String>,
    pub is_favorite: bool,
    pub duration: Option<i64>,
}

impl super::curation::Timed for PeriodAsset {
    fn id(&self) -> &str {
        &self.id
    }
    fn local(&self) -> Timestamp {
        self.local
    }
}

/// `MemoryPeriodOptions`.
pub struct Period<'a> {
    pub months: &'a [i64],
    pub day: Option<i64>,
    pub favorites_only: bool,
    pub videos_only: bool,
    pub taken_before: Timestamp,
}

fn months(months: &[i64]) -> String {
    months.iter().map(i64::to_string).collect::<Vec<_>>().join(", ")
}

/// `getMemoryAssetsForPeriod`: the owner's assets of these months in every year.
pub async fn assets_for_period(state: &AppState, owner: &str, period: Period<'_>) -> anyhow::Result<Vec<PeriodAsset>> {
    let mut filters = String::new();
    let mut params = vec![owner.to_owned(), js::iso(period.taken_before)];
    if let Some(day) = period.day {
        params.push(day.to_string());
        filters.push_str(r#" and extract(day from (asset."localDateTime" at time zone 'UTC'))::int = $3::int"#);
    }
    if period.favorites_only {
        filters.push_str(&format!(" and {}", favorites::exists_for("$1::uuid", r#""asset"."id""#)));
    }
    if period.videos_only {
        filters.push_str(r#" and "asset"."type" = 'VIDEO'"#);
    }
    let rows = db::rows(
        state,
        &format!(
            r#"select "asset"."id", "asset"."localDateTime", {favorite} as "isFavorite", "asset"."type", "asset"."duration", "asset_exif"."country" as "country", "asset_exif"."city" as "city", extract(year from (asset."localDateTime" at time zone 'UTC'))::int as "year" from "asset" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where "asset"."ownerId" = $1::uuid and "asset"."visibility" = 'timeline' and "asset"."deletedAt" is null and "asset"."localDateTime" <= $2::timestamptz and extract(month from (asset."localDateTime" at time zone 'UTC'))::int in ({}){filters} and {PREVIEWABLE} order by "asset"."localDateTime" asc"#,
            months(period.months),
            favorite = favorites::exists_for("$1::uuid", r#""asset"."id""#),
        ),
        params,
    )
    .await?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            Some(PeriodAsset {
                id: text(&row["id"])?,
                local: day::instant(&row["localDateTime"])?,
                year: int(&row["year"]),
                country: text(&row["country"]),
                city: text(&row["city"]),
                is_favorite: row["isFavorite"].as_bool() == Some(true),
                duration: row["duration"].as_i64(),
            })
        })
        .collect())
}

/// `getMemoryFacesForPeriod`: the named, visible people on the owner's assets of these months.
pub async fn faces_for_period(
    state: &AppState,
    owner: &str,
    months_of: &[i64],
    taken_before: Timestamp,
) -> anyhow::Result<Vec<Face>> {
    let rows = db::rows(
        state,
        &format!(
            r#"select "asset"."id" as "assetId", "asset"."localDateTime", "person"."personGroupId" as "personId", "person"."name" as "personName", extract(year from (asset."localDateTime" at time zone 'UTC'))::int as "year" from "asset" inner join "asset_face" on "asset_face"."assetId" = "asset"."id" inner join "person" on "person"."personGroupId" = "asset_face"."personGroupId" where "asset"."ownerId" = $1::uuid and "asset"."visibility" = 'timeline' and "asset"."deletedAt" is null and "asset"."localDateTime" <= $2::timestamptz and extract(month from (asset."localDateTime" at time zone 'UTC'))::int in ({}) and "asset_face"."deletedAt" is null and "asset_face"."isVisible" = true and "person"."ownerId" = $1::uuid and "person"."name" != '' and "person"."isHidden" = false and {PREVIEWABLE} order by "asset"."localDateTime" asc"#,
            months(months_of)
        ),
        vec![owner.to_owned(), js::iso(taken_before)],
    )
    .await?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            Some(Face {
                asset_id: text(&row["assetId"])?,
                person_id: text(&row["personId"])?,
                person_name: text(&row["personName"]).unwrap_or_default(),
                local: day::instant(&row["localDateTime"])?,
                year: int(&row["year"]),
            })
        })
        .collect())
}

/// `getMemoryPersonDailyCounts`: per person and utc day, how many assets show them.
pub async fn person_daily_counts(
    state: &AppState,
    owner: &str,
    people: &[String],
    taken_before: Timestamp,
) -> anyhow::Result<Vec<(String, DayCount)>> {
    let rows = db::rows(
        state,
        &format!(
            r#"select "asset_face"."personGroupId" as "personId", date_trunc('day', asset."localDateTime" at time zone 'UTC') as "day", count(distinct ("asset"."id")) as "count" from "asset" inner join "asset_face" on "asset_face"."assetId" = "asset"."id" where "asset"."ownerId" = $1::uuid and "asset"."visibility" = 'timeline' and "asset"."deletedAt" is null and "asset"."localDateTime" <= $2::timestamptz and "asset_face"."personGroupId" = any($3::uuid[]) and "asset_face"."deletedAt" is null and "asset_face"."isVisible" = true and {PREVIEWABLE} group by "asset_face"."personGroupId", "day" order by "asset_face"."personGroupId", "day" asc"#
        ),
        vec![owner.to_owned(), js::iso(taken_before), uuid_array(people)],
    )
    .await?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            Some((text(&row["personId"])?, DayCount { day: day::instant(&row["day"])?, count: int(&row["count"]) }))
        })
        .collect())
}

/// `getMemoryAssetsForPersonWindow`: a person's assets from the start of `from` to the end of `to`.
pub async fn assets_for_person_window(
    state: &AppState,
    owner: &str,
    person: &str,
    from: Timestamp,
    to: Timestamp,
) -> anyhow::Result<Vec<Asset>> {
    let to_exclusive = to + jiff::SignedDuration::from_hours(24);
    let rows = db::rows(
        state,
        &format!(
            r#"select distinct on ("asset"."id") "asset"."id", "asset"."localDateTime" from "asset" inner join "asset_face" on "asset_face"."assetId" = "asset"."id" where "asset"."ownerId" = $1::uuid and "asset_face"."personGroupId" = $2::uuid and "asset_face"."deletedAt" is null and "asset_face"."isVisible" = true and "asset"."visibility" = 'timeline' and "asset"."deletedAt" is null and "asset"."localDateTime" >= $3::timestamptz and "asset"."localDateTime" < $4::timestamptz and {PREVIEWABLE} order by "asset"."id", "asset"."localDateTime" asc"#
        ),
        vec![owner.to_owned(), person.to_owned(), js::iso(from), js::iso(to_exclusive)],
    )
    .await?;
    Ok(rows.iter().filter_map(asset).collect())
}

/// `getDormantPeople`: named people last seen before the cutoff, with enough assets ever.
pub async fn dormant_people(
    state: &AppState,
    owner: &str,
    last_seen_before: Timestamp,
    min_assets: i64,
    limit: i64,
) -> anyhow::Result<Vec<(String, String)>> {
    let rows = db::rows(
        state,
        &format!(
            r#"select "person"."personGroupId" as "id", "person"."name" from "person" inner join "asset_face" on "asset_face"."personGroupId" = "person"."personGroupId" inner join "asset" on "asset"."id" = "asset_face"."assetId" where "person"."ownerId" = $1::uuid and not exists (select from "person_pet" where "person_pet"."personGroupId" = "person"."personGroupId") and "person"."name" != '' and "person"."isHidden" = false and "asset_face"."deletedAt" is null and "asset_face"."isVisible" = true and "asset"."ownerId" = $1::uuid and "asset"."visibility" = 'timeline' and "asset"."deletedAt" is null and {PREVIEWABLE} group by "person"."personGroupId", "person"."name" having max("asset"."localDateTime") < $2::timestamptz and count(distinct ("asset"."id")) >= $3::int8 order by count(distinct ("asset"."id")) desc, "person"."personGroupId" asc limit $4::int8"#
        ),
        vec![owner.to_owned(), js::iso(last_seen_before), min_assets.to_string(), limit.to_string()],
    )
    .await?;
    Ok(rows.iter().filter_map(|row| Some((text(&row["id"])?, text(&row["name"]).unwrap_or_default()))).collect())
}

/// immich's `forBirthdayMemories`, with gallery's `type = 'person'` so pets stay out.
pub struct BirthdayPerson {
    pub id: String,
    pub name: String,
    pub birth: (i64, i64, i64),
}

pub async fn birthday_people(
    state: &AppState,
    owner: &str,
    year: i64,
    month: i64,
    day: i64,
    leap_day_observed: bool,
) -> anyhow::Result<Vec<BirthdayPerson>> {
    let born_on = r#"(date_part('month', person."birthDate")::int = $2::int and date_part('day', person."birthDate")::int = $3::int)"#;
    let born = if leap_day_observed {
        format!(
            r#"({born_on} or (date_part('month', person."birthDate")::int = 2 and date_part('day', person."birthDate")::int = 29))"#
        )
    } else {
        born_on.to_owned()
    };
    let rows = db::rows(
        state,
        &format!(
            r#"select "person"."personGroupId", "person"."name", date_part('year', person."birthDate")::int as "birthYear", date_part('month', person."birthDate")::int as "birthMonth", date_part('day', person."birthDate")::int as "birthDay" from "person" where "person"."ownerId" = $1::uuid and "person"."isHidden" = false and not exists (select from "person_pet" where "person_pet"."personGroupId" = "person"."personGroupId") and "person"."name" != '' and "person"."birthDate" is not null and {born} and date_part('year', person."birthDate")::int < $4::int"#
        ),
        vec![owner.to_owned(), month.to_string(), day.to_string(), year.to_string()],
    )
    .await?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            Some(BirthdayPerson {
                id: text(&row["personGroupId"])?,
                name: text(&row["name"]).unwrap_or_default(),
                birth: (int(&row["birthYear"]), int(&row["birthMonth"]), int(&row["birthDay"])),
            })
        })
        .collect())
}

/// immich's `personAssets`: the person's undeleted timeline assets that have a preview.
fn person_assets(person: &str) -> String {
    format!(
        r#"from "asset" where "asset"."ownerId" = $1::uuid and "asset"."visibility" = 'timeline' and "asset"."deletedAt" is null and exists (select from "asset_face" where "asset_face"."assetId" = "asset"."id" and "asset_face"."personGroupId" = {person}::uuid and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true) and exists (select from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" = 'preview')"#
    )
}

/// immich's `getPersonBirthdayYears`: the years with photos of the person on their birthday, from
/// the birth up to the birthday `until`, newest first.
pub async fn birthday_years(
    state: &AppState,
    owner: &str,
    person: &str,
    birth: (i64, i64, i64),
    until: (i64, i64, i64),
) -> anyhow::Result<Vec<i64>> {
    let rows = db::rows(
        state,
        &format!(
            r#"select distinct date_part('year', (asset."localDateTime" at time zone 'UTC')::date)::int as "year" {} and date_part('month', (asset."localDateTime" at time zone 'UTC')::date)::int = $3::int and date_part('day', (asset."localDateTime" at time zone 'UTC')::date)::int = $4::int and (asset."localDateTime" at time zone 'UTC')::date >= make_date($5::int, $3::int, $4::int) and (asset."localDateTime" at time zone 'UTC')::date < make_date($6::int, $7::int, $8::int) order by year desc"#,
            person_assets("$2")
        ),
        vec![
            owner.to_owned(),
            person.to_owned(),
            birth.1.to_string(),
            birth.2.to_string(),
            birth.0.to_string(),
            until.0.to_string(),
            until.1.to_string(),
            until.2.to_string(),
        ],
    )
    .await?;
    Ok(rows.iter().map(|row| int(&row["year"])).collect())
}

/// immich's `getPersonAssetsByDate`: up to `limit` photos of the person taken on a day, newest first.
pub async fn birthday_assets(
    state: &AppState,
    owner: &str,
    person: &str,
    date: (i64, i64, i64),
    limit: i64,
) -> anyhow::Result<Vec<String>> {
    let rows = db::rows(
        state,
        &format!(
            r#"select "asset"."id" {} and (asset."localDateTime" at time zone 'UTC')::date = make_date($3::int, $4::int, $5::int) order by "asset"."localDateTime" desc limit $6::int8"#,
            person_assets("$2")
        ),
        vec![
            owner.to_owned(),
            person.to_owned(),
            date.0.to_string(),
            date.1.to_string(),
            date.2.to_string(),
            limit.to_string(),
        ],
    )
    .await?;
    Ok(rows.iter().filter_map(|row| text(&row["id"])).collect())
}

/// `searchSmart` as the theme search adapter calls it: the owner's timeline photos closest to
/// the embedding, their file dates in the window.
pub async fn theme_search(
    state: &AppState,
    owner: &str,
    embedding: &str,
    after: Timestamp,
    before: Timestamp,
    max_distance: f64,
    size: usize,
) -> anyhow::Result<Vec<Asset>> {
    let mut connection = state.db();
    let probes = imora_core::db::vector::clip_probes(&mut connection).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let mut tx = connection.transaction().await?;
    let mut set = Sql::default();
    set.push(&format!("set local vchordrq.probes = {probes}"));
    set.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;

    let mut sql = Sql::default();
    let (before, after, owners) =
        (sql.param(js::iso(before)), sql.param(js::iso(after)), sql.param(uuid_array(&[owner.to_owned()])));
    let embedding = sql.param(embedding);
    let distance = if max_distance > 0.0 && max_distance < 2.0 {
        format!(" and (smart_search.embedding <=> {embedding}::vector) <= {}::float8", sql.param(max_distance))
    } else {
        String::new()
    };
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select "asset"."id", "asset"."localDateTime" from "asset" inner join "smart_search" on "asset"."id" = "smart_search"."assetId" where "asset"."visibility" = 'timeline' and "asset"."fileCreatedAt" <= {before}::timestamptz and "asset"."fileCreatedAt" >= {after}::timestamptz and "asset"."ownerId" = any({owners}::uuid[]) and "asset"."type" = 'IMAGE' and "asset"."deletedAt" is null{distance} order by smart_search.embedding <=> {embedding}::vector limit {} offset 0) as t"#,
        size + 1
    ));
    let rows = sql.try_text_rows(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    tx.commit().await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| row.into_iter().next().flatten())
        .filter_map(|text| serde_json::from_str::<Value>(&text).ok())
        .filter_map(|row| asset(&row))
        .take(size)
        .collect())
}
