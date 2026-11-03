//! gallery's face detection and person cleanup jobs: faces found in previews, matched to the ones
//! already known, and people without faces removed.

use std::path::Path;

use serde_json::{Value, json};

use super::{JobItem, db, smart_search, worker::JobStatus};
use imora_core::{db::raw::Sql, state::AppState};
use imora_js as js;

/// `isFacialRecognitionEnabled`.
pub fn enabled(config: &Value) -> bool {
    let flag = |p: &str| config.pointer(p).and_then(Value::as_bool) == Some(true);
    flag("/machineLearning/enabled") && flag("/machineLearning/facialRecognition/enabled")
}

/// a face counts as a pet's when it has a pet embedding or belongs to a pet person.
pub const IS_PET: &str = r#"(exists (select 1 as "one" from "pet_search" where "pet_search"."faceId" = "asset_face"."id") or exists (select 1 as "one" from "person" inner join "person_pet" on "person_pet"."personGroupId" = "person"."personGroupId" where "person"."personGroupId" = "asset_face"."personGroupId"))"#;

/// `vacuum(...tables)`: analyzed, then reindexed concurrently, failures logged.
async fn vacuum(state: &AppState, tables: &[&str]) {
    for table in tables {
        if let Err(error) = db::execute(state, &format!("VACUUM ANALYZE {table}"), vec![]).await {
            tracing::warn!("Failed to vacuum {table}: {error}");
            tracing::warn!("If using Docker, consider increasing shm_size for the database.");
        }
        if let Err(error) = db::execute(state, &format!("REINDEX TABLE CONCURRENTLY {table}"), vec![]).await {
            tracing::warn!("reindexing {table}: {error}");
        }
    }
}

