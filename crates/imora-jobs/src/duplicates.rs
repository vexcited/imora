//! gallery's `DuplicateService` jobs: assets whose clip embeddings nearly match share a
//! `duplicateId`.

use serde_json::{Value, json};

use super::{JobItem, db, smart_search, worker::JobStatus};
use imora_core::{db::raw::Sql, state::AppState};
use imora_js as js;

/// `DatabaseLock.DuplicateDetection`, held by Immich 3.3 so several workers never group at once.
const LOCK: i64 = 1000;

/// `isDuplicateDetectionEnabled`.
fn enabled(config: &Value) -> bool {
    smart_search::enabled(config)
        && config.pointer("/machineLearning/duplicateDetection/enabled").and_then(Value::as_bool) == Some(true)
}

/// `AssetDetectDuplicatesQueueAll`.
pub async fn queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let force = data.get("force").and_then(Value::as_bool) == Some(true);
    let sql = if force {
        r#"select "asset"."id" from "asset" inner join "smart_search" on "asset"."id" = "smart_search"."assetId" where "asset"."deletedAt" is null and "asset"."visibility" in ('archive', 'timeline')"#
    } else {
        r#"select "asset"."id" from "asset" inner join "smart_search" on "asset"."id" = "smart_search"."assetId" inner join "asset_job_status" as "job_status" on "job_status"."assetId" = "asset"."id" where "asset"."deletedAt" is null and "asset"."visibility" in ('archive', 'timeline') and "job_status"."duplicatesDetectedAt" is null"#
    };
    let rows = db::rows(&state, sql, vec![]).await?;
    for batch in rows.chunks(1000) {
        let jobs = batch.iter().map(|row| JobItem::new("AssetDetectDuplicates", json!({ "id": row["id"] }))).collect();
        state.jobs.queue_all(jobs).await?;
    }
    Ok(JobStatus::Success)
}

/// `duplicateRepository.search`: the 64 nearest assets of the owner, within `maxDistance`.
async fn search(state: &AppState, asset: &Value, embedding: &str, max_distance: f64) -> anyhow::Result<Vec<Value>> {
    let probes = imora_core::db::vector::clip_probes(&mut state.db()).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let mut db = state.db();
    let mut tx = db.transaction().await?;
    let mut set = Sql::default();
    set.push(&format!("set local vchordrq.probes = {probes}"));
    set.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    let mut query = Sql::default();
    let (embedding, owner, kind, id, distance) = (
        query.param(embedding),
        query.param(format!("{{{}}}", asset["ownerId"].as_str().unwrap_or_default())),
        query.param(asset["type"].as_str().unwrap_or_default()),
        query.param(asset["id"].as_str().unwrap_or_default()),
        query.param(js::number_to_string(max_distance)),
    );
    query.push(&format!(
        r#"select coalesce(json_agg(t), '[]')::text from (with "cte" as (select "asset"."id" as "assetId", "asset"."duplicateId", smart_search.embedding <=> {embedding}::vector as "distance" from "asset" inner join "smart_search" on "asset"."id" = "smart_search"."assetId" where "asset"."visibility" in ('archive', 'timeline') and "asset"."ownerId" = any({owner}::uuid[]) and "asset"."deletedAt" is null and "asset"."type" = {kind} and "asset"."id" != {id}::uuid and "asset"."stackId" is null order by "distance" limit 64) select * from "cte" where "cte"."distance" <= {distance}::float8) t"#
    ));
    let rows = query.try_text_rows(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    tx.commit().await?;
    let text = rows.into_iter().next().and_then(|row| row.into_iter().next()).flatten();
    Ok(serde_json::from_str(text.as_deref().unwrap_or("[]"))?)
}

/// `AssetDetectDuplicates`.
pub async fn detect(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    db::with_lock(&state, LOCK, detect_locked(state.clone(), data)).await
}

async fn detect_locked(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let id = data["id"].as_str().unwrap_or_default();
    let rows = db::rows(
        &state,
        r#"select "id", "type", "ownerId", "duplicateId", "stackId", "visibility", "smart_search"."embedding"::text as "embedding" from "asset" left join "smart_search" on "asset"."id" = "smart_search"."assetId" where "asset"."id" = $1::uuid limit 1"#,
        vec![id.to_owned()],
    )
    .await?;
    let Some(asset) = rows.into_iter().next() else {
        tracing::error!("Asset {id} not found");
        return Ok(JobStatus::Failed);
    };
    if !asset["stackId"].is_null() {
        tracing::debug!("Asset {id} is part of a stack, skipping");
        return Ok(JobStatus::Skipped);
    }
    match asset["visibility"].as_str() {
        Some("hidden") | Some("locked") => return Ok(JobStatus::Skipped),
        _ => {}
    }
    let Some(embedding) = asset["embedding"].as_str().filter(|e| !e.is_empty()) else {
        tracing::debug!("Asset {id} is missing embedding");
        return Ok(JobStatus::Failed);
    };
    let max_distance =
        config.pointer("/machineLearning/duplicateDetection/maxDistance").and_then(Value::as_f64).unwrap_or(0.01);
    let duplicates = search(&state, &asset, embedding, max_distance).await?;

    let mut ids = vec![id.to_owned()];
    if !duplicates.is_empty() {
        ids = merge(&state, &asset, &duplicates).await?;
    } else if !asset["duplicateId"].is_null() {
        db::execute(
            &state,
            r#"update "asset" set "id" = $1::uuid, "duplicateId" = null where "id" = $2::uuid"#,
            vec![id.to_owned(), id.to_owned()],
        )
        .await?;
    }

    let now = js::iso(jiff::Timestamp::now());
    let mut sql = Sql::default();
    let values: Vec<String> = ids
        .iter()
        .map(|asset| {
            let (asset, at) = (sql.param(asset), sql.param(&now));
            format!("({asset}::uuid, {at}::timestamptz)")
        })
        .collect();
    sql.push(&format!(
        r#"insert into "asset_job_status" ("assetId", "duplicatesDetectedAt") values {} on conflict ("assetId") do update set "duplicatesDetectedAt" = "excluded"."duplicatesDetectedAt""#,
        values.join(", ")
    ));
    sql.try_execute(&mut state.db()).await.map_err(|e| anyhow::anyhow!(e))?;
    Ok(JobStatus::Success)
}

/// `updateDuplicates`: every group found collapses into the asset's own, or the first found, or a
/// new one.
async fn merge(state: &AppState, asset: &Value, duplicates: &[Value]) -> anyhow::Result<Vec<String>> {
    let mut groups: Vec<String> = Vec::new();
    for duplicate in duplicates {
        if let Some(group) = duplicate["duplicateId"].as_str()
            && !groups.iter().any(|g| g == group)
        {
            groups.push(group.to_string());
        }
    }
    let target = match asset["duplicateId"].as_str() {
        Some(own) => own.to_string(),
        None if !groups.is_empty() => groups.remove(0),
        None => uuid::Uuid::new_v4().to_string(),
    };
    let mut ids: Vec<String> = duplicates
        .iter()
        .filter(|d| d["duplicateId"].as_str() != Some(target.as_str()))
        .filter_map(|d| d["assetId"].as_str().map(str::to_string))
        .collect();
    ids.push(asset["id"].as_str().unwrap_or_default().to_string());
    db::execute(
        state,
        r#"update "asset" set "duplicateId" = $1::uuid where ("duplicateId" = any($2::uuid[]) or "id" = any($3::uuid[]))"#,
        vec![target, format!("{{{}}}", groups.join(",")), format!("{{{}}}", ids.join(","))],
    )
    .await?;
    Ok(ids)
}
