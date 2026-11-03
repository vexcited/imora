//! the fork's pet jobs: detection into per species people, or with recognition on, embeddings
//! clustered into individual pets like faces are into people.

use std::path::Path;

use serde_json::{Value, json};

use super::{JobItem, db, recognition, smart_search, worker::JobStatus};
use imora_core::{db::raw::Sql, person_sidecar, state::AppState};
use imora_js as js;

fn flag(config: &Value, pointer: &str) -> bool {
    config.pointer(pointer).and_then(Value::as_bool) == Some(true)
}

/// `isPetDetectionEnabled`.
fn detection_enabled(config: &Value) -> bool {
    flag(config, "/machineLearning/enabled") && flag(config, "/machineLearning/petDetection/enabled")
}

/// `isPetRecognitionEnabled`.
fn recognition_enabled(config: &Value) -> bool {
    flag(config, "/machineLearning/enabled") && flag(config, "/machineLearning/petRecognition/enabled")
}

/// `RECOGNIZABLE_PET_SPECIES`, what the re-identification model knows.
fn recognizable(species: &str) -> bool {
    matches!(species.to_lowercase().as_str(), "dog" | "cat")
}

/// `deleteAllPets`: embedded pet faces, faces of pet people, then the pet people.
async fn delete_all_pets(state: &AppState) -> anyhow::Result<()> {
    let mut db = state.db();
    let mut tx = db.transaction().await?;
    for statement in [
        r#"delete from "asset_face" where "asset_face"."id" in (select "pet_search"."faceId" from "pet_search")"#,
        r#"delete from "asset_face" where "asset_face"."personGroupId" in (select "person_pet"."personGroupId" from "person_pet")"#,
        r#"delete from "person" where "person"."personGroupId" in (select "person_pet"."personGroupId" from "person_pet")"#,
        r#"delete from "person_pet""#,
    ] {
        let mut sql = Sql::default();
        sql.push(statement);
        sql.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    }
    tx.commit().await?;
    db::execute(state, r#"delete from "shared_space_person" where "type" = 'pet'"#, vec![]).await?;
    Ok(())
}

/// `PetDetectionQueueAll`, a forced run clears pets even with detection off.
pub async fn detect_queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    let force = data.get("force").and_then(Value::as_bool) == Some(true);
    if force {
        delete_all_pets(&state).await?;
    }
    if !detection_enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let sql = if force {
        r#"select "asset"."id" from "asset" where "asset"."deletedAt" is null and "asset"."visibility" != 'hidden'"#
    } else {
        r#"select "asset"."id" from "asset" inner join "asset_job_status" on "asset_job_status"."assetId" = "asset"."id" left join "asset_job_status_gallery" on "asset_job_status_gallery"."assetId" = "asset"."id" where "asset_job_status_gallery"."petsDetectedAt" is null and "asset"."deletedAt" is null and "asset"."visibility" != 'hidden'"#
    };
    let rows = db::rows(&state, sql, vec![]).await?;
    for batch in rows.chunks(1000) {
        let jobs = batch.iter().map(|row| JobItem::new("PetDetection", json!({ "id": row["id"] }))).collect();
        state.jobs.queue_all(jobs).await?;
    }
    Ok(JobStatus::Success)
}

/// `createWithGroup` for a pet: the person and its `person_pet` row are written together.
async fn create_pet_with_group(
    state: &AppState,
    owner: &str,
    name: &str,
    species: Option<&str>,
) -> anyhow::Result<String> {
    let group = db::returning(
        state,
        r#"insert into "person_group" ("clusterGroupId") select "user"."clusterGroupId" from "user" where "user"."id" = $1::uuid returning *"#,
        vec![owner.to_owned()],
    )
    .await?;
    let group = group
        .first()
        .and_then(|g| g["id"].as_str())
        .map(str::to_string)
        .ok_or_else(|| anyhow::anyhow!("no person group"))?;
    let mut db = state.db();
    let mut tx = db.transaction().await?;
    let mut sql = Sql::default();
    let (owner, name, group_param) = (sql.param(owner), sql.param(name), sql.param(&group));
    sql.push(&format!(
        r#"insert into "person" ("ownerId", "name", "personGroupId") values ({owner}::uuid, {name}, {group_param}::uuid)"#
    ));
    sql.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    let mut sql = Sql::default();
    let group_param = format!("{}::uuid", sql.param(&group));
    let species = species.map(|species| sql.param(species)).unwrap_or_else(|| "NULL".into());
    sql.push(&person_sidecar::set_pet(&group_param, Some(&species)));
    sql.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    tx.commit().await?;
    Ok(group)
}