/// `removeAllPersonGroups`: the people deleted, their portraits handed to `FileDelete`.
pub async fn remove_person_groups(state: &AppState, groups: &[String], owner: Option<&str>) -> anyhow::Result<()> {
    if groups.is_empty() {
        return Ok(());
    }
    // `delete ... returning` only runs at the top level.
    let mut returning = Sql::default();
    let owner_clause = owner.map(|o| format!(r#""ownerId" = {}::uuid and "#, returning.param(o))).unwrap_or_default();
    let ids: Vec<String> = groups.iter().map(|g| format!("{}::uuid", returning.param(g))).collect();
    returning.push(&format!(
        r#"with "returned" as (delete from "person" where {owner_clause}"person"."personGroupId" in ({}) returning "personGroupId", "ownerId", "thumbnailPath") select coalesce(json_agg("returned"), '[]')::text from "returned""#,
        ids.join(", ")
    ));
    let rows = returning.try_text_rows(&mut state.db()).await.map_err(|e| anyhow::anyhow!(e))?;
    let text = rows.into_iter().next().and_then(|r| r.into_iter().next()).flatten();
    let people: Vec<Value> = serde_json::from_str(text.as_deref().unwrap_or("[]"))?;
    let files: Vec<Value> = people.iter().map(|p| p["thumbnailPath"].clone()).collect();
    state.jobs.queue(JobItem::new("FileDelete", json!({ "files": files }))).await?;
    delete_empty_groups(state).await?;
    tracing::debug!("Deleted {} people", groups.len());
    Ok(())
}

async fn delete_empty_groups(state: &AppState) -> anyhow::Result<()> {
    db::execute(
        state,
        r#"delete from "person_group" where not exists (select "person"."personGroupId" from "person" where "person"."personGroupId" = "person_group"."id")"#,
        vec![],
    )
    .await?;
    Ok(())
}

/// `PersonCleanup`: people without visible faces go, then empty groups and orphaned cluster groups.
pub async fn person_cleanup(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    cleanup(&state).await?;
    Ok(JobStatus::Success)
}

pub async fn cleanup(state: &AppState) -> anyhow::Result<()> {
    let people = db::rows(
        state,
        r#"select "person".* from "person" left join "asset_face" on "asset_face"."personGroupId" = "person"."personGroupId" and "asset_face"."deletedAt" is null and ("asset_face"."isVisible" is null or "asset_face"."isVisible" = true) group by "person"."ownerId", "person"."personGroupId" having count("asset_face"."assetId") = 0"#,
        vec![],
    )
    .await?;
    let groups: Vec<String> = people.iter().filter_map(|p| p["personGroupId"].as_str().map(str::to_string)).collect();
    remove_person_groups(state, &groups, None).await?;
    delete_empty_groups(state).await?;
    db::execute(
        state,
        r#"delete from "cluster_group" where not exists (select "user"."id" from "user" where "user"."clusterGroupId" = "cluster_group"."id")"#,
        vec![],
    )
    .await?;
    if !people.is_empty() {
        state.jobs.queue(JobItem::new("SharedSpacePersonMetadataBackfill", json!({}))).await?;
    }
    Ok(())
}

/// `cleanup` for a cluster member's forced recognition: only the members' people without visible
/// faces and the cluster's empty groups.
pub async fn cleanup_cluster(state: &AppState, cluster: &str) -> anyhow::Result<()> {
    let people = db::returning(
        state,
        r#"delete from "person" where "person"."ownerId" in (select "user"."id" from "user" where "user"."clusterGroupId" = $1::uuid) and not exists (select "asset_face"."id" from "asset_face" where "asset_face"."personGroupId" = "person"."personGroupId" and "asset_face"."deletedAt" is null and ("asset_face"."isVisible" is null or "asset_face"."isVisible" = true)) returning "personGroupId", "ownerId", "thumbnailPath""#,
        vec![cluster.to_owned()],
    )
    .await?;
    let files: Vec<Value> = people.iter().map(|p| p["thumbnailPath"].clone()).collect();
    state.jobs.queue(JobItem::new("FileDelete", json!({ "files": files }))).await?;
    db::execute(
        state,
        r#"delete from "person_group" where "person_group"."clusterGroupId" = $1::uuid and not exists (select "person"."personGroupId" from "person" where "person"."personGroupId" = "person_group"."id")"#,
        vec![cluster.to_owned()],
    )
    .await?;
    if !people.is_empty() {
        state.jobs.queue(JobItem::new("SharedSpacePersonMetadataBackfill", json!({}))).await?;
    }
    Ok(())
}

/// `AssetDetectFacesQueueAll`.
pub async fn detect_queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let force = data.get("force").and_then(Value::as_bool);
    if force == Some(true) {
        db::execute(
            &state,
            &format!(
                r#"delete from "asset_face" where "asset_face"."sourceType" = 'machine-learning' and not {IS_PET}"#
            ),
            vec![],
        )
        .await?;
        cleanup(&state).await?;
        db::execute(&state, r#"delete from "shared_space_person" where "id" not in (select "personId" from "shared_space_person_face")"#, vec![]).await?;
        vacuum(&state, &["asset_face", "person", "face_search"]).await;
    }
    let pending = if force == Some(true) { "" } else { r#" and "job_status"."facesRecognizedAt" is null"# };
    let rows = db::rows(
        &state,
        &format!(
            r#"select "asset"."id" from "asset" inner join "asset_job_status" as "job_status" on "assetId" = "asset"."id" where "asset"."visibility" != 'hidden' and "asset"."deletedAt" is null and exists (select from "asset_file" where "assetId" = "asset"."id" and "asset_file"."type" = 'preview'){pending} order by "asset"."fileCreatedAt" desc"#
        ),
        vec![],
    )
    .await?;
    for batch in rows.chunks(1000) {
        let jobs = batch
            .iter()
            .map(|row| {
                let data = if force == Some(true) {
                    json!({ "id": row["id"], "force": true })
                } else {
                    json!({ "id": row["id"] })
                };
                JobItem::new("AssetDetectFaces", data)
            })
            .collect();
        state.jobs.queue_all(jobs).await?;
    }
    if force.is_none() {
        state.jobs.queue(JobItem::new("PersonCleanup", json!({}))).await?;
    }
    Ok(JobStatus::Success)
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or(f64::NAN)
}

/// intersection over union of a stored face and a detected box.
fn iou(face: &Value, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    let (fx1, fy1, fx2, fy2) = (
        number(&face["boundingBoxX1"]),
        number(&face["boundingBoxY1"]),
        number(&face["boundingBoxX2"]),
        number(&face["boundingBoxY2"]),
    );
    let ix1 = fx1.max(x1);
    let iy1 = fy1.max(y1);
    let ix2 = fx2.min(x2);
    let iy2 = fy2.min(y2);
    let intersection = (ix2 - ix1).max(0.0) * (iy2 - iy1).max(0.0);
    let area1 = (fx2 - fx1) * (fy2 - fy1);
    let area2 = (x2 - x1) * (y2 - y1);
    intersection / (area1 + area2 - intersection)
}

/// `AssetDetectFaces`.
pub async fn detect(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let id = data["id"].as_str().unwrap_or_default();
    let force = data.get("force").and_then(Value::as_bool) == Some(true);
    let rows = db::rows(
        &state,
        &format!(
            r#"select "asset"."id", "asset"."visibility", (select coalesce(json_agg(agg), '[]') from (select "asset_face".*, {IS_PET} as "isPet" from "asset_face" where "asset_face"."assetId" = "asset"."id") as agg) as "faces", (select to_json(obj) from (select "asset_file"."id", "asset_file"."path", "asset_file"."type", "asset_file"."isEdited" from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" = 'preview' and "asset_file"."isEdited" = false limit 1) as obj) as "previewFile" from "asset" inner join "asset_exif" on "asset"."id" = "asset_exif"."assetId" where "asset"."id" = $1::uuid"#
        ),
        vec![id.to_owned()],
    )
    .await?;
    let Some(asset) = rows.into_iter().next() else { return Ok(JobStatus::Failed) };
    let Some(preview) = asset["previewFile"]["path"].as_str() else { return Ok(JobStatus::Failed) };
    if asset["visibility"] == "hidden" {
        return Ok(JobStatus::Skipped);
    }

    let recognition = &config["machineLearning"]["facialRecognition"];
    let entries = json!({
        "facial-recognition": {
            "detection": { "modelName": recognition["modelName"], "options": { "minScore": recognition["minScore"] } },
            "recognition": { "modelName": recognition["modelName"] }}
    });
    let bytes = tokio::fs::read(Path::new(preview)).await?;
    let response = state
        .machine_learning
        .predict(&smart_search::servers(&config), &entries, imora_core::ml::Payload::Image(bytes), None)
        .await?;
    let (image_height, image_width) = (number(&response["imageHeight"]), number(&response["imageWidth"]));
    let detected = response["facial-recognition"].as_array().cloned().unwrap_or_default();
    tracing::debug!("{} faces detected in {preview}", detected.len());

    let faces = asset["faces"].as_array().cloned().unwrap_or_default();
    let mut ml_faces: Vec<String> = faces
        .iter()
        .filter(|f| f["sourceType"] == "machine-learning" && f["isPet"] != true)
        .filter_map(|f| f["id"].as_str().map(str::to_string))
        .collect();
    let mut added: Vec<(String, [f64; 4])> = Vec::new();
    let mut embeddings: Vec<(String, String)> = Vec::new();
    for face in &detected {
        let b = &face["boundingBox"];
        let (x1, y1, x2, y2) = (number(&b["x1"]), number(&b["y1"]), number(&b["x2"]), number(&b["y2"]));
        let embedding = match &face["embedding"] {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        let matches: Vec<&Value> = faces
            .iter()
            .filter(|existing| {
                if existing["isPet"] == true {
                    return false;
                }
                let height_scale = number(&existing["imageHeight"]) / image_height;
                let width_scale = number(&existing["imageWidth"]) / image_width;
                iou(existing, x1 * width_scale, y1 * height_scale, x2 * width_scale, y2 * height_scale) > 0.5
            })
            .collect();
        // metadata faces win over their machine learning duplicates.
        let matched = matches.iter().find(|face| face["sourceType"] != "machine-learning").or(matches.first());
        match matched {
            Some(existing) => {
                let existing_id = existing["id"].as_str().unwrap_or_default().to_string();
                if let Some(index) = ml_faces.iter().position(|f| *f == existing_id) {
                    ml_faces.remove(index);
                } else {
                    embeddings.push((existing_id, embedding));
                }
            }
            None => {
                let face_id = uuid::Uuid::new_v4().to_string();
                added.push((face_id.clone(), [x1, y1, x2, y2]));
                embeddings.push((face_id, embedding));
            }
        }
    }
    let removed = ml_faces;

    if !added.is_empty() || !removed.is_empty() || !embeddings.is_empty() {
        let mut sql = Sql::default();
        let mut ctes = Vec::new();
        if !added.is_empty() {
            let rows: Vec<String> = added
                .iter()
                .map(|(face, b)| {
                    format!(
                        "({}::uuid, {}::uuid, {}::int4, {}::int4, {}::int4, {}::int4, {}::int4, {}::int4)",
                        sql.param(face),
                        sql.param(id),
                        sql.param(js::number_to_string(image_height)),
                        sql.param(js::number_to_string(image_width)),
                        sql.param(js::number_to_string(b[0])),
                        sql.param(js::number_to_string(b[1])),
                        sql.param(js::number_to_string(b[2])),
                        sql.param(js::number_to_string(b[3])),
                    )
                })
                .collect();
            ctes.push(format!(
                r#""added" as (insert into "asset_face" ("id", "assetId", "imageHeight", "imageWidth", "boundingBoxX1", "boundingBoxY1", "boundingBoxX2", "boundingBoxY2") values {})"#,
                rows.join(", ")
            ));
        }
        if !removed.is_empty() {
            let list = sql.param(format!("{{{}}}", removed.join(",")));
            ctes.push(format!(
                r#""removed" as (delete from "asset_face" where "asset_face"."id" = any({list}::uuid[]))"#
            ));
        }
        if !embeddings.is_empty() {
            let rows: Vec<String> = embeddings
                .iter()
                .map(|(face, embedding)| format!("({}::uuid, {}::vector)", sql.param(face), sql.param(embedding)))
                .collect();
            ctes.push(format!(
                r#""added_embeddings" as (insert into "face_search" ("faceId", "embedding") values {})"#,
                rows.join(", ")
            ));
        }
        sql.push(&format!(r#"with {} select from (select 1) as "dummy""#, ctes.join(", ")));
        sql.try_execute(&mut state.db()).await.map_err(|e| anyhow::anyhow!(e))?;
    }

    if !removed.is_empty() {
        let mut sql = Sql::default();
        let ids: Vec<String> = removed.iter().map(|f| format!("{}::uuid", sql.param(f))).collect();
        sql.push(&format!(r#"delete from "face_identity_face" where "assetFaceId" in ({})"#, ids.join(", ")));
        sql.try_execute(&mut state.db()).await.map_err(|e| anyhow::anyhow!(e))?;
        tracing::info!("Removed {} faces below detection threshold in asset {id}", removed.len());
    }

    if !added.is_empty() {
        tracing::info!("Detected {} new faces in asset {id}", added.len());
        if force {
            state.jobs.queue(JobItem::new("FacialRecognitionQueueAll", json!({ "force": true }))).await?;
        } else {
            let mut jobs = vec![JobItem::new("FacialRecognitionQueueAll", json!({ "force": false }))];
            jobs.extend(added.iter().map(|(face, _)| JobItem::new("FacialRecognition", json!({ "id": face }))));
            state.jobs.queue_all(jobs).await?;
        }
    } else if !embeddings.is_empty() {
        tracing::info!("Added {} face embeddings for asset {id}", embeddings.len());
    }

    db::execute(
        &state,
        r#"insert into "asset_job_status" ("assetId", "facesRecognizedAt") values ($1::uuid, $2::timestamptz) on conflict ("assetId") do update set "facesRecognizedAt" = "excluded"."facesRecognizedAt""#,
        vec![id.to_owned(), js::iso(jiff::Timestamp::now())],
    )
    .await?;
    Ok(JobStatus::Success)
}
