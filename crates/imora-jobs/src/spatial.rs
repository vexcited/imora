//! the fork's `SpatialSceneService`: a depth map per photo from the machine learning server, stored
//! beside the thumbnails with the metrics the viewer's offer is decided from.

use std::path::{Path, PathBuf};

use base64::Engine;
use serde_json::{Value, json};

use super::{JobItem, db, smart_search, worker::JobStatus};
use imora_core::state::AppState;
use imora_js as js;

/// `isSpatialSceneEnabled`.
pub fn enabled(config: &Value) -> bool {
    let flag = |p: &str| config.pointer(p).and_then(Value::as_bool) == Some(true);
    flag("/machineLearning/enabled") && flag("/machineLearning/spatialScene/enabled")
}

fn model(config: &Value) -> Option<&str> {
    config.pointer("/machineLearning/spatialScene/modelName").and_then(Value::as_str)
}

/// `depthMapPath` on disk, the only backend imora has.
pub fn depth_map_path(state: &AppState, id: &str, owner: &str) -> PathBuf {
    imora_core::storage::nested_path(state, "thumbs", owner, &format!("{id}_depth.png"))
}

/// `onJobSuccess`: an upload queues the first map, an edit a new one, as a crop or rotation changes
/// the geometry the map must line up with.
pub async fn after(state: &AppState, name: &str, data: &Value) -> anyhow::Result<()> {
    let uploaded = name == "AssetGenerateThumbnails"
        && (data.get("notify").and_then(Value::as_bool) == Some(true)
            || data.get("source").and_then(Value::as_str) == Some("upload"));
    if !uploaded && name != "AssetEditThumbnailGeneration" {
        return Ok(());
    }
    if enabled(&db::config(state).await?) {
        state
            .jobs
            .queue(JobItem::new("SpatialScene", json!({ "id": data.get("id").cloned().unwrap_or(Value::Null) })))
            .await?;
    }
    Ok(())
}

/// `onConfigUpdate`: a new model makes every stored map stale. turning the feature on does not
/// backfill on its own.
pub async fn model_switch(state: &AppState, new: &Value, old: &Value) -> anyhow::Result<()> {
    if !enabled(new) || model(old) == model(new) {
        return Ok(());
    }
    tracing::info!(
        "Spatial Scene model changed from {} to {}, reprocessing",
        model(old).unwrap_or_default(),
        model(new).unwrap_or_default()
    );
    state.jobs.queue(JobItem::new("SpatialSceneQueueAll", json!({ "force": true }))).await
}

/// `onAssetDelete`: the cascade already removed the row, so the file is found by its path.
pub async fn on_asset_delete(state: &AppState, id: &str, owner: &str) -> anyhow::Result<()> {
    let path = depth_map_path(state, id, owner);
    if tokio::fs::try_exists(&path).await.unwrap_or(false) {
        state.jobs.queue(JobItem::new("FileDelete", json!({ "files": [path.to_string_lossy()] }))).await?;
    }
    Ok(())
}

/// `SpatialSceneQueueAll`: photos without a depth map, or every photo with `force`.
pub async fn queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    if !enabled(&db::config(&state).await?) {
        return Ok(JobStatus::Skipped);
    }
    let force = data.get("force").and_then(Value::as_bool) == Some(true);
    let missing = if force {
        ""
    } else {
        r#"not exists (select "asset_spatial_scene"."assetId" from "asset_spatial_scene" where "asset_spatial_scene"."assetId" = "asset"."id") and "#
    };
    let sql = format!(
        r#"select "asset"."id" from "asset" where {missing}"asset"."type" = 'IMAGE' and "asset"."deletedAt" is null and "asset"."visibility" != 'hidden'"#
    );
    let rows = db::rows(&state, &sql, vec![]).await?;
    for batch in rows.chunks(1000) {
        let jobs = batch.iter().map(|row| JobItem::new("SpatialScene", json!({ "id": row["id"] }))).collect();
        state.jobs.queue_all(jobs).await?;
    }
    Ok(JobStatus::Success)
}

