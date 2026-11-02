//! gallery's `IntegrityService` and `IntegrityRepository`: files in the media folders no row knows,
//! rows whose file is gone, and originals whose checksum no longer matches, kept as reports an admin
//! reviews, downloads or deletes.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tokio::io::AsyncReadExt;
use unicode_normalization::UnicodeNormalization;

use imora_core::{
    db::raw::iso_sql,
    error::{ApiError, ApiResult},
    http::validate::{Dto, Validator},
    jobs::{JobItem, db, worker::JobStatus},
    state::AppState,
};
use imora_js as js;

pub const TYPES: [&str; 3] = ["untracked_file", "missing_file", "checksum_mismatch"];

// `JOBS_LIBRARY_PAGINATION_SIZE`.
const BATCH: usize = 10_000;

// `DatabaseLock.IntegrityCheck`.
const LOCK: i64 = 67;

fn failure(error: anyhow::Error) -> ApiError {
    ApiError::internal(error)
}

/// `IntegrityGetReportDto`.
pub struct GetReport {
    kind: String,
    cursor: Option<String>,
    limit: i64,
}

impl Dto for GetReport {
    fn validate(v: &mut Validator) -> Self {
        let kind = v.enum_value("type", &TYPES);
        let cursor = v.optional_string("cursor");
        let limit = v.optional_coerced_positive_int("limit").unwrap_or(500);
        Self { kind, cursor, limit }
    }
}

/// `IntegrityReportTypeParamDto`.
pub struct ReportType {
    pub kind: String,
}

impl Dto for ReportType {
    fn validate(v: &mut Validator) -> Self {
        Self { kind: v.enum_value("type", &TYPES) }
    }
}

/// `UUIDv7ParamDto`.
pub struct ReportId {
    pub id: uuid::Uuid,
}

impl Dto for ReportId {
    fn validate(v: &mut Validator) -> Self {
        Self { id: v.uuid_v7("id") }
    }
}

/// `getIntegrityReportSummary`: a count per type, zero for types without reports.
pub async fn summary(state: &AppState) -> ApiResult<Value> {
    let rows = db::rows(state, r#"select "type", count(*) as "count" from "integrity_report" group by "type""#, vec![])
        .await
        .map_err(failure)?;
    let mut summary = serde_json::Map::new();
    for kind in TYPES {
        let count = rows.iter().find(|row| row["type"] == kind).map_or(json!(0), |row| row["count"].clone());
        summary.insert(kind.into(), count);
    }
    Ok(Value::Object(summary))
}

/// `getIntegrityReport`: newest first by id, one extra row tells whether there is a next page.
pub async fn report(state: &AppState, dto: GetReport) -> ApiResult<Value> {
    let mut params = vec![dto.kind];
    let cursor = match dto.cursor {
        Some(cursor) => {
            params.push(cursor);
            r#" and "id" <= $2::uuid"#
        }
        None => "",
    };
    let query = format!(
        r#"select "id", "type", "path", "assetId", "fileAssetId", {created} as "createdAt" from "integrity_report"
           where "type" = $1{cursor} order by "id" desc limit {limit}"#,
        created = iso_sql(r#""createdAt""#),
        limit = dto.limit + 1,
    );
    let mut items = db::rows(state, &query, params).await.map_err(failure)?;
    let limit = usize::try_from(dto.limit).unwrap_or(usize::MAX);
    let next = items.get(limit).map(|row| row["id"].clone());
    items.truncate(limit);
    let mut body = json!({ "items": items });
    if let Some(next) = next {
        body["nextCursor"] = next;
    }
    Ok(body)
}

/// `getById`, kysely's `executeTakeFirstOrThrow` when the report is gone.
pub async fn get(state: &AppState, id: uuid::Uuid) -> ApiResult<Value> {
    let rows = db::rows(
        state,
        r#"select "integrity_report".* from "integrity_report" where "id" = $1::uuid"#,
        vec![id.to_string()],
    )
    .await
    .map_err(failure)?;
    rows.into_iter().next().ok_or_else(|| ApiError::internal("no result"))
}

/// `getTrackedPaths`: which of `paths` an asset, asset file, person thumbnail or depth map references.
async fn tracked_paths(state: &AppState, paths: &[String]) -> anyhow::Result<Vec<String>> {
    let rows = db::rows(
        state,
        r#"select "asset"."originalPath" as "path" from "asset" where "asset"."originalPath" = any($1::text[])
           union select "asset_file"."path" as "path" from "asset_file" where "asset_file"."path" = any($1::text[])
           union select "person"."thumbnailPath" as "path" from "person" where "person"."thumbnailPath" = any($1::text[])
           union select "asset_spatial_scene"."path" as "path" from "asset_spatial_scene" where "asset_spatial_scene"."path" = any($1::text[])"#,
        vec![text_array(paths)],
    )
    .await?;
    Ok(rows.iter().filter_map(|row| row["path"].as_str().map(str::to_string)).collect())
}

/// a postgres text array literal.
fn text_array(values: &[String]) -> String {
    let items: Vec<String> =
        values.iter().map(|value| format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))).collect();
    format!("{{{}}}", items.join(","))
}