/// the owner's person in the group takes this face when it has no representative face, and its portrait is
/// rendered. an owner without a person in the group gets one, as recognition gives it.
async fn representative_if_missing(
    state: &AppState,
    group: &str,
    owner: &str,
    face: &str,
) -> anyhow::Result<Option<JobItem>> {
    let people = db::rows(
        state,
        r#"select "person".* from "person" where "person"."personGroupId" = $1::uuid and "person"."ownerId" = $2::uuid"#,
        vec![group.to_owned(), owner.to_owned()],
    )
    .await?;
    match people.first() {
        None => {
            db::execute(
                state,
                r#"insert into "person" ("ownerId", "faceAssetId", "personGroupId") values ($1::uuid, $2::uuid, $3::uuid)"#,
                vec![owner.to_owned(), face.to_owned(), group.to_owned()],
            )
            .await?;
        }
        Some(person) if !person["faceAssetId"].is_null() => return Ok(None),
        Some(_) => {
            db::execute(
                state,
                r#"update "person" set "ownerId" = $1::uuid, "personGroupId" = $2::uuid, "faceAssetId" = $3::uuid where "person"."ownerId" = $4::uuid and "person"."personGroupId" = $5::uuid"#,
                vec![owner.to_owned(), group.to_owned(), face.to_owned(), owner.to_owned(), group.to_owned()],
            )
            .await?;
        }
    }
    Ok(Some(JobItem::new("PersonGenerateThumbnail", json!({ "ownerId": owner, "personGroupId": group }))))
}

fn bounds(pet: &Value) -> [String; 4] {
    let b = &pet["boundingBox"];
    ["x1", "y1", "x2", "y2"].map(|k| js::number_to_string(b[k].as_f64().unwrap_or(f64::NAN)))
}

/// `writeDetectedPetsAsSpeciesBuckets`: one person per owner and species holds every such pet.
async fn write_buckets(
    state: &AppState,
    asset: &str,
    owner: &str,
    height: f64,
    width: f64,
    pets: &[Value],
) -> anyhow::Result<()> {
    let mut thumbnails = Vec::new();
    let mut cache: Vec<(String, String)> = Vec::new();
    for pet in pets {
        let label = pet["label"].as_str().unwrap_or_default().to_string();
        let group = match cache.iter().find(|(l, _)| *l == label) {
            Some((_, group)) => group.clone(),
            None => {
                let existing = db::rows(
                    state,
                    r#"select "person"."personGroupId" from "person" inner join "person_pet" on "person_pet"."personGroupId" = "person"."personGroupId" where "person"."ownerId" = $1::uuid and "person_pet"."species" = $2"#,
                    vec![owner.to_owned(), label.clone()],
                )
                .await?;
                let group = match existing.first().and_then(|p| p["personGroupId"].as_str()) {
                    Some(group) => group.to_string(),
                    None => create_pet_with_group(state, owner, &label, Some(&label)).await?,
                };
                cache.push((label.clone(), group.clone()));
                group
            }
        };
        let [x1, y1, x2, y2] = bounds(pet);
        let face = db::returning(
            state,
            r#"insert into "asset_face" ("assetId", "personGroupId", "imageHeight", "imageWidth", "boundingBoxX1", "boundingBoxY1", "boundingBoxX2", "boundingBoxY2") values ($1::uuid, $2::uuid, $3::int4, $4::int4, $5::int4, $6::int4, $7::int4, $8::int4) returning "id""#,
            vec![asset.to_owned(), group.clone(), js::number_to_string(height), js::number_to_string(width), x1, y1, x2, y2],
        )
        .await?;
        let face = face.first().and_then(|f| f["id"].as_str()).unwrap_or_default().to_string();
        if let Some(job) = representative_if_missing(state, &group, owner, &face).await? {
            thumbnails.push(job);
        }
    }
    state.jobs.queue_all(thumbnails).await?;
    Ok(())
}

