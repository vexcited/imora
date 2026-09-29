//! gallery's `migration` queue: generated files and people portraits moved to the paths the
//! current folder layout gives them.

use std::path::Path;

use serde_json::{Value, json};

use super::{JobItem, db, worker::JobStatus};
use imora_core::{state::AppState, storage as storage_core};

/// `FileMigrationQueueAll`: empty folders go first when this is the only migration job left.
pub async fn queue_all(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    let counts = state.jobs.queue_handle("migration").await?.counts(&["active", "waiting"]).await?;
    let count = |kind: &str| counts.iter().find(|(k, _)| k == kind).map_or(0, |(_, n)| *n);
    if count("active") == 1 && count("waiting") == 0 {
        for folder in ["thumbs", "encoded-video"] {
            let path = state.config.media_location.join(folder);
            if path.exists() {
                storage_core::remove_empty_dirs(&path, false);
            }
        }
    }
    let assets = db::rows(&state, r#"select "id" from "asset" where "asset"."deletedAt" is null"#, vec![]).await?;
    for batch in assets.chunks(1000) {
        let jobs = batch.iter().map(|asset| JobItem::new("AssetFileMigration", json!({ "id": asset["id"] }))).collect();
        state.jobs.queue_all(jobs).await?;
    }
    let people = db::rows(&state, r#"select "person".* from "person""#, vec![]).await?;
    for batch in people.chunks(1000) {
        let jobs = batch
            .iter()
            .map(|person| {
                JobItem::new(
                    "PersonFileMigration",
                    json!({ "ownerId": person["ownerId"], "personGroupId": person["personGroupId"] }),
                )
            })
            .collect();
        state.jobs.queue_all(jobs).await?;
    }
    Ok(JobStatus::Success)
}

/// `AssetFileMigration`.
pub async fn asset(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    let id = data["id"].as_str().unwrap_or_default();
    let rows = db::rows(
        &state,
        r#"select "asset"."id", "asset"."ownerId", "asset"."originalPath", (select coalesce(json_agg(agg), '[]') from (select "asset_file"."id", "asset_file"."path", "asset_file"."type", "asset_file"."isEdited" from "asset_file" where "asset_file"."assetId" = "asset"."id") as agg) as "files" from "asset" where "asset"."id" = $1::uuid"#,
        vec![id.to_owned()],
    )
    .await?;
    let Some(asset) = rows.into_iter().next() else {
        return Ok(JobStatus::Failed);
    };
    let original = asset["originalPath"].as_str().unwrap_or_default();
    if original.is_empty() || !Path::new(original).is_absolute() {
        return Ok(JobStatus::Skipped);
    }
    let owner = asset["ownerId"].as_str().unwrap_or_default();
    let file = |kind: &str| {
        asset["files"]
            .as_array()
            .and_then(|files| files.iter().find(|f| f["type"] == kind && f["isEdited"] != true))
            .and_then(|f| f["path"].as_str())
            .filter(|p| !p.is_empty())
            .map(str::to_string)
    };
    for kind in ["fullsize", "preview", "thumbnail"] {
        let format = config.pointer(&format!("/image/{kind}/format")).and_then(Value::as_str).unwrap_or("jpeg");
        let new = storage_core::nested_path(&state, "thumbs", owner, &format!("{id}_{kind}.{format}"));
        if let Some(old) = file(kind) {
            storage_core::move_file(&state, id, None, kind, &old, &new.to_string_lossy(), None).await?;
        }
    }
    if let Some(old) = file("encoded_video") {
        let new = storage_core::nested_path(&state, "encoded-video", owner, &format!("{id}.mp4"));
        storage_core::move_file(&state, id, None, "encoded_video", &old, &new.to_string_lossy(), None).await?;
    }
    Ok(JobStatus::Success)
}

/// `PersonFileMigration`.
pub async fn person(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let owner = data["ownerId"].as_str().unwrap_or_default();
    let group = data["personGroupId"].as_str().unwrap_or_default();
    let rows = db::rows(
        &state,
        r#"select "person".* from "person" where "person"."personGroupId" = $1::uuid and "person"."ownerId" = $2::uuid"#,
        vec![group.to_owned(), owner.to_owned()],
    )
    .await?;
    let Some(person) = rows.into_iter().next() else {
        return Ok(JobStatus::Failed);
    };
    let thumbnail = person["thumbnailPath"].as_str().unwrap_or_default();
    if thumbnail.is_empty() || !Path::new(thumbnail).is_absolute() {
        return Ok(JobStatus::Skipped);
    }
    let new = storage_core::nested_path(&state, "thumbs", owner, &format!("{group}.jpeg"));
    storage_core::move_file(&state, group, Some(owner), "face", thumbnail, &new.to_string_lossy(), None).await?;
    Ok(JobStatus::Success)
}