fn uuid_array(values: &[String]) -> String {
    format!("{{{}}}", values.join(","))
}

async fn delete_by_ids(state: &AppState, ids: &[String]) -> anyhow::Result<()> {
    if !ids.is_empty() {
        db::execute(state, r#"delete from "integrity_report" where "id" = any($1::uuid[])"#, vec![uuid_array(ids)])
            .await?;
    }
    Ok(())
}

/// `create`: inserted, or the asset and file references refreshed when the path is reported already.
async fn create(state: &AppState, reports: &[Value]) -> anyhow::Result<()> {
    if reports.is_empty() {
        return Ok(());
    }
    db::execute(
        state,
        r#"insert into "integrity_report" ("type", "path", "assetId", "fileAssetId")
           select "type", "path", "assetId", "fileAssetId" from json_to_recordset($1::json)
             as x("type" text, "path" text, "assetId" uuid, "fileAssetId" uuid)
           on conflict ("path", "type") do update set "assetId" = "excluded"."assetId", "fileAssetId" = "excluded"."fileAssetId""#,
        vec![Value::from(reports.to_vec()).to_string()],
    )
    .await?;
    Ok(())
}

/// trashes assets like `updateAll` with `AssetTrashAll`, which tells `user` about them.
async fn trash_assets(state: &AppState, ids: &[String], user: &str) -> anyhow::Result<()> {
    db::execute(
        state,
        r#"update "asset" set "deletedAt" = $1::timestamptz, "status" = 'trashed' where "id" = any($2::uuid[])"#,
        vec![js::iso(jiff::Timestamp::now()), uuid_array(ids)],
    )
    .await?;
    let assets = Value::from(ids.iter().map(|id| Value::from(id.as_str())).collect::<Vec<_>>());
    state.socket.send("on_asset_trash", user, vec![assets]);
    let trashed: Vec<uuid::Uuid> = ids.iter().filter_map(|id| id.parse().ok()).collect();
    imora_core::stacks::promote_trashed_covers(&mut state.db(), &trashed).await.map_err(|e| anyhow::anyhow!("{e:?}"))
}

/// `deleteIntegrityReport`: an asset goes to the trash, an asset file row goes, an untracked file is
/// removed from disk unless something tracks it by now.
pub async fn delete(state: &AppState, user: uuid::Uuid, id: uuid::Uuid) -> ApiResult<()> {
    let report = get(state, id).await?;
    let path = report["path"].as_str().unwrap_or_default().to_string();
    let run = async {
        if let Some(asset) = report["assetId"].as_str() {
            trash_assets(state, &[asset.to_string()], &user.to_string()).await?;
            delete_by_ids(state, &[id.to_string()]).await?;
        } else if let Some(file) = report["fileAssetId"].as_str() {
            db::execute(
                state,
                r#"delete from "asset_file" where "id" = any($1::uuid[])"#,
                vec![uuid_array(&[file.to_string()])],
            )
            .await?;
        } else {
            if tracked_paths(state, std::slice::from_ref(&path)).await?.is_empty() {
                unlink(&path).await?;
            }
            delete_by_ids(state, &[id.to_string()]).await?;
        }
        anyhow::Ok(())
    };
    run.await.map_err(failure)
}

/// `getIntegrityReportCsv`: every report of a type, newest first, the path quoted.
pub async fn csv(state: &AppState, kind: &str) -> ApiResult<String> {
    let rows = db::rows(
        state,
        r#"select "id", "type", "path", "assetId", "fileAssetId" from "integrity_report" where "type" = $1 order by "createdAt" desc"#,
        vec![kind.to_string()],
    )
    .await
    .map_err(failure)?;
    let field = |row: &Value, key: &str| match &row[key] {
        Value::String(text) => text.clone(),
        _ => "null".into(),
    };
    let mut out = String::from("id,type,assetId,fileAssetId,path\n");
    for row in &rows {
        out.push_str(&format!(
            "{},{},{},{},\"{}\"\n",
            field(row, "id"),
            field(row, "type"),
            field(row, "assetId"),
            field(row, "fileAssetId"),
            field(row, "path").replace('"', "\"\"")
        ));
    }
    Ok(out)
}

/// `streamIntegrityReportsWithAssetChecksum`: checksum reports carry the original's checksum.
async fn reports_with_checksum(state: &AppState, kind: &str) -> anyhow::Result<Vec<Value>> {
    let query = if kind == "checksum_mismatch" {
        r#"select "integrity_report"."id" as "reportId", "integrity_report"."path", encode("asset"."checksum", 'hex') as "checksum"
           from "integrity_report" left join "asset" on "integrity_report"."path" = "asset"."originalPath"
           where "integrity_report"."type" = $1"#
    } else {
        r#"select "integrity_report"."id" as "reportId", "integrity_report"."path" from "integrity_report"
           where "integrity_report"."type" = $1"#
    };
    db::rows(state, query, vec![kind.to_string()]).await
}

async fn queue_refresh(state: &AppState, kind: &str, job: &'static str) -> anyhow::Result<()> {
    tracing::info!("Checking for out of date {} reports...", kind.replace('_', " "));
    let reports = reports_with_checksum(state, kind).await?;
    let mut total = 0;
    for batch in reports.chunks(BATCH) {
        state.jobs.queue(JobItem::new(job, json!({ "items": batch }))).await?;
        total += batch.len();
        tracing::info!("Queued report check of {} report(s) ({total} so far)", batch.len());
    }
    Ok(())
}

/// `mimeTypes.getSupportedFileExtensions`: the image and video extensions, not sidecars.
fn is_supported(name: &str) -> bool {
    let lower = name.to_lowercase();
    imora_media::supported_extensions().any(|extension| lower.ends_with(extension))
}

/// `walk`: fast-glob's `<folder>/**/*{extensions}` without dot files or dot folders, symbolic links
/// left out.
fn walk(folder: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            walk(&path, out);
        } else if kind.is_file() && is_supported(&name) {
            out.push(path.to_string_lossy().to_string());
        }
    }
}