/// `writeDetectedPetsForRecognition`: faces and embeddings, one recognition job per pet.
async fn write_for_recognition(
    state: &AppState,
    asset: &str,
    height: f64,
    width: f64,
    pets: &[Value],
) -> anyhow::Result<()> {
    let entries: Vec<(String, &Value)> = pets.iter().map(|pet| (uuid::Uuid::new_v4().to_string(), pet)).collect();
    if !entries.is_empty() {
        let mut db_handle = state.db();
        let mut tx = db_handle.transaction().await?;
        let mut faces = Sql::default();
        let rows: Vec<String> = entries
            .iter()
            .map(|(id, pet)| {
                let [x1, y1, x2, y2] = bounds(pet);
                format!(
                    "({}::uuid, {}::uuid, {}::int4, {}::int4, {}::int4, {}::int4, {}::int4, {}::int4)",
                    faces.param(id),
                    faces.param(asset),
                    faces.param(js::number_to_string(height)),
                    faces.param(js::number_to_string(width)),
                    faces.param(x1),
                    faces.param(y1),
                    faces.param(x2),
                    faces.param(y2)
                )
            })
            .collect();
        faces.push(&format!(
            r#"insert into "asset_face" ("id", "assetId", "imageHeight", "imageWidth", "boundingBoxX1", "boundingBoxY1", "boundingBoxX2", "boundingBoxY2") values {}"#,
            rows.join(", ")
        ));
        faces.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
        let mut search = Sql::default();
        let rows: Vec<String> = entries
            .iter()
            .map(|(id, pet)| {
                let embedding = match &pet["embedding"] {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                format!(
                    "({}::uuid, {}::vector, {})",
                    search.param(id),
                    search.param(embedding),
                    search.param(pet["label"].as_str().unwrap_or_default())
                )
            })
            .collect();
        search.push(&format!(
            r#"insert into "pet_search" ("faceId", "embedding", "species") values {}"#,
            rows.join(", ")
        ));
        search.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
        tx.commit().await?;
    }
    let jobs = entries
        .iter()
        .map(|(id, pet)| JobItem::new("PetRecognition", json!({ "id": id, "deferred": false, "label": pet["label"] })))
        .collect();
    state.jobs.queue_all(jobs).await?;
    Ok(())
}

/// `PetDetection`, failures logged and reported as failed.
pub async fn detect(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !detection_enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let id = data["id"].as_str().unwrap_or_default().to_string();
    let rows = db::rows(
        &state,
        r#"select "asset"."ownerId", "asset"."visibility", (select "asset_file"."path" from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" = 'preview' and "asset_file"."isEdited" = false) as "previewFile" from "asset" where "asset"."id" = $1::uuid"#,
        vec![id.clone()],
    )
    .await?;
    let Some(asset) = rows.into_iter().next() else { return Ok(JobStatus::Failed) };
    let Some(preview) = asset["previewFile"].as_str().map(str::to_string) else { return Ok(JobStatus::Failed) };
    if asset["visibility"] == "hidden" {
        return Ok(JobStatus::Skipped);
    }
    let owner = asset["ownerId"].as_str().unwrap_or_default().to_string();
    let result: anyhow::Result<JobStatus> = async {
        let recognize = recognition_enabled(&config);
        let detection = &config["machineLearning"]["petDetection"];
        let mut request = serde_json::Map::new();
        request.insert("detection".into(), json!({ "modelName": detection["modelName"], "options": { "minScore": detection["minScore"] } }));
        if recognize {
            request.insert("recognition".into(), json!({ "modelName": config["machineLearning"]["petRecognition"]["modelName"] }));
        }
        let entries = json!({ "pet-detection": request });
        let bytes = tokio::fs::read(Path::new(&preview)).await?;
        let response = state
            .machine_learning
            .predict(&smart_search::servers(&config), &entries, imora_core::ml::Payload::Image(bytes), None)
            .await?;
        let height = response["imageHeight"].as_f64().unwrap_or(f64::NAN);
        let width = response["imageWidth"].as_f64().unwrap_or(f64::NAN);
        let pets = response["pet-detection"].as_array().cloned().unwrap_or_default();

        if recognize {
            // the model may have changed or been turned off while the request ran.
            let fresh = db::config(&state).await?;
            let model = |c: &Value| c.pointer("/machineLearning/petRecognition/modelName").cloned();
            if !recognition_enabled(&fresh) || model(&fresh) != model(&config) {
                return Ok(JobStatus::Skipped);
            }
            let has_embedding = |p: &Value| match &p["embedding"] {
                Value::Null => false,
                Value::String(s) => !s.is_empty(),
                _ => true};
            let embeddable: Vec<Value> = pets.iter().filter(|p| recognizable(p["label"].as_str().unwrap_or_default()) && has_embedding(p)).cloned().collect();
            let bucketed: Vec<Value> = pets.iter().filter(|p| !recognizable(p["label"].as_str().unwrap_or_default()) || !has_embedding(p)).cloned().collect();
            write_for_recognition(&state, &id, height, width, &embeddable).await?;
            if !bucketed.is_empty() {
                write_buckets(&state, &id, &owner, height, width, &bucketed).await?;
            }
        } else {
            write_buckets(&state, &id, &owner, height, width, &pets).await?;
        }
        db::execute(
            &state,
            r#"insert into "asset_job_status_gallery" ("assetId", "petsDetectedAt") select "asset"."id", $2::timestamptz from "asset" where "asset"."id" = $1::uuid on conflict ("assetId") do update set "petsDetectedAt" = "excluded"."petsDetectedAt""#,
            vec![id.clone(), js::iso(jiff::Timestamp::now())],
        )
        .await?;
        tracing::debug!("Detected {} pet(s) for {id}", pets.len());
        Ok(JobStatus::Success)
    }
    .await;
    match result {
        Ok(status) => Ok(status),
        Err(error) => {
            tracing::error!("Pet detection failed for asset {id}: {error}");
            Ok(JobStatus::Failed)
        }
    }
}

/// `PetRecognitionQueueAll`. the model switch hook gallery runs on config changes stays gallery's.
pub async fn recognize_queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    let force = data.get("force").and_then(Value::as_bool) == Some(true);
    let model = config
        .pointer("/machineLearning/petRecognition/modelName")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if force {
        state.jobs.queue_handle("petRecognition").await?.drain(true).await?;
        delete_all_pets(&state).await?;
        db::execute(&state, r#"truncate "pet_search""#, vec![]).await?;
        state.jobs.queue(JobItem::new("PetDetectionQueueAll", json!({ "force": true }))).await?;
    } else {
        if !recognition_enabled(&config) {
            return Ok(JobStatus::Skipped);
        }
        let stored =
            db::rows(&state, r#"select "value" from "system_metadata" where "key" = 'pet-recognition-state'"#, vec![])
                .await?;
        let stored = stored.first().map(|r| r["value"].clone()).unwrap_or(Value::Null);
        if let Some(previous) = stored["modelName"].as_str()
            && previous != model
        {
            tracing::warn!(
                "Pet recognition model changed from {previous} to {model} outside the config-update hook — reprocessing"
            );
            model_switch(&state, &config, None).await?;
            return Ok(JobStatus::Success);
        }
        if data.get("nightly").and_then(Value::as_bool) == Some(true) {
            let latest = db::rows(
                &state,
                r#"select max("asset_job_status_gallery"."petsDetectedAt") as "latestDate" from "asset_job_status_gallery""#,
                vec![],
            )
            .await?;
            let latest =
                latest.first().and_then(|r| r["latestDate"].as_str()).and_then(|t| t.parse::<jiff::Timestamp>().ok());
            let last_run = stored["lastRun"].as_str().and_then(|t| t.parse::<jiff::Timestamp>().ok());
            if let (Some(last_run), Some(latest)) = (last_run, latest)
                && last_run > latest
            {
                tracing::debug!("Skipping pet recognition nightly since no pet has been added since the last run");
                return Ok(JobStatus::Skipped);
            }
        }
        let c = recognition::counts(&state, "petRecognition", false).await?;
        let n = |k: &str| c.get(k).copied().unwrap_or(0);
        if n("waiting") > 0 || n("delayed") > 0 || n("paused") > 0 || n("active") > 1 {
            return Ok(JobStatus::Skipped);
        }
        if smart_search::vector_extension(&state).await? == "vchord" {
            db::execute(&state, "SELECT true FROM vchordrq_prewarm('pet_index')", vec![]).await?;
        }
        let faces = db::rows(
            &state,
            r#"select "asset_face"."id" from "asset_face" inner join "pet_search" on "pet_search"."faceId" = "asset_face"."id" where "asset_face"."personGroupId" is null and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true"#,
            vec![],
        )
        .await?;
        for batch in faces.chunks(1000) {
            let jobs = batch
                .iter()
                .map(|f| JobItem::new("PetRecognition", json!({ "id": f["id"], "deferred": false })))
                .collect();
            state.jobs.queue_all(jobs).await?;
        }
    }
    db::execute(
        &state,
        r#"insert into "system_metadata" ("key", "value") values ('pet-recognition-state', $1::jsonb) on conflict ("key") do update set "value" = $1::jsonb"#,
        vec![json!({ "lastRun": js::iso(jiff::Timestamp::now()), "modelName": model }).to_string()],
    )
    .await?;
    Ok(JobStatus::Success)
}

/// `searchRepository.searchPets`.
async fn search_pets(
    state: &AppState,
    owner: &str,
    embedding: &str,
    max_distance: f64,
    results: i64,
    has_person: bool,
) -> anyhow::Result<Vec<Value>> {
    let probes = imora_core::db::vector::index_probes(&mut state.db(), "pet_index")
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let mut db_handle = state.db();
    let mut tx = db_handle.transaction().await?;
    let mut set = Sql::default();
    set.push(&format!("set local vchordrq.probes = {probes}"));
    set.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    let mut sql = Sql::default();
    let (embedding, owners, limit, distance) = (
        sql.param(embedding),
        sql.param(format!("{{{owner}}}")),
        sql.param(results),
        sql.param(js::number_to_string(max_distance)),
    );
    let person = if has_person { r#" and "asset_face"."personGroupId" is not null"# } else { "" };
    sql.push(&format!(
        r#"select coalesce(json_agg(t), '[]')::text from (with "cte" as (select "asset_face"."id", "asset_face"."personGroupId", pet_search.embedding <=> {embedding}::vector as "distance" from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId" inner join "pet_search" on "pet_search"."faceId" = "asset_face"."id" where "asset"."ownerId" = any({owners}::uuid[]) and "asset"."deletedAt" is null{person} order by "distance" limit {limit}::int8) select * from "cte" where "cte"."distance" <= {distance}::float8) t"#
    ));
    let rows = sql.try_text_rows(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    tx.commit().await?;
    let text = rows.into_iter().next().and_then(|r| r.into_iter().next()).flatten();
    Ok(serde_json::from_str(text.as_deref().unwrap_or("[]"))?)
}

async fn link_identity(state: &AppState, group: &str, face: &str) -> anyhow::Result<()> {
    let mut db = state.db();
    let identity =
        imora_people::edit::ensure_identity(&mut db, group.parse()?).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    imora_people::edit::replace_face_identity(&mut db, face.parse()?, identity, "owner-person")
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    Ok(())
}

async fn queue_space_matches(state: &AppState, asset: &str) -> anyhow::Result<()> {
    let spaces = db::rows(
        state,
        r#"select "combined"."spaceId" from (select "shared_space_asset"."spaceId" from "shared_space_asset" inner join "shared_space" on "shared_space"."id" = "shared_space_asset"."spaceId" where "shared_space_asset"."assetId" = $1::uuid and "shared_space"."faceRecognitionEnabled" = true union select "shared_space_library"."spaceId" from "shared_space_library" inner join "asset" on "asset"."libraryId" = "shared_space_library"."libraryId" inner join "shared_space" on "shared_space"."id" = "shared_space_library"."spaceId" where "asset"."id" = $1::uuid and "shared_space"."faceRecognitionEnabled" = true union select "shared_space_album"."spaceId" from "shared_space_album" inner join "album" on "album"."id" = "shared_space_album"."albumId" and "album"."deletedAt" is null inner join "album_asset" on "album_asset"."albumId" = "shared_space_album"."albumId" inner join "shared_space" on "shared_space"."id" = "shared_space_album"."spaceId" where "album_asset"."assetId" = $1::uuid and "shared_space"."faceRecognitionEnabled" = true) as "combined""#,
        vec![asset.to_owned()],
    )
    .await?;
    let mut seen = std::collections::HashSet::new();
    for space in spaces {
        let id = space["spaceId"].as_str().unwrap_or_default().to_string();
        if seen.insert(id.clone()) {
            state.jobs.queue(JobItem::new("SharedSpaceFaceMatch", json!({ "spaceId": id, "assetId": asset }))).await?;
        }
    }
    Ok(())
}

/// `PetRecognition`.
pub async fn recognize(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !recognition_enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let id = data["id"].as_str().unwrap_or_default();
    let deferred = data.get("deferred").and_then(Value::as_bool) == Some(true);
    let label = data.get("label").filter(|l| !l.is_null()).cloned();
    let rows = db::rows(
        &state,
        r#"select "asset_face"."id", "asset_face"."assetId", "asset_face"."personGroupId", (select to_json(obj) from (select "asset"."ownerId" from "asset" where "asset"."id" = "asset_face"."assetId") as obj) as "asset", (select to_json(obj) from (select "pet_search"."faceId", "pet_search"."embedding"::text as "embedding", "pet_search"."species" from "pet_search" where "pet_search"."faceId" = "asset_face"."id") as obj) as "petSearch" from "asset_face" where "asset_face"."id" = $1::uuid and "asset_face"."deletedAt" is null"#,
        vec![id.to_owned()],
    )
    .await?;
    let Some(face) = rows.into_iter().next().filter(|f| !f["asset"].is_null()) else {
        tracing::warn!("Pet face {id} not found");
        return Ok(JobStatus::Failed);
    };
    let Some(embedding) = face["petSearch"]["embedding"].as_str().filter(|e| !e.is_empty()).map(str::to_string) else {
        tracing::warn!("Pet face {id} does not have an embedding");
        return Ok(JobStatus::Skipped);
    };
    let asset = face["assetId"].as_str().unwrap_or_default().to_string();
    if let Some(group) = face["personGroupId"].as_str() {
        link_identity(&state, group, id).await?;
        queue_space_matches(&state, &asset).await?;
        return Ok(JobStatus::Skipped);
    }

    let recognition = &config["machineLearning"]["petRecognition"];
    let max_distance = recognition["maxDistance"].as_f64().unwrap_or(0.5);
    let min_faces = recognition["minFaces"].as_i64().unwrap_or(1);
    let owner = face["asset"]["ownerId"].as_str().unwrap_or_default().to_string();
    let matches = search_pets(&state, &owner, &embedding, max_distance, min_faces.max(1), false).await?;
    let mut group = matches.iter().find_map(|m| m["personGroupId"].as_str().map(str::to_string));
    let is_core = matches.len() as i64 >= min_faces;
    if !is_core && !deferred {
        let mut data = json!({ "id": id, "deferred": true });
        if let Some(label) = &label {
            data["label"] = label.clone();
        }
        state.jobs.queue(JobItem::new("PetRecognition", data)).await?;
        return Ok(JobStatus::Skipped);
    }
    if group.is_none() {
        let with_person = search_pets(&state, &owner, &embedding, max_distance, 1, true).await?;
        group = with_person.first().and_then(|m| m["personGroupId"].as_str()).map(str::to_string);
    }
    if group.is_none() && is_core {
        tracing::info!("Creating new pet person for face {id}");
        let species = label
            .as_ref()
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| face["petSearch"]["species"].as_str().map(str::to_string));
        group = Some(create_pet_with_group(&state, &owner, "", species.as_deref()).await?);
    }
    let Some(group) = group else {
        return Ok(JobStatus::Skipped);
    };
    db::execute(
        &state,
        r#"update "asset_face" set "personGroupId" = $1::uuid from "asset" where "asset_face"."assetId" = "asset"."id" and "asset_face"."id" in ($2::uuid)"#,
        vec![group.clone(), id.to_owned()],
    )
    .await?;
    link_identity(&state, &group, id).await?;
    if let Some(job) = representative_if_missing(&state, &group, &owner, id).await? {
        state.jobs.queue(job).await?;
    }
    queue_space_matches(&state, &asset).await?;
    Ok(JobStatus::Success)
}

/// `PetRecognitionModelSwitch`.
const MODEL_SWITCH_LOCK: i64 = 860;

async fn set_recognition_state(state: &AppState, value: &Value) -> anyhow::Result<()> {
    db::execute(
        state,
        r#"insert into "system_metadata" ("key", "value") values ('pet-recognition-state', $1::jsonb) on conflict ("key") do update set "value" = $1::jsonb"#,
        vec![value.to_string()],
    )
    .await?;
    Ok(())
}

/// `purgePetRecognitionArtifacts`: embedded pet faces, the pet people they leave empty, the embeddings.
async fn purge_recognition_artifacts(state: &AppState) -> anyhow::Result<()> {
    let mut connection = state.db();
    let mut tx = connection.transaction().await?;
    let run = |text: String| {
        let mut sql = Sql::default();
        sql.push(&text);
        sql
    };
    run(r#"delete from "asset_face" where "asset_face"."id" in (select "pet_search"."faceId" from "pet_search")"#
        .into())
    .try_execute(&mut tx)
    .await
    .map_err(|e| anyhow::anyhow!(e))?;
    let orphaned = run(r#"select "person"."personGroupId"::text, (select "person_identity"."identityId" from "person_identity" where "person_identity"."personGroupId" = "person"."personGroupId")::text from "person" inner join "person_pet" on "person_pet"."personGroupId" = "person"."personGroupId" where not exists (select 1 as "one" from "asset_face" where "asset_face"."personGroupId" = "person"."personGroupId")"#.into())
        .try_text_rows(&mut tx)
        .await
        .map_err(|e| anyhow::anyhow!(e))?;
    if !orphaned.is_empty() {
        let list = |column: usize| {
            orphaned
                .iter()
                .filter_map(|row| row[column].clone())
                .map(|id| format!("'{id}'"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let identities = list(1);
        if !identities.is_empty() {
            run(format!(r#"delete from "shared_space_person" where "identityId" in ({identities})"#))
                .try_execute(&mut tx)
                .await
                .map_err(|e| anyhow::anyhow!(e))?;
        }
        run(format!(r#"delete from "person" where "person"."personGroupId" in ({})"#, list(0)))
            .try_execute(&mut tx)
            .await
            .map_err(|e| anyhow::anyhow!(e))?;
    }
    run(r#"truncate "pet_search""#.into()).try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    tx.commit().await?;
    Ok(())
}

/// `handleModelSwitch`: a new recognition model makes the old embeddings useless, so they go and
/// detection runs again. on startup there is no old config, the stored state stands in for it.
pub async fn model_switch(state: &AppState, new: &Value, old: Option<&Value>) -> anyhow::Result<()> {
    db::with_lock(state, MODEL_SWITCH_LOCK, async {
        let stored =
            db::rows(state, r#"select "value" from "system_metadata" where "key" = 'pet-recognition-state'"#, vec![])
                .await?
                .first()
                .map(|row| row["value"].clone());
        let model_of = |config: &Value| {
            config.pointer("/machineLearning/petRecognition/modelName").and_then(Value::as_str).map(str::to_owned)
        };
        let new_model = model_of(new).unwrap_or_default();
        let recognition = recognition_enabled(new);
        let detection = detection_enabled(new);
        let detection_turned_on = detection && old.is_none_or(|old| !detection_enabled(old));

        if let Some(stored) = &stored
            && stored["modelName"].as_str() == Some(&new_model)
        {
            if detection_turned_on && stored["pendingReprocess"] == true {
                let mut next = stored.clone();
                next["pendingReprocess"] = false.into();
                set_recognition_state(state, &next).await?;
                state.jobs.queue(JobItem::new("PetDetectionQueueAll", json!({ "force": true }))).await?;
            }
            return Ok(());
        }

        let reference =
            old.and_then(model_of).or_else(|| stored.as_ref().and_then(|s| s["modelName"].as_str().map(str::to_owned)));
        let Some(reference) = reference.filter(|r| !r.is_empty()) else {
            if recognition {
                let mut next = match &stored {
                    Some(Value::Object(object)) => Value::Object(object.clone()),
                    _ => json!({})};
                next["modelName"] = new_model.clone().into();
                set_recognition_state(state, &next).await?;
            }
            return Ok(());
        };
        if reference == new_model {
            return Ok(());
        }

        state.jobs.queue_handle("petRecognition").await?.drain(true).await?;
        state.jobs.queue_handle("petDetection").await?.drain(true).await?;
        purge_recognition_artifacts(state).await?;

        let pending = recognition && !detection;
        let mut next = json!({ "lastRun": js::iso(jiff::Timestamp::now()), "modelName": new_model });
        if pending {
            next["pendingReprocess"] = true.into();
        }
        set_recognition_state(state, &next).await?;

        if recognition && detection {
            state.jobs.queue(JobItem::new("PetDetectionQueueAll", json!({ "force": true }))).await?;
        } else if recognition {
            tracing::warn!(
                "Pet recognition model changed to {new_model} but pet detection is disabled. Run a FORCE pet detection once detection is re-enabled — a non-force run skips assets already stamped with petsDetectedAt and would rebuild nothing."
            );
        }
        Ok(())
    })
    .await
}
