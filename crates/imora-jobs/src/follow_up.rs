//! follow ups that need more than queueing, from gallery's `JobService.onDone`.

use futures_util::future::BoxFuture;
use serde_json::Value;

use super::JobItem;
use imora_core::{db::raw::Sql, state::AppState};

/// `onDone`: the jobs a finished job hands over to.
pub fn on_done<'a>(state: &'a AppState, name: &'a str, data: &'a Value) -> BoxFuture<'a, anyhow::Result<()>> {
    Box::pin(async move {
        let id = data.get("id").cloned().unwrap_or(Value::Null);
        match name {
            "SidecarCheck" => state.jobs.queue(JobItem::new("AssetExtractMetadata", data.clone())).await?,
            "SidecarWrite" => {
                state
                    .jobs
                    .queue(JobItem::new(
                        "AssetExtractMetadata",
                        serde_json::json!({ "id": id, "source": "sidecar-write" }),
                    ))
                    .await?
            }
            "StorageTemplateMigrationSingle" => {
                let source = data.get("source").and_then(Value::as_str);
                if matches!(source, Some("upload" | "copy")) {
                    state.jobs.queue(JobItem::new("AssetGenerateThumbnails", data.clone())).await?;
                }
            }
            "PersonGenerateThumbnail" => {
                let owner = data.get("ownerId").and_then(Value::as_str).unwrap_or_default();
                let group = data.get("personGroupId").cloned().unwrap_or(Value::Null);
                state.socket.send("on_person_thumbnail", owner, vec![group]);
            }
            "AssetGenerateThumbnails" => {
                // `CleanupService.onJobSuccess`: every thumbnail run gives a new preview to score.
                state.jobs.queue(JobItem::new("AssetAnalyzeQuality", data.clone())).await?;
                after_thumbnails(state, data).await?
            }
            "AssetEditThumbnailGeneration" => after_edit(state, data).await?,
            "SmartSearch" => {
                if data.get("source").and_then(Value::as_str) == Some("upload") {
                    state.jobs.queue(JobItem::new("AssetDetectDuplicates", data.clone())).await?;
                }
                state.jobs.queue(JobItem::new("AssetClassify", serde_json::json!({ "id": id }))).await?;
            }
            _ => {}
        }
        // the fork's own `JobSuccess` listener, after the ones above.
        super::spatial::after(state, name, data).await?;
        Ok(())
    })
}

/// after the thumbnails of an upload (or a `notify` run): the processing jobs, then the upload events.
pub async fn after_thumbnails(state: &AppState, data: &Value) -> anyhow::Result<()> {
    let notify = data.get("notify").and_then(Value::as_bool) == Some(true);
    if !notify && data.get("source").and_then(Value::as_str) != Some("upload") {
        return Ok(());
    }
    let id = data.get("id").and_then(Value::as_str).unwrap_or_default();
    let mut sql = Sql::default();
    let param = sql.param(id);
    sql.push(&format!("select \"type\"::text from asset where id = {param}::uuid"));
    let Some(kind) = sql.text(&mut state.db()).await.map_err(|e| anyhow::anyhow!("{e:?}"))? else {
        tracing::warn!("Could not find asset {id} after generating thumbnails");
        return Ok(());
    };

    let mut jobs = vec![
        JobItem::new("SmartSearch", data.clone()),
        JobItem::new("AssetDetectFaces", data.clone()),
        JobItem::new("Ocr", data.clone()),
        JobItem::new("PetDetection", data.clone()),
    ];
    if kind == "VIDEO" {
        jobs.push(JobItem::new("AssetEncodeVideo", data.clone()));
    }
    state.jobs.queue_all(jobs).await?;
    upload_events(state, id).await
}