async fn walk_all(folders: Vec<PathBuf>) -> Vec<String> {
    tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        for folder in &folders {
            walk(folder, &mut out);
        }
        out
    })
    .await
    .unwrap_or_default()
}

/// `IntegrityUntrackedFilesQueueAll`.
pub async fn untracked_queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    queue_refresh(&state, "untracked_file", "IntegrityUntrackedRefresh").await?;
    if data["refreshOnly"].as_bool() == Some(true) {
        tracing::info!("Refresh complete.");
        return Ok(JobStatus::Success);
    }

    tracing::info!("Scanning for untracked files...");
    let media = &state.config.media_location;
    let assets = walk_all(["encoded-video", "library", "upload"].iter().map(|f| media.join(f)).collect()).await;
    let files = walk_all(vec![media.join("thumbs")]).await;
    let mut total = 0;
    for (kind, paths) in [("asset", assets), ("asset_file", files)] {
        for batch in paths.chunks(BATCH) {
            state.jobs.queue(JobItem::new("IntegrityUntrackedFiles", json!({ "type": kind, "paths": batch }))).await?;
            total += batch.len();
            tracing::info!("Queued untracked check of {} file(s) ({total} so far)", batch.len());
        }
    }
    Ok(JobStatus::Success)
}

fn nfc(path: &str) -> String {
    path.nfc().collect()
}