/// `SpatialScene`.
pub async fn process(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let id = data["id"].as_str().unwrap_or_default().to_string();
    let rows = db::rows(
        &state,
        r#"select "asset"."id", "asset"."ownerId", "asset"."type", "asset"."visibility", "asset"."originalPath", "asset_exif"."projectionType", (select "asset_file"."path" from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" = 'preview' and "asset_file"."isEdited" = "asset"."isEdited" limit 1) as "previewPath" from "asset" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where "asset"."id" = $1::uuid and "asset"."deletedAt" is null"#,
        vec![id.clone()],
    )
    .await?;
    // queued without reading the asset again, so one deleted since is skipped, not failed.
    let Some(asset) = rows.into_iter().next() else { return Ok(JobStatus::Skipped) };
    let original = asset["originalPath"].as_str().unwrap_or_default().to_lowercase();
    if asset["type"] != "IMAGE"
        || asset["visibility"] == "hidden"
        || asset["projectionType"] == "EQUIRECTANGULAR"
        || original.ends_with(".insp")
    {
        return Ok(JobStatus::Skipped);
    }
    let Some(preview) = asset["previewPath"].as_str().map(str::to_string) else { return Ok(JobStatus::Failed) };
    let model_name = model(&config).unwrap_or_default().to_string();
    let cpu = config.pointer("/machineLearning/spatialScene/cpu").and_then(Value::as_bool) == Some(true);
    let canvases = config.pointer("/machineLearning/spatialScene/canvases").and_then(Value::as_str).unwrap_or("all");

    let result: anyhow::Result<JobStatus> = async {
        let entries =
            json!({ "depth-estimation": { "depth": { "modelName": model_name, "options": { "cpu": cpu, "canvases": canvases } } } });
        let bytes = tokio::fs::read(Path::new(&preview)).await?;
        let response = state
            .machine_learning
            .predict(&smart_search::servers(&config), &entries, imora_core::ml::Payload::Image(bytes), None)
            .await?;
        let depth = &response["depth-estimation"];
        if !depth.is_object() {
            anyhow::bail!("Machine learning service returned no depth map; it may predate Spatial Scene");
        }

        // the request can outlast a model switch, whose forced run must not be overwritten.
        let current = db::config(&state).await?;
        if !enabled(&current) || model(&current) != Some(model_name.as_str()) {
            return Ok(JobStatus::Skipped);
        }

        let owner = asset["ownerId"].as_str().unwrap_or_default();
        let path = depth_map_path(&state, &id, owner);
        let png = base64::engine::general_purpose::STANDARD.decode(depth["depth"].as_str().unwrap_or_default())?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&path, png).await?;
        let number = |key: &str| js::number_to_string(depth[key].as_f64().unwrap_or(f64::NAN));
        db::execute(
            &state,
            r#"insert into "asset_spatial_scene" ("assetId", "path", "width", "height", "boundarySharpness", "edgeDensity", "foregroundRatio", "focus", "modelName") values ($1::uuid, $2, $3::int4, $4::int4, $5::float4, $6::float4, $7::float4, $8::float4, $9) on conflict ("assetId") do update set "path" = $2, "width" = $3::int4, "height" = $4::int4, "boundarySharpness" = $5::float4, "edgeDensity" = $6::float4, "foregroundRatio" = $7::float4, "focus" = $8::float4, "modelName" = $9, "createdAt" = now()"#,
            vec![
                id.clone(),
                path.to_string_lossy().into_owned(),
                number("width"),
                number("height"),
                number("boundarySharpness"),
                number("edgeDensity"),
                number("foregroundRatio"),
                number("focus"),
                model_name.clone(),
            ],
        )
        .await?;
        Ok(JobStatus::Success)
    }
    .await;
    match result {
        Ok(status) => Ok(status),
        Err(error) => {
            tracing::error!("Spatial Scene failed for asset {id}: {error}");
            Ok(JobStatus::Failed)
        }
    }
}
