//! gallery's `TrashService.handleEmptyTrash` and `AssetService.handleAssetDeletionCheck` and
//! `handleAssetDeletion`: marked assets are queued for deletion, then each row and its files go.

use serde_json::{Value, json};

use super::{JobItem, db, worker::JobStatus};
use imora_core::state::AppState;
use imora_js as js;

// `JOBS_ASSET_PAGINATION_SIZE`.
const BATCH: usize = 1000;

async fn queue_deletions(state: &AppState, rows: &[Value], on_disk: impl Fn(&Value) -> bool) -> anyhow::Result<()> {
    for batch in rows.chunks(BATCH) {
        let jobs = batch
            .iter()
            .map(|row| JobItem::new("AssetDelete", json!({ "id": row["id"], "deleteOnDisk": on_disk(row) })))
            .collect();
        state.jobs.queue_all(jobs).await?;
    }
    Ok(())
}

/// `AssetEmptyTrash`: every asset marked deleted gets its `AssetDelete`.
pub async fn empty(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    let rows = db::rows(&state, r#"select "id" from "asset" where "status" = 'deleted'"#, vec![]).await?;
    queue_deletions(&state, &rows, |_| true).await?;
    tracing::info!("Queued {} asset(s) for deletion from the trash", rows.len());
    Ok(JobStatus::Success)
}

/// `AssetDeleteCheck`: the nightly sweep of assets trashed longer than the trash keeps them, right
/// away when the trash is off.
pub async fn check(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    let days = if config["trash"]["enabled"].as_bool() == Some(true) {
        config["trash"]["days"].as_i64().unwrap_or(0)
    } else {
        0
    };
    // luxon's `DateTime.now().minus({ days })` counts calendar days in the server's zone.
    let before = jiff::Zoned::now().checked_sub(jiff::Span::new().days(days))?.timestamp();
    let rows = db::rows(
        &state,
        r#"select "id", "isOffline" from "asset" where "asset"."deletedAt" <= $1::timestamptz"#,
        vec![js::iso(before)],
    )
    .await?;
    queue_deletions(&state, &rows, |row| row["isOffline"].as_bool() != Some(true)).await?;
    if !rows.is_empty() {
        tracing::info!("Automatically queued {} expired trash asset(s) for deletion", rows.len());
    }
    Ok(JobStatus::Success)
}

const FOR_DELETION: &str = r#"select "asset"."id", "asset"."visibility", "asset"."libraryId", "asset"."ownerId", "asset"."livePhotoVideoId", "asset"."originalPath", "asset"."isOffline", to_json("asset_exif") as "exifInfo", (select coalesce(json_agg(agg), '[]') from (select "asset_file"."id", "asset_file"."path", "asset_file"."type", "asset_file"."isEdited" from "asset_file" where "asset_file"."assetId" = "asset"."id") as agg) as "files", to_json("stack_result") as "stack" from "asset" left join "asset_exif" on "asset"."id" = "asset_exif"."assetId" left join lateral (select "stack"."id", "stack"."primaryAssetId", (select coalesce(json_agg(agg), '[]') from (select "stack_asset"."id" from "asset" as "stack_asset" where "stack_asset"."stackId" = "stack"."id" and "stack_asset"."id" != "stack"."primaryAssetId" and "stack_asset"."visibility" = 'timeline' and "stack_asset"."status" != 'deleted') as agg) as "assets" from "stack" where "stack"."id" = "asset"."stackId") as "stack_result" on true where "asset"."id" = $1::uuid"#;

/// `getAssetFile(files, type, { isEdited })`.
fn file<'a>(files: &'a [Value], kind: &str, edited: bool) -> Option<&'a str> {
    files
        .iter()
        .find(|f| f["type"] == kind && f["isEdited"].as_bool().unwrap_or(false) == edited)
        .and_then(|f| f["path"].as_str())
}

fn is_deadlock(error: &anyhow::Error) -> bool {
    error.to_string().contains("deadlock detected")
}