/// `IntegrityUntrackedFiles`: the paths no asset, asset file or person thumbnail references, whatever
/// unicode normalization the rows and the disk use.
pub async fn untracked(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let paths: Vec<String> = serde_json::from_value(data["paths"].clone()).unwrap_or_default();
    tracing::info!("Processing batch of {} files to check if they are untracked.", paths.len());
    let mut lookup: Vec<String> = Vec::new();
    let mut forms = HashSet::new();
    for path in &paths {
        for form in [path.clone(), nfc(path), path.nfd().collect()] {
            if forms.insert(form.clone()) {
                lookup.push(form);
            }
        }
    }
    let array = text_array(&lookup);
    let mut tracked = HashSet::new();
    if data["type"] == "asset" {
        let rows = db::rows(
            &state,
            r#"select "asset"."originalPath", "asset_file"."path" as "encodedVideoPath" from "asset"
               left join "asset_file" on "asset"."id" = "asset_file"."assetId" and "asset_file"."type" = 'encoded_video'
               where ("originalPath" = any($1::text[]) or "asset_file"."path" = any($1::text[]))"#,
            vec![array.clone()],
        )
        .await?;
        for row in &rows {
            tracked.extend(row["originalPath"].as_str().map(nfc));
            tracked.extend(row["encodedVideoPath"].as_str().map(nfc));
        }
    } else {
        let rows =
            db::rows(&state, r#"select "path" from "asset_file" where "path" = any($1::text[])"#, vec![array.clone()])
                .await?;
        tracked.extend(rows.iter().filter_map(|r| r["path"].as_str().map(nfc)));
    }
    let people = db::rows(
        &state,
        r#"select "person"."thumbnailPath" as "path" from "person" where "person"."thumbnailPath" = any($1::text[])"#,
        vec![array.clone()],
    )
    .await?;
    tracked.extend(people.iter().filter_map(|r| r["path"].as_str().map(nfc)));
    let depth_maps =
        db::rows(&state, r#"select "path" from "asset_spatial_scene" where "path" = any($1::text[])"#, vec![array])
            .await?;
    tracked.extend(depth_maps.iter().filter_map(|r| r["path"].as_str().map(nfc)));

    let mut seen = HashSet::new();
    let untracked: Vec<Value> = paths
        .iter()
        .filter(|path| seen.insert(path.as_str()) && !tracked.contains(&nfc(path)))
        .map(|path| json!({ "type": "untracked_file", "path": path, "assetId": null, "fileAssetId": null }))
        .collect();
    create(&state, &untracked).await?;
    tracing::info!("Processed {} and found {} untracked file(s).", paths.len(), untracked.len());
    Ok(JobStatus::Success)
}

/// `StorageRepository.unlink`: a file already gone is only logged.
async fn unlink(path: &str) -> std::io::Result<()> {
    match tokio::fs::remove_file(path).await {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            tracing::warn!("File {path} does not exist.");
            Ok(())
        }
        other => other,
    }
}

async fn exists(path: &str) -> bool {
    tokio::fs::metadata(path).await.is_ok()
}

/// `IntegrityUntrackedRefresh`: a report goes when its file is tracked by now or gone from disk.
pub async fn untracked_refresh(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let items = data["items"].as_array().cloned().unwrap_or_default();
    tracing::info!("Processing batch of {} reports to check if they are out of date.", items.len());
    let paths: Vec<String> = items.iter().filter_map(|i| i["path"].as_str().map(str::to_string)).collect();
    let tracked = if items.is_empty() { vec![] } else { tracked_paths(&state, &paths).await? };
    let mut stale = Vec::new();
    for item in &items {
        let path = item["path"].as_str().unwrap_or_default();
        if tracked.iter().any(|t| t == path) || !exists(path).await {
            stale.extend(item["reportId"].as_str().map(str::to_string));
        }
    }
    delete_by_ids(&state, &stale).await?;
    tracing::info!("Processed {} paths and found {} report(s) out of date.", items.len(), stale.len());
    Ok(JobStatus::Success)
}

/// `IntegrityMissingFilesQueueAll`: every original and asset file, with its missing file report.
pub async fn missing_queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    if data["refreshOnly"].as_bool() == Some(true) {
        queue_refresh(&state, "missing_file", "IntegrityMissingFilesRefresh").await?;
        tracing::info!("Refresh complete.");
        return Ok(JobStatus::Success);
    }
    tracing::info!("Scanning for missing files...");
    let paths = db::rows(
        &state,
        r#"select "allPaths"."path" as "path", "allPaths"."assetId", "allPaths"."fileAssetId", "integrity_report"."id" as "reportId"
           from (select "asset"."originalPath" as "path", "asset"."id" as "assetId", null::uuid as "fileAssetId" from "asset" where "asset"."deletedAt" is null
                 union all select "path", null::uuid as "assetId", "asset_file"."id" as "fileAssetId" from "asset_file") as "allPaths"
           left join "integrity_report" on "integrity_report"."type" = 'missing_file'
             and ("integrity_report"."assetId" = "allPaths"."assetId" or "integrity_report"."fileAssetId" = "allPaths"."fileAssetId")"#,
        vec![],
    )
    .await?;
    let mut total = 0;
    for batch in paths.chunks(BATCH) {
        state.jobs.queue(JobItem::new("IntegrityMissingFiles", json!({ "items": batch }))).await?;
        total += batch.len();
        tracing::info!("Queued missing check of {} file(s) ({total} so far)", batch.len());
    }
    Ok(JobStatus::Success)
}