/// `on_upload_success` and `AssetUploadReadyV2`, left out for external library assets.
async fn upload_events(state: &AppState, id: &str) -> anyhow::Result<()> {
    let Ok(uuid) = id.parse() else {
        return Ok(());
    };
    let owner_sql = {
        let mut sql = Sql::default();
        let param = sql.param(id);
        sql.push(&format!(r#"select "ownerId"::text from asset where id = {param}::uuid"#));
        sql
    };
    let Some(owner) = owner_sql.text(&mut state.db()).await.map_err(|e| anyhow::anyhow!("{e:?}"))? else {
        return Ok(());
    };
    let owner_id = owner.parse()?;
    // sent to the owner only, so the owner's favorite is the recipient's.
    let Some(asset) = imora_assets::find_full(&mut state.db(), uuid, owner_id, Some(owner_id))
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?
    else {
        return Ok(());
    };
    let visible = matches!(asset["visibility"].as_str(), Some("timeline" | "archive"));
    if asset["isExternal"] == true || !visible {
        return Ok(());
    }
    let mapped = imora_core::asset_response::map_asset(&asset, &imora_core::asset_response::MapOptions::default());
    state.socket.send("on_upload_success", &owner, vec![mapped]);

    let exif = &asset["exifInfo"];
    if exif.is_object() {
        let base64 =
            |key: &str| imora_core::asset_response::hex_to_base64(&asset[key]).map_or(Value::Null, Value::from);
        let mut ready = serde_json::Map::new();
        for key in ["id", "ownerId", "originalFileName"] {
            ready.insert(key.into(), asset[key].clone());
        }
        ready.insert("thumbhash".into(), base64("thumbhash"));
        ready.insert("checksum".into(), base64("checksum"));
        for key in [
            "fileCreatedAt",
            "fileModifiedAt",
            "createdAt",
            "localDateTime",
            "duration",
            "type",
            "deletedAt",
            "isFavorite",
            "visibility",
            "livePhotoVideoId",
            "stackId",
            "libraryId",
            "width",
            "height",
            "isEdited",
        ] {
            ready.insert(key.into(), asset[key].clone());
        }
        if let Some(duration) = asset.get("projectedDuration") {
            ready.insert("duration".into(), duration.clone());
        }
        let date = |key: &str| {
            exif[key]
                .as_str()
                .and_then(|text| text.parse::<jiff::Timestamp>().ok())
                .map_or(Value::Null, |ts| Value::from(ts.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()))
        };
        let mut exif_out = serde_json::Map::new();
        for key in ["assetId", "description", "exifImageWidth", "exifImageHeight", "fileSizeInByte", "orientation"] {
            exif_out.insert(key.into(), exif[key].clone());
        }
        exif_out.insert("dateTimeOriginal".into(), date("dateTimeOriginal"));
        exif_out.insert("modifyDate".into(), date("modifyDate"));
        for key in [
            "timeZone",
            "latitude",
            "longitude",
            "projectionType",
            "city",
            "state",
            "country",
            "make",
            "model",
            "lensModel",
            "fNumber",
            "focalLength",
            "iso",
            "exposureTime",
            "profileDescription",
            "rating",
            "fps",
        ] {
            exif_out.insert(key.into(), exif[key].clone());
        }
        state.socket.send(
            "AssetUploadReadyV2",
            &owner,
            vec![serde_json::json!({ "asset": Value::Object(ready), "exif": Value::Object(exif_out) })],
        );
    }
    Ok(())
}

/// after `AssetEditThumbnailGeneration`: `AssetEditReadyV2` for the owner, with the asset and its edits.
pub async fn after_edit(state: &AppState, data: &Value) -> anyhow::Result<()> {
    let id = data.get("id").and_then(Value::as_str).unwrap_or_default();
    let iso = imora_core::db::raw::iso_sql;
    let rows = super::db::rows(
        state,
        &format!(
            r#"select "id", "ownerId", "originalFileName", encode("thumbhash", 'base64') as "thumbhash", encode("checksum", 'base64') as "checksum", {} as "fileCreatedAt", {} as "fileModifiedAt", {} as "createdAt", {} as "localDateTime", coalesce((select "asset_video_trim"."duration" from "asset_video_trim" where "asset_video_trim"."assetId" = "asset"."id"), "asset"."duration") as "duration", "type", {} as "deletedAt", "isFavorite", "visibility", "livePhotoVideoId", "stackId", "libraryId", "width", "height", "isEdited" from "asset" where "asset"."id" = $1::uuid limit 1"#,
            iso(r#""fileCreatedAt""#),
            iso(r#""fileModifiedAt""#),
            iso(r#""createdAt""#),
            iso(r#""localDateTime""#),
            iso(r#""deletedAt""#)
        ),
        vec![id.into()],
    )
    .await?;
    let Some(asset) = rows.into_iter().next() else {
        return Ok(());
    };
    let edits = super::db::rows(
        state,
        r#"select "asset_edit"."id", "asset_edit"."assetId", "asset_edit"."sequence", "asset_edit"."action", "asset_edit"."parameters" from "asset_edit" where "assetId" = $1::uuid order by "sequence" asc"#,
        vec![id.into()],
    )
    .await?;
    let owner = asset["ownerId"].as_str().unwrap_or_default().to_owned();
    state.socket.send("AssetEditReadyV2", &owner, vec![serde_json::json!({ "asset": asset, "edit": edits })]);
    Ok(())
}