/// `AssetDelete`: dissolves or re-heads its stack, removes the row, gives back the owner's usage, and
/// queues the motion part and the files.
pub async fn delete(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let id = data["id"].as_str().unwrap_or_default().to_string();
    let on_disk = data["deleteOnDisk"].as_bool() == Some(true);
    let Some(asset) = db::rows(&state, FOR_DELETION, vec![id.clone()]).await?.into_iter().next() else {
        return Ok(JobStatus::Failed);
    };

    if let Some(stack) = asset["stack"].as_object() {
        let stack_id = stack["id"].as_str().unwrap_or_default().to_string();
        let primary = stack["primaryAssetId"].as_str().unwrap_or_default();
        let remaining: Vec<&str> = stack["assets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a["id"].as_str())
            .filter(|a| *a != id)
            .collect();
        let count = remaining.len() + usize::from(primary != id);
        if count < 2 {
            db::execute(&state, r#"delete from "stack" where "id" = $1::uuid"#, vec![stack_id]).await?;
        } else if primary == id {
            db::execute(
                &state,
                r#"update "stack" set "id" = $1::uuid, "primaryAssetId" = $2::uuid where "id" = $3::uuid"#,
                vec![stack_id.clone(), remaining[0].to_string(), stack_id],
            )
            .await?;
        }
    }

    // gallery recounts shared space people touched by the delete, imora has no shared spaces.
    let spaces = db::rows(
        &state,
        r#"select distinct "shared_space_person"."spaceId", "shared_space_person_face"."personId" from "shared_space_person_face" inner join "asset_face" on "asset_face"."id" = "shared_space_person_face"."assetFaceId" inner join "shared_space_person" on "shared_space_person"."id" = "shared_space_person_face"."personId" where "asset_face"."assetId" = $1::uuid"#,
        vec![id.clone()],
    )
    .await?;
    if !spaces.is_empty() {
        tracing::warn!("asset {id} had shared space people, imora does not recount shared spaces");
    }

    // the cascade into faces can deadlock against concurrent recounts: `retryOnDeadlock` tries five
    // times with a jittered backoff, then gallery requeues the deletion.
    let mut attempt = 1;
    loop {
        match db::execute(&state, r#"delete from "asset" where "id" = $1::uuid"#, vec![id.clone()]).await {
            Ok(_) => break,
            Err(error) if is_deadlock(&error) && attempt < 5 => {
                let jitter = rand::random::<f64>() * 50.0;
                tokio::time::sleep(std::time::Duration::from_millis((50.0 * attempt as f64 + jitter) as u64)).await;
                attempt += 1;
            }
            Err(error) if is_deadlock(&error) => {
                tracing::warn!("Re-queueing deletion of asset {id}: still deadlocking after repeated retries");
                state.jobs.queue(JobItem::new("AssetDelete", json!({ "id": id, "deleteOnDisk": on_disk }))).await?;
                return Ok(JobStatus::Skipped);
            }
            Err(error) => return Err(error),
        }
    }

    let owner = asset["ownerId"].as_str().unwrap_or_default().to_string();
    if asset["libraryId"].is_null() {
        let size = asset["exifInfo"]["fileSizeInByte"].as_i64().unwrap_or(0);
        db::execute(
            &state,
            r#"update "user" set "quotaUsageInBytes" = "quotaUsageInBytes" + $1::int8, "updatedAt" = now() where "id" = $2::uuid and "user"."deletedAt" is null"#,
            vec![(-size).to_string(), owner.clone()],
        )
        .await?;
    }

    // `AssetDelete` listeners: the owner's clients drop it and its move history goes.
    state.socket.send("on_asset_delete", &owner, vec![Value::from(id.clone())]);
    db::execute(
        &state,
        r#"delete from "move_history" where "move_history"."pathType" = 'original' and "entityId" = $1::uuid"#,
        vec![id.clone()],
    )
    .await?;
    super::spatial::on_asset_delete(&state, &id, &owner).await?;

    if let Some(motion) = asset["livePhotoVideoId"].as_str() {
        let used = db::rows(
            &state,
            r#"select count(*)::int as "count" from "asset" where "livePhotoVideoId" = $1::uuid"#,
            vec![motion.to_string()],
        )
        .await?;
        if used.first().and_then(|r| r["count"].as_i64()) == Some(0) {
            state.jobs.queue(JobItem::new("AssetDelete", json!({ "id": motion, "deleteOnDisk": on_disk }))).await?;
        }
    }

    let files: Vec<Value> = asset["files"].as_array().cloned().unwrap_or_default();
    let mut paths: Vec<Option<&str>> = vec![
        file(&files, "thumbnail", false),
        file(&files, "preview", false),
        file(&files, "fullsize", false),
        file(&files, "fullsize", true),
        file(&files, "preview", true),
        file(&files, "thumbnail", true),
        file(&files, "encoded_video", false),
    ];
    if on_disk && asset["isOffline"].as_bool() != Some(true) {
        paths.push(file(&files, "sidecar", false));
        paths.push(asset["originalPath"].as_str());
    }
    let paths: Vec<&str> = paths.into_iter().flatten().filter(|p| !p.is_empty()).collect();
    state.jobs.queue(JobItem::new("FileDelete", json!({ "files": paths }))).await?;
    Ok(JobStatus::Success)
}