/// `IntegrityMissingFiles`: a file back on disk clears its report, a gone one gets reported.
pub async fn missing(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let items = data["items"].as_array().cloned().unwrap_or_default();
    tracing::info!("Processing batch of {} files to check if they are missing.", items.len());
    let mut present = Vec::new();
    for item in &items {
        present.push(exists(item["path"].as_str().unwrap_or_default()).await);
    }
    let outdated: Vec<String> = items
        .iter()
        .zip(&present)
        .filter(|(_, here)| **here)
        .filter_map(|(item, _)| item["reportId"].as_str().map(str::to_string))
        .collect();
    delete_by_ids(&state, &outdated).await?;
    let missing: Vec<Value> = items
        .iter()
        .zip(&present)
        .filter(|(_, here)| !**here)
        .map(|(item, _)| {
            json!({ "type": "missing_file", "path": item["path"], "assetId": item["assetId"], "fileAssetId": item["fileAssetId"] })
        })
        .collect();
    create(&state, &missing).await?;
    tracing::info!("Processed {} and found {} missing file(s).", items.len(), missing.len());
    Ok(JobStatus::Success)
}

/// `IntegrityMissingFilesRefresh`: a report goes when its file is back.
pub async fn missing_refresh(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let items = data["items"].as_array().cloned().unwrap_or_default();
    tracing::info!("Processing batch of {} reports to check if they are out of date.", items.len());
    let mut stale = Vec::new();
    for item in &items {
        if exists(item["path"].as_str().unwrap_or_default()).await {
            stale.extend(item["reportId"].as_str().map(str::to_string));
        }
    }
    delete_by_ids(&state, &stale).await?;
    tracing::info!("Processed {} paths and found {} report(s) out of date.", items.len(), stale.len());
    Ok(JobStatus::Success)
}

