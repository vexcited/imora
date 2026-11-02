//! gallery's face suggestion scans on the `peopleBackfill` queue: unassigned faces a little farther
//! than recognition's threshold become pending "is this them?" suggestions. the space variants and
//! space backfills only have work when shared spaces exist.

use imora_core::state::AppState;
use imora_js as js;
use imora_people::faces::{FaceScope, FaceSearch, search_faces};

use std::collections::HashSet;

use serde_json::{Value, json};

use super::{JobItem, db, identity::suggestions_enabled, worker::JobStatus};

const EMBEDDING_SAMPLE: i64 = 20;
const NUM_RESULTS: i64 = 100;

async fn spaces_exist(state: &AppState) -> anyhow::Result<bool> {
    let rows = db::rows(state, r#"select exists (select 1 from "shared_space") as "exists""#, vec![]).await?;
    Ok(rows.first().and_then(|r| r["exists"].as_bool()) == Some(true))
}

/// `PersonSuggestionScanQueueAll`.
pub async fn queue_all(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !suggestions_enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let people = db::rows(
        &state,
        r#"select "person"."personGroupId", "person"."ownerId" from "person" where BTRIM("person"."name") <> '' and "person"."isHidden" = false and not exists (select from "person_pet" where "person_pet"."personGroupId" = "person"."personGroupId") and exists (select "asset_face"."id" from "asset_face" inner join "face_search" on "face_search"."faceId" = "asset_face"."id" where "asset_face"."personGroupId" = "person"."personGroupId" and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true) and exists (select "asset_face"."id" from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId" where "asset"."ownerId" = "person"."ownerId" and "asset"."deletedAt" is null and "asset_face"."personGroupId" is null and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true and "asset_face"."sourceType" = 'machine-learning' and "asset"."visibility" in ('archive', 'timeline'))"#,
        vec![],
    )
    .await?;
    for batch in people.chunks(1000) {
        let jobs = batch
            .iter()
            .map(|p| JobItem::new("PersonSuggestionScan", json!({ "id": p["personGroupId"], "ownerId": p["ownerId"] })))
            .collect();
        state.jobs.queue_all(jobs).await?;
    }
    Ok(JobStatus::Success)
}

/// `getFaceSettlementInputs`: faces a human placed, and the targets a human said a face is not.
async fn settled(state: &AppState, faces: &[String], targets: &HashSet<String>) -> anyhow::Result<HashSet<String>> {
    let mut out = HashSet::new();
    if faces.is_empty() {
        return Ok(out);
    }
    for chunk in faces.chunks(1000) {
        let list = format!("{{{}}}", chunk.join(","));
        let manual = db::rows(
            state,
            r#"select "assetFaceId" from "face_identity_face" where "assetFaceId" = any($1::uuid[]) and "source" = 'manual'"#,
            vec![list.clone()],
        )
        .await?;
        out.extend(manual.iter().filter_map(|r| r["assetFaceId"].as_str().map(str::to_string)));
        let negatives = db::rows(
            state,
            r#"select "assetFaceId", "personGroupId", "spacePersonId", "identityId" from "face_person_verdict" where "assetFaceId" = any($1::uuid[]) and "status" in ('rejected', 'ignored')"#,
            vec![list],
        )
        .await?;
        for row in negatives {
            let tokens = [
                row["identityId"].as_str().map(|v| format!("identity:{v}")),
                row["personGroupId"].as_str().map(|v| format!("person:{v}")),
                row["spacePersonId"].as_str().map(|v| format!("space-person:{v}")),
            ];
            if tokens.iter().flatten().any(|t| targets.contains(t)) {
                out.insert(row["assetFaceId"].as_str().unwrap_or_default().to_string());
            }
        }
    }
    Ok(out)
}

/// `PersonSuggestionScan`.
pub async fn scan(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !suggestions_enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let recognition = &config["machineLearning"]["facialRecognition"];
    let max_distance = recognition["maxDistance"].as_f64().unwrap_or(0.5);
    let suggestion_distance = recognition["suggestions"]["maxDistance"].as_f64().unwrap_or(0.7);
    let id = data["id"].as_str().unwrap_or_default();
    // a scan queued with the group alone, as gallery did, takes the group's oldest person.
    let (filter, params) = match data.get("ownerId").and_then(Value::as_str) {
        Some(owner) => (r#" and "person"."ownerId" = $2::uuid"#, vec![id.to_owned(), owner.to_owned()]),
        None => (r#" order by "person"."createdAt", "person"."ownerId" limit 1"#, vec![id.to_owned()]),
    };
    let people = db::rows(
        &state,
        &format!(
            r#"select "person".*, {} from "person" where "person"."personGroupId" = $1::uuid{filter}"#,
            imora_core::person_sidecar::columns(r#""person""#)
        ),
        params,
    )
    .await?;
    let Some(person) = people.into_iter().next() else { return Ok(JobStatus::Skipped) };
    scan_person(&state, id, &person, max_distance, suggestion_distance).await
}

async fn scan_person(
    state: &AppState,
    id: &str,
    person: &Value,
    max_distance: f64,
    suggestion_distance: f64,
) -> anyhow::Result<JobStatus> {
    if person["name"].as_str().unwrap_or_default().trim().is_empty()
        || person["isHidden"] == true
        || person["type"] != "person"
    {
        return Ok(JobStatus::Skipped);
    }
    let embeddings = db::rows(
        state,
        &format!(
            r#"select "face_search"."embedding"::text as "embedding" from "asset_face" inner join "face_search" on "face_search"."faceId" = "asset_face"."id" where "asset_face"."personGroupId" = $1::uuid and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true order by "asset_face"."id" asc limit {EMBEDDING_SAMPLE}"#
        ),
        vec![id.to_owned()],
    )
    .await?;
    if embeddings.is_empty() {
        return Ok(JobStatus::Skipped);
    }
    let owner = person["ownerId"].as_str().unwrap_or_default().to_string();
    // closest distance per face, in the order faces were first seen.
    let mut best: Vec<(String, f64)> = Vec::new();
    for row in &embeddings {
        let embedding = row["embedding"].as_str().unwrap_or_default();
        let filters =
            FaceSearch { has_person: Some(false), visibility: Some(&["archive", "timeline"]), ..Default::default() };
        let matches =
            search_faces(state, FaceScope::Owner(&owner), embedding, suggestion_distance, NUM_RESULTS, filters).await?;
        for m in matches {
            let distance = m["distance"].as_f64().unwrap_or(f64::NAN);
            if distance <= max_distance {
                continue;
            }
            let face = m["id"].as_str().unwrap_or_default().to_string();
            match best.iter_mut().find(|(f, _)| *f == face) {
                Some(entry) if distance < entry.1 => entry.1 = distance,
                Some(_) => {}
                None => best.push((face, distance)),
            }
        }
    }

    let mut targets = HashSet::from([format!("person:{id}")]);
    if let Some(identity) = person["identityId"].as_str() {
        targets.insert(format!("identity:{identity}"));
    }
    let candidates: Vec<String> = best.iter().map(|(f, _)| f.clone()).collect();
    let excluded = settled(state, &candidates, &targets).await?;
    best.retain(|(face, _)| !excluded.contains(face));
    if best.is_empty() {
        return Ok(JobStatus::Success);
    }
    let mut sql = imora_core::db::raw::Sql::default();
    let values: Vec<String> = best
        .iter()
        .map(|(face, distance)| {
            format!(
                "({}::uuid, {}::uuid, {}::float8)",
                sql.param(id),
                sql.param(face),
                sql.param(js::number_to_string(*distance))
            )
        })
        .collect();
    sql.push(&format!(
        r#"insert into "face_person_verdict" ("personGroupId", "assetFaceId", "distance") values {} on conflict ("personGroupId", "assetFaceId") where "personGroupId" is not null do update set "distance" = "excluded"."distance", "updatedAt" = now() where "face_person_verdict"."status" = 'pending'"#,
        values.join(", ")
    ));
    sql.try_execute(&mut state.db()).await.map_err(|e| anyhow::anyhow!(e))?;
    Ok(JobStatus::Success)
}

/// `SpacePersonSuggestionScanQueueAll`, space people only exist in spaces.
pub async fn space_queue_all(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !suggestions_enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    if spaces_exist(&state).await? {
        anyhow::bail!("space person suggestion scans are not supported yet");
    }
    Ok(JobStatus::Success)
}

/// `SpacePersonSuggestionScan`.
pub async fn space_scan(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !suggestions_enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let found = db::rows(
        &state,
        r#"select 1 from "shared_space_person" where "id" = $1::uuid"#,
        vec![data["id"].as_str().unwrap_or_default().to_owned()],
    )
    .await?;
    if !found.is_empty() {
        anyhow::bail!("space person suggestion scans are not supported yet");
    }
    Ok(JobStatus::Skipped)
}

/// `FaceSuggestionMaintenance`: both scans, and the marker that a full sweep ran.
pub async fn maintenance(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !suggestions_enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    state
        .jobs
        .queue_all(vec![
            JobItem::new("PersonSuggestionScanQueueAll", json!({})),
            JobItem::new("SpacePersonSuggestionScanQueueAll", json!({})),
        ])
        .await?;
    db::execute(
        &state,
        r#"insert into "system_metadata" ("key", "value") values ('face-suggestion-default-on-state', $1::jsonb) on conflict ("key") do update set "value" = $1::jsonb"#,
        vec![json!({ "sweptAt": js::iso(jiff::Timestamp::now()) }).to_string()],
    )
    .await?;
    Ok(JobStatus::Success)
}

/// `SharedSpacePersonMetadataBackfill`, space people only exist in spaces.
pub async fn space_metadata_backfill(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    if spaces_exist(&state).await? {
        anyhow::bail!("space person metadata backfill is not supported yet");
    }
    Ok(JobStatus::Success)
}

/// `SharedSpaceFaceMatchFromBackfill`.
pub async fn space_face_match_from_backfill(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let space = db::rows(
        &state,
        r#"select "faceRecognitionEnabled" from "shared_space" where "id" = $1::uuid"#,
        vec![data["spaceId"].as_str().unwrap_or_default().to_owned()],
    )
    .await?;
    match space.first() {
        Some(row) if row["faceRecognitionEnabled"] == true => {
            anyhow::bail!("shared space face matching is not supported yet")
        }
        _ => Ok(JobStatus::Skipped),
    }
}