/// the sha1 of a file, `None` when it is not there.
async fn sha1_of(path: &str) -> std::io::Result<Option<[u8; 20]>> {
    let mut file = match tokio::fs::File::open(path).await {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut hash = Sha1::new();
    let mut buffer = vec![0; 1 << 16];
    loop {
        let read = file.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    Ok(Some(hash.finalize().into()))
}

/// `IntegrityChecksumFiles`: originals hashed oldest first, until the time or share limit, then a
/// checkpoint so the next run carries on.
pub async fn checksum(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    if data["refreshOnly"].as_bool() == Some(true) {
        queue_refresh(&state, "checksum_mismatch", "IntegrityChecksumFilesRefresh").await?;
        tracing::info!("Refresh complete.");
        return Ok(JobStatus::Success);
    }
    let config = db::config(&state).await?;
    let limits = &config["integrityChecks"]["checksumFiles"];
    let time_limit = limits["timeLimit"].as_f64().unwrap_or(3_600_000.0);
    let share = limits["percentageLimit"].as_f64().unwrap_or(1.0);
    tracing::info!(
        "Checking file checksums... (will run for up to {:.2} hours or until {:.2}% of assets are processed)",
        time_limit / 3_600_000.0,
        share * 100.0
    );

    let count = db::rows(&state, r#"select count(*) as "count" from "asset""#, vec![]).await?;
    let count = count.first().and_then(|row| row["count"].as_f64()).unwrap_or(0.0);
    let checkpoint = db::rows(
        &state,
        r#"select "value" from "system_metadata" where "key" = 'integrity-checksum-checkpoint'"#,
        vec![],
    )
    .await?;
    let start = checkpoint.first().and_then(|row| row["value"]["date"].as_str()).map(str::to_string);
    tracing::info!("Processing assets from {}", start.as_deref().unwrap_or("beginning"));

    let (filter, params) = match &start {
        Some(start) => (r#" and "asset"."createdAt" >= $1::timestamptz"#, vec![start.clone()]),
        None => ("", vec![]),
    };
    let assets = db::rows(
        &state,
        &format!(
            r#"select "asset"."originalPath", encode("asset"."checksum", 'hex') as "checksum", {created} as "createdAt",
                 "asset"."id" as "assetId", "integrity_report"."id" as "reportId"
               from "asset" left join "integrity_report" on "integrity_report"."assetId" = "asset"."id" and "integrity_report"."type" = 'checksum_mismatch'
               where "asset"."deletedAt" is null and "asset"."isExternal" = false{filter} order by "asset"."createdAt" asc"#,
            created = iso_sql(r#""asset"."createdAt""#)
        ),
        params,
    )
    .await?;

    let started = std::time::Instant::now();
    let mut processed = 0.0;
    let mut last: Option<String> = None;
    for asset in &assets {
        let path = asset["originalPath"].as_str().unwrap_or_default();
        let report = asset["reportId"].as_str().map(str::to_string);
        match sha1_of(path).await {
            Ok(None) => delete_by_ids(&state, &report.into_iter().collect::<Vec<_>>()).await?,
            Ok(Some(hash)) if Some(const_hex::encode(hash).as_str()) == asset["checksum"].as_str() => {
                delete_by_ids(&state, &report.into_iter().collect::<Vec<_>>()).await?
            }
            outcome => {
                let reason = match outcome {
                    Err(error) => error.to_string(),
                    _ => "File failed checksum".into(),
                };
                tracing::warn!("Failed to process a file: Error: {reason}");
                let row = json!({ "type": "checksum_mismatch", "path": path, "assetId": asset["assetId"], "fileAssetId": null });
                create(&state, &[row]).await?;
            }
        }
        processed += 1.0;
        if (processed as u64).is_multiple_of(100) {
            tracing::info!("Processed {processed} files so far... ({:.2}% of all assets)", processed / count * 100.0);
        }
        if started.elapsed().as_secs_f64() * 1000.0 > time_limit || processed > count * share {
            tracing::info!("Reached stop criteria.");
            last = asset["createdAt"].as_str().map(str::to_string);
            break;
        }
    }

    let value = match &last {
        Some(date) => json!({ "date": date }),
        None => json!({}),
    };
    db::execute(
        &state,
        r#"insert into "system_metadata" ("key", "value") values ('integrity-checksum-checkpoint', $1::jsonb)
           on conflict ("key") do update set "value" = $1::jsonb"#,
        vec![value.to_string()],
    )
    .await?;
    match last {
        Some(date) => tracing::info!("Finished checksum job, will continue from {date}."),
        None => tracing::info!("Finished checksum job, covered all assets."),
    }
    Ok(JobStatus::Success)
}

/// `IntegrityChecksumFilesRefresh`: a report goes when its file is gone, matches again, or has no
/// checksum to compare with.
pub async fn checksum_refresh(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let items = data["items"].as_array().cloned().unwrap_or_default();
    tracing::info!("Processing batch of {} reports to check if they are out of date.", items.len());
    let mut stale = Vec::new();
    for item in &items {
        let Some(expected) = item["checksum"].as_str() else {
            stale.extend(item["reportId"].as_str().map(str::to_string));
            continue;
        };
        let matches = match sha1_of(item["path"].as_str().unwrap_or_default()).await {
            Ok(None) => true,
            Ok(Some(hash)) => const_hex::encode(hash) == expected.to_lowercase(),
            // gallery compares whatever it hashed before the read failed, nothing when it could not open.
            Err(_) => const_hex::decode(expected).is_ok_and(|bytes| bytes == Sha1::new().finalize().as_slice()),
        };
        if matches {
            stale.extend(item["reportId"].as_str().map(str::to_string));
        }
    }
    delete_by_ids(&state, &stale).await?;
    tracing::info!("Processed {} paths and found {} report(s) out of date.", items.len(), stale.len());
    Ok(JobStatus::Success)
}

/// `IntegrityDeleteReportType`: the reports of a type, or of every type, queued for deletion by
/// what they point at.
pub async fn delete_type(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let kind = data["type"].as_str();
    tracing::info!("Deleting all entries for {} integrity report", kind.unwrap_or("all types of"));
    let properties: &[Option<&str>] = match kind {
        Some("checksum_mismatch") => &[Some("assetId")],
        Some("missing_file") => &[Some("assetId"), Some("fileAssetId")],
        Some("untracked_file") => &[None],
        _ => &[None, Some("assetId"), Some("fileAssetId")],
    };
    for property in properties {
        let mut wheres = vec![];
        let mut params = vec![];
        if let Some(kind) = kind {
            params.push(kind.to_string());
            wheres.push(r#""type" = $1"#.to_string());
        }
        match property {
            None => wheres.push(r#""assetId" is null and "fileAssetId" is null"#.into()),
            Some(column) => wheres.push(format!(r#""{column}" is not null"#)),
        }
        let reports = db::rows(
            &state,
            &format!(
                r#"select "id", "path", "assetId", "fileAssetId" from "integrity_report" where {}"#,
                wheres.join(" and ")
            ),
            params,
        )
        .await?;
        for batch in reports.chunks(BATCH) {
            state.jobs.queue(JobItem::new("IntegrityDeleteReports", json!({ "reports": batch }))).await?;
            tracing::info!("Queued {} reports to delete.", batch.len());
        }
    }
    Ok(JobStatus::Success)
}

/// `IntegrityDeleteReports`: assets to the trash, asset file rows deleted, untracked files removed.
pub async fn delete_reports(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let reports = data["reports"].as_array().cloned().unwrap_or_default();
    let string = |value: &Value, key: &str| value[key].as_str().map(str::to_string);
    let by_asset: Vec<&Value> = reports.iter().filter(|r| r["assetId"].is_string()).collect();
    let by_file: Vec<&Value> = reports.iter().filter(|r| r["fileAssetId"].is_string()).collect();
    let by_path: Vec<&Value> =
        reports.iter().filter(|r| !r["assetId"].is_string() && !r["fileAssetId"].is_string()).collect();

    if !by_asset.is_empty() {
        let ids: Vec<String> = by_asset.iter().filter_map(|r| string(r, "assetId")).collect();
        // gallery tells nobody, its event carries an empty user.
        trash_assets(&state, &ids, "").await?;
        delete_by_ids(&state, &by_asset.iter().filter_map(|r| string(r, "id")).collect::<Vec<_>>()).await?;
    }
    if !by_file.is_empty() {
        let ids: Vec<String> = by_file.iter().filter_map(|r| string(r, "fileAssetId")).collect();
        db::execute(&state, r#"delete from "asset_file" where "id" = any($1::uuid[])"#, vec![uuid_array(&ids)]).await?;
    }
    if !by_path.is_empty() {
        let paths: Vec<String> = by_path.iter().filter_map(|r| string(r, "path")).collect();
        let tracked = tracked_paths(&state, &paths).await?;
        for path in paths.iter().filter(|path| !tracked.contains(path)) {
            let _ = tokio::fs::remove_file(path).await;
        }
        delete_by_ids(&state, &by_path.iter().filter_map(|r| string(r, "id")).collect::<Vec<_>>()).await?;
    }
    tracing::info!("Deleted {} reports.", reports.len());
    Ok(JobStatus::Success)
}

/// the jobs each integrity cron queues when it ticks.
fn cron_jobs(config: &Value, time: &jiff::Zoned) -> Vec<JobItem> {
    let checks = &config["integrityChecks"];
    let mut jobs = Vec::new();
    for (key, job, data) in [
        ("untrackedFiles", "IntegrityUntrackedFilesQueueAll", json!({})),
        ("missingFiles", "IntegrityMissingFilesQueueAll", json!({})),
        ("checksumFiles", "IntegrityChecksumFiles", json!({})),
    ] {
        let check = &checks[key];
        let fires = check["enabled"].as_bool() == Some(true)
            && check["cronExpression"]
                .as_str()
                .and_then(|expression| imora_core::system_config::cron::parse(expression).ok())
                .is_some_and(|schedule| schedule.fires_in_minute(time));
        if fires {
            jobs.push(JobItem::new(job, data));
        }
    }
    jobs
}

/// gallery's integrity crons, created by the microservices worker that holds lock 67: each minute
/// the enabled checks whose expression matches are queued, the config read afresh like its
/// `ConfigUpdate` reschedule. imora takes the lock for the tick, so a gallery holding it keeps them.
pub fn start(state: AppState) {
    if !state.jobs.microservices() {
        return;
    }
    tokio::spawn(async move {
        loop {
            let now = jiff::Zoned::now();
            let wait = 60.0 - f64::from(now.second()) - f64::from(now.subsec_nanosecond()) / 1e9;
            tokio::time::sleep(std::time::Duration::from_secs_f64(wait.max(0.001))).await;

            let now = jiff::Zoned::now();
            let Ok(config) = db::config(&state).await else { continue };
            let jobs = cron_jobs(&config, &now);
            if jobs.is_empty() {
                continue;
            }
            if let Err(error) = queue_locked(&state, jobs).await {
                tracing::error!("queueing the integrity checks: {error}");
            }
        }
    });
}

async fn queue_locked(state: &AppState, jobs: Vec<JobItem>) -> anyhow::Result<()> {
    let mut db = state.db();
    let mut tx = db.transaction().await?;
    let mut sql = imora_core::db::raw::Sql::default();
    sql.push(&format!("select pg_try_advisory_xact_lock({LOCK})::text"));
    let locked = sql.text(&mut tx).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    if locked.as_deref() != Some("true") {
        return Ok(());
    }
    for job in jobs {
        state.jobs.queue(job).await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn walks_without_following_symbolic_links() {
        use std::os::unix::fs::symlink;

        let root = std::env::temp_dir().join(format!("imora-integrity-walk-{}", std::process::id()));
        let (photos, outside) = (root.join("photos"), root.join("outside"));
        for dir in [photos.join("subfolder"), outside.join("album")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        for file in [photos.join("image.jpg"), photos.join("subfolder/image.jpg"), outside.join("album/image.jpg")] {
            std::fs::write(file, b"").unwrap();
        }
        symlink(outside.join("album/image.jpg"), photos.join("file-link.jpg")).unwrap();
        symlink(outside.join("album"), photos.join("directory-link")).unwrap();
        symlink(photos.join("subfolder"), photos.join("internal-directory-link")).unwrap();
        symlink(outside.join("missing.jpg"), photos.join("broken-link.jpg")).unwrap();

        let mut found = Vec::new();
        walk(&photos, &mut found);
        found.sort();
        std::fs::remove_dir_all(&root).unwrap();
        let expected = [photos.join("image.jpg"), photos.join("subfolder/image.jpg")];
        assert_eq!(found, expected.map(|path| path.to_string_lossy().into_owned()));
    }

    #[test]
    fn quotes_text_arrays() {
        assert_eq!(text_array(&["/a b".into(), "x\"y".into()]), r#"{"/a b","x\"y"}"#);
    }

    /// the answers of zod 4.4.3 for `z.coerce.number().int().positive().default(500).optional()`.
    #[test]
    fn coerces_the_report_limit_like_zod() {
        let parse = |limit: Option<Value>| {
            let mut query = serde_json::Map::from_iter([("type".to_string(), json!("missing_file"))]);
            query.extend(limit.map(|limit| ("limit".to_string(), limit)));
            match imora_core::http::validate::parse_query::<GetReport>(&query) {
                Ok(dto) => json!(dto.limit),
                Err(error) => error.errors.unwrap(),
            }
        };
        assert_eq!(parse(None), json!(500));
        for (limit, expected) in [("10", 10), ("1e3", 1000), ("0x10", 16), (" 5 ", 5)] {
            assert_eq!(parse(Some(json!(limit))), json!(expected), "{limit}");
        }
        assert_eq!(parse(Some(json!(["3"]))), json!(3));

        let positive = r#"[{"origin":"number","code":"too_small","minimum":0,"inclusive":false,"path":["limit"],"message":"Too small: expected number to be >0"}]"#;
        let int = r#"[{"expected":"int","format":"safeint","code":"invalid_type","path":["limit"],"message":"Invalid input: expected int, received number"}]"#;
        let nan = r#"[{"expected":"number","code":"invalid_type","received":"NaN","path":["limit"],"message":"Invalid input: expected number, received NaN"}]"#;
        for (limit, expected) in [
            (json!("0"), positive),
            (json!("-1"), positive),
            (json!(""), positive),
            (json!("1.5"), int),
            (json!("-0.5"), int),
            (json!("abc"), nan),
            (json!(["1", "2"]), nan),
            (
                json!("Infinity"),
                r#"[{"expected":"number","code":"invalid_type","received":"Infinity","path":["limit"],"message":"Invalid input: expected number, received number"}]"#,
            ),
            (
                json!("9007199254740993"),
                r#"[{"code":"too_big","maximum":9007199254740991,"note":"Integers must be within the safe integer range.","origin":"int","inclusive":true,"path":["limit"],"message":"Too big: expected int to be <=9007199254740991"}]"#,
            ),
            (
                json!("-9007199254740993"),
                r#"[{"code":"too_small","minimum":-9007199254740991,"note":"Integers must be within the safe integer range.","origin":"int","inclusive":true,"path":["limit"],"message":"Too small: expected int to be >=-9007199254740991"},{"origin":"number","code":"too_small","minimum":0,"inclusive":false,"path":["limit"],"message":"Too small: expected number to be >0"}]"#,
            ),
        ] {
            assert_eq!(parse(Some(limit.clone())).to_string(), expected, "{limit}");
        }
    }

    #[test]
    fn follows_the_configured_crons() {
        let config = json!({ "integrityChecks": {
            "untrackedFiles": { "enabled": true, "cronExpression": "0 03 * * *" },
            "missingFiles": { "enabled": false, "cronExpression": "0 03 * * *" },
            "checksumFiles": { "enabled": true, "cronExpression": "30 4 * * *" }}});
        let at = |text: &str| format!("{text}[UTC]").parse::<jiff::Zoned>().unwrap();
        let names = |time: &str| cron_jobs(&config, &at(time)).iter().map(|j| j.name).collect::<Vec<_>>();
        assert_eq!(names("2026-09-28T03:00:00"), ["IntegrityUntrackedFilesQueueAll"]);
        assert_eq!(names("2026-09-28T04:30:00"), ["IntegrityChecksumFiles"]);
        assert!(names("2026-09-28T05:00:00").is_empty());
    }
}
