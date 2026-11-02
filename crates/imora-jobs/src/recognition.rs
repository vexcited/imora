//! gallery's facial recognition jobs: faces clustered into people by embedding distance, with the
//! fork's identity links kept in step.

use imora_core::{db::raw::Sql, state::AppState};
use imora_js as js;
use imora_people::faces::{FaceScope, FaceSearch, search_faces};

use std::collections::HashMap;

use serde_json::{Value, json};
use uuid::Uuid;

use super::{JobItem, db, faces, smart_search, worker::JobStatus};

/// `DatabaseLock.FacialRecognition`, held by Immich 3.3 so several workers never cluster at once.
const LOCK: i64 = 900;
/// `FACE_IDENTITY_BACKFILL_CHUNK_SIZE`'s sibling, how long a forced run waits for identity work.
const PEOPLE_BACKFILL_WAIT: std::time::Duration = std::time::Duration::from_secs(600);

/// `getJobCounts(name)` on imora's queue, dangling active entries repaired first when asked.
pub async fn counts(state: &AppState, name: &str, repair: bool) -> anyhow::Result<HashMap<String, i64>> {
    let queue = state.jobs.queue_handle(name).await?;
    if repair {
        super::queues::remove_dangling(&queue).await;
    }
    let counts = queue.counts(&["active", "completed", "failed", "delayed", "waiting", "paused"]).await?;
    Ok(counts.into_iter().collect())
}

/// `waitForQueueCompletion`: polls every second until the queues are empty, or the timeout.
pub async fn wait_for_completion(
    state: &AppState,
    names: &[&str],
    timeout: Option<std::time::Duration>,
) -> anyhow::Result<()> {
    let deadline = timeout.map(|t| std::time::Instant::now() + t);
    loop {
        let mut pending = None;
        for name in names {
            let c = counts(state, name, true).await?;
            let n = |k: &str| c.get(k).copied().unwrap_or(0);
            if n("active") + n("waiting") + n("delayed") + n("paused") > 0 {
                pending = Some(*name);
                break;
            }
        }
        let Some(name) = pending else { return Ok(()) };
        if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            tracing::warn!("Gave up waiting for {name} queue(s) to finish; proceeding without waiting");
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}

fn recognition_config(config: &Value) -> (f64, i64) {
    let recognition = &config["machineLearning"]["facialRecognition"];
    (recognition["maxDistance"].as_f64().unwrap_or(0.5), recognition["minFaces"].as_i64().unwrap_or(3))
}

/// `FacialRecognitionQueueAll`.
pub async fn queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    db::with_lock(&state, LOCK, queue_all_locked(state.clone(), data)).await
}

async fn queue_all_locked(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !faces::enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let force = data.get("force").and_then(Value::as_bool) == Some(true);
    let cluster = data.get("clusterGroupId").and_then(Value::as_str).map(str::to_string);

    if data.get("nightly").and_then(Value::as_bool) == Some(true) {
        let state_rows = db::rows(
            &state,
            r#"select "value" from "system_metadata" where "key" = 'facial-recognition-state'"#,
            vec![],
        )
        .await?;
        let last_run = state_rows.first().and_then(|r| r["value"]["lastRun"].as_str()).map(str::to_string);
        let latest = db::rows(
            &state,
            r#"select max("asset_job_status"."facesRecognizedAt")::text as "latestDate" from "asset_job_status""#,
            vec![],
        )
        .await?;
        let latest = latest.first().and_then(|r| r["latestDate"].as_str()).map(str::to_string);
        // javascript compares these as strings.
        if let (Some(last_run), Some(latest)) = (last_run, latest)
            && last_run > latest
        {
            tracing::debug!("Skipping facial recognition nightly since no face has been added since the last run");
            return Ok(JobStatus::Skipped);
        }
    }

    wait_for_completion(&state, &["thumbnailGeneration", "faceDetection"], None).await?;
    if force {
        wait_for_completion(&state, &["peopleBackfill"], Some(PEOPLE_BACKFILL_WAIT)).await?;
        // a cluster member's run leaves the other users' queued recognition alone.
        if cluster.is_none() {
            state.jobs.queue_handle("facialRecognition").await?.drain(true).await?;
        }
    }

    let c = counts(&state, "facialRecognition", false).await?;
    let n = |k: &str| c.get(k).copied().unwrap_or(0);
    let pending = n("waiting") > 0 || n("delayed") > 0 || n("paused") > 0 || n("active") > 1;

    // the spaces whose faces a cluster member's run cleared, `None` for every space.
    let mut cleared_spaces = None;
    if force {
        match &cluster {
            None => force_reset(&state).await?,
            Some(cluster) => cleared_spaces = Some(force_reset_cluster(&state, cluster).await?),
        }
    } else if pending {
        tracing::debug!(
            "Skipping facial recognition queueing because recognition work is already pending ({} active, {} waiting, {} delayed, {} paused)",
            n("active"),
            n("waiting"),
            n("delayed"),
            n("paused")
        );
        return Ok(JobStatus::Skipped);
    }

    if smart_search::vector_extension(&state).await? == "vchord" {
        db::execute(&state, "SELECT true FROM vchordrq_prewarm('face_index')", vec![]).await?;
    }
    let last_run = js::iso(jiff::Timestamp::now());

    let mut filters = vec![r#""asset_face"."sourceType" = 'machine-learning'"#.to_string()];
    if !force {
        filters.insert(0, r#""asset_face"."personGroupId" is null"#.into());
        filters.push(r#"not exists (select "face_identity_face"."assetFaceId" from "face_identity_face" where "face_identity_face"."assetFaceId" = "asset_face"."id" and "face_identity_face"."source" = 'manual')"#.into());
    }
    filters.push(format!("not {}", faces::IS_PET));
    filters.push(r#""asset_face"."deletedAt" is null and "asset_face"."isVisible" is true"#.into());
    let mut params = vec![];
    let join = match &cluster {
        Some(cluster) => {
            params.push(cluster.clone());
            r#" inner join "asset" on "asset"."id" = "asset_face"."assetId" inner join "user" on "user"."id" = "asset"."ownerId" and "user"."clusterGroupId" = $1::uuid"#
        }
        None => "",
    };
    let rows = db::rows(
        &state,
        &format!(r#"select "asset_face".* from "asset_face"{join} where {}"#, filters.join(" and ")),
        params,
    )
    .await?;
    for batch in rows.chunks(1000) {
        let jobs = batch
            .iter()
            .map(|face| {
                let data = if force {
                    json!({ "id": face["id"], "deferred": false, "skipSharedSpaceMatch": true })
                } else {
                    json!({ "id": face["id"], "deferred": false })
                };
                JobItem::new("FacialRecognition", data)
            })
            .collect();
        state.jobs.queue_all(jobs).await?;
    }

    if force {
        let spaces = match cleared_spaces {
            None => {
                db::rows(&state, r#"select "id" from "shared_space" where "faceRecognitionEnabled" = true"#, vec![])
                    .await?
            }
            Some(ids) => db::rows(
                &state,
                r#"select "id" from "shared_space" where "faceRecognitionEnabled" = true and "id" = any($1::uuid[])"#,
                vec![ids],
            )
            .await?,
        };
        let jobs =
            spaces.iter().map(|s| JobItem::new("SharedSpaceFaceMatchAll", json!({ "spaceId": s["id"] }))).collect();
        state.jobs.queue_all(jobs).await?;
    }
    state.jobs.queue(JobItem::new("FaceIdentityMaintenanceAfterRecognition", json!({}))).await?;
    db::execute(
        &state,
        r#"insert into "system_metadata" ("key", "value") values ('facial-recognition-state', $1::jsonb) on conflict ("key") do update set "value" = $1::jsonb"#,
        vec![json!({ "lastRun": last_run }).to_string()],
    )
    .await?;
    Ok(JobStatus::Success)
}

/// the wipe of an admin's forced run, instance wide.
async fn force_reset(state: &AppState) -> anyhow::Result<()> {
    // `unassignFaces`, then `unlinkFacesBySourceType`.
    db::execute(
        state,
        &format!(r#"delete from "face_identity_face" where "assetFaceId" in (select "id" from "asset_face" where "asset_face"."sourceType" = 'machine-learning' and not {})"#, faces::IS_PET),
        vec![],
    )
    .await?;
    db::execute(
        state,
        &format!(
            r#"update "asset_face" set "personGroupId" = null from "asset" where "asset_face"."assetId" = "asset"."id" and "asset_face"."sourceType" = 'machine-learning' and not {}"#,
            faces::IS_PET
        ),
        vec![],
    )
    .await?;
    db::execute(
        state,
        &format!(r#"delete from "face_identity_face" where "assetFaceId" in (select "id" from "asset_face" where "sourceType" = 'machine-learning' and not {})"#, faces::IS_PET),
        vec![],
    )
    .await?;
    faces::cleanup(state).await?;
    vacuum(state).await;
    db::execute(state, r#"delete from "shared_space_person_face" where "personId" not in (select "shared_space_person"."id" from "shared_space_person" where "type" = 'pet')"#, vec![]).await?;
    db::execute(state, r#"delete from "shared_space_person" where "type" != 'pet'"#, vec![]).await?;
    db::execute(
        state,
        r#"delete from "face_identity" where not exists (select 1 as "one" from "person_identity" inner join "person" on "person"."personGroupId" = "person_identity"."personGroupId" where "person_identity"."identityId" = "face_identity"."id") and not exists (select 1 as "one" from "shared_space_person" where "shared_space_person"."identityId" = "face_identity"."id") and not exists (select 1 as "one" from "face_identity_face" where "face_identity_face"."identityId" = "face_identity"."id")"#,
        vec![],
    )
    .await?;
    loop {
        let rows = db::returning(
            state,
            r#"delete from "face_person_verdict" where "id" in (select "id" from "face_person_verdict" where "personGroupId" is null and "spacePersonId" is null and "identityId" is null limit 1000) returning "id""#,
            vec![],
        )
        .await?;
        if rows.len() < 1000 {
            break;
        }
    }
    Ok(())
}

/// the faces on the assets of a cluster group's members, `$1` the cluster group.
const CLUSTER_FACES: &str = r#"select "asset_face"."id" from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId" inner join "user" on "user"."id" = "asset"."ownerId" where "user"."clusterGroupId" = $1::uuid"#;

/// the wipe of a cluster member's forced run: only the faces on that cluster's assets, its members' people
/// and what those faces leave behind, since any member can trigger it.
async fn force_reset_cluster(state: &AppState, cluster: &str) -> anyhow::Result<String> {
    let unlink = format!(
        r#"delete from "face_identity_face" where "assetFaceId" in ({CLUSTER_FACES} and "asset_face"."sourceType" = 'machine-learning' and not {}) returning "identityId""#,
        faces::IS_PET
    );
    let mut identities = db::returning(state, &unlink, vec![cluster.to_owned()]).await?;
    db::execute(
        state,
        &format!(
            r#"update "asset_face" set "personGroupId" = null from "asset" where "asset_face"."assetId" = "asset"."id" and "asset_face"."sourceType" = 'machine-learning' and "asset"."ownerId" in (select "user"."id" from "user" where "user"."clusterGroupId" = $1::uuid) and not {}"#,
            faces::IS_PET
        ),
        vec![cluster.to_owned()],
    )
    .await?;
    identities.extend(db::returning(state, &unlink, vec![cluster.to_owned()]).await?);
    faces::cleanup_cluster(state, cluster).await?;
    vacuum(state).await;
    let space_people = db::returning(
        state,
        &format!(
            r#"delete from "shared_space_person_face" where "personId" not in (select "shared_space_person"."id" from "shared_space_person" where "type" = 'pet') and "assetFaceId" in ({CLUSTER_FACES}) returning "personId""#
        ),
        vec![cluster.to_owned()],
    )
    .await?;
    let ids = |rows: &[Value], key: &str| {
        let ids: std::collections::BTreeSet<&str> = rows.iter().filter_map(|r| r[key].as_str()).collect();
        format!("{{{}}}", ids.into_iter().collect::<Vec<_>>().join(","))
    };
    let spaces = db::rows(
        state,
        r#"select distinct "spaceId" from "shared_space_person" where "id" = any($1::uuid[])"#,
        vec![ids(&space_people, "personId")],
    )
    .await?;
    db::execute(
        state,
        r#"delete from "shared_space_person" where "id" = any($1::uuid[]) and "type" != 'pet' and not exists (select 1 as "one" from "shared_space_person_face" where "shared_space_person_face"."personId" = "shared_space_person"."id")"#,
        vec![ids(&space_people, "personId")],
    )
    .await?;
    db::execute(
        state,
        r#"delete from "face_identity" where "face_identity"."id" = any($1::uuid[]) and not exists (select 1 as "one" from "person_identity" inner join "person" on "person"."personGroupId" = "person_identity"."personGroupId" where "person_identity"."identityId" = "face_identity"."id") and not exists (select 1 as "one" from "shared_space_person" where "shared_space_person"."identityId" = "face_identity"."id") and not exists (select 1 as "one" from "face_identity_face" where "face_identity_face"."identityId" = "face_identity"."id")"#,
        vec![ids(&identities, "identityId")],
    )
    .await?;
    db::execute(
        state,
        &format!(
            r#"delete from "face_person_verdict" where "personGroupId" is null and "spacePersonId" is null and "identityId" is null and "assetFaceId" in ({CLUSTER_FACES})"#
        ),
        vec![cluster.to_owned()],
    )
    .await?;
    Ok(ids(&spaces, "spaceId"))
}

async fn vacuum(state: &AppState) {
    for table in ["asset_face", "person"] {
        let _ = db::execute(state, &format!("VACUUM ANALYZE {table}"), vec![]).await;
        let _ = db::execute(state, &format!("REINDEX TABLE CONCURRENTLY {table}"), vec![]).await;
    }
}

/// `FaceIdentityMaintenanceAfterRecognition`: once recognition drains, identity links catch up.
pub async fn maintenance(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    let c = counts(&state, "facialRecognition", false).await?;
    let n = |k: &str| c.get(k).copied().unwrap_or(0);
    if n("waiting") > 0 || n("delayed") > 0 || n("paused") > 0 || n("active") > 1 {
        state.jobs.queue(JobItem::new("FaceIdentityMaintenanceAfterRecognition", json!({ "delay": 10_000 }))).await?;
        return Ok(JobStatus::Success);
    }
    let queue = state.jobs.queue_handle("peopleBackfill").await?;
    super::queues::remove_dangling(&queue).await;
    let jobs = queue.jobs(&["active", "delayed", "paused", "waiting"], 0, 1000, false).await?;
    if jobs.iter().any(|job| job.name == "FaceIdentityBackfill") {
        return Ok(JobStatus::Skipped);
    }
    state.jobs.queue(JobItem::new("FaceIdentityBackfill", json!({}))).await?;
    Ok(JobStatus::Success)
}

/// `findClosestAccessibleIdentityForFace`: an identity from a shared space the owner sees, when
/// exactly one is close enough.
async fn accessible_identity(
    state: &AppState,
    owner: &str,
    embedding: &str,
    max_distance: f64,
    exclude: Option<&str>,
) -> anyhow::Result<Option<Value>> {
    let probes = imora_core::db::vector::index_probes(&mut state.db(), "face_index")
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let mut db = state.db();
    let mut tx = db.transaction().await?;
    let mut set = Sql::default();
    set.push(&format!("set local vchordrq.probes = {probes}"));
    set.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    let mut sql = Sql::default();
    let (embedding, user, kind, visibility, owner_again) =
        (sql.param(embedding), sql.param(owner), sql.param("person"), sql.param("timeline"), sql.param(owner));
    let exclusion = match exclude {
        Some(identity) => {
            let identity = sql.param(identity);
            format!(
                r#" AND NOT EXISTS (SELECT 1 FROM shared_space_person source_space_person INNER JOIN shared_space_person target_space_person ON target_space_person."spaceId" = source_space_person."spaceId" AND target_space_person."identityId" = shared_space_person."identityId" WHERE source_space_person."identityId" = {identity}::uuid)"#
            )
        }
        None => String::new(),
    };
    let distance = sql.param(js::number_to_string(max_distance));
    sql.push(&format!(
        r#"select coalesce(json_agg(t), '[]')::text from (WITH identity_matches AS (SELECT shared_space_person."identityId" AS "identityId", shared_space_person.type, MIN(face_search.embedding <=> {embedding}::vector)::float8 AS distance FROM shared_space_person INNER JOIN shared_space_member ON shared_space_member."spaceId" = shared_space_person."spaceId" AND shared_space_member."userId" = {user}::uuid AND shared_space_member."showInTimeline" = true INNER JOIN shared_space_person_face ON shared_space_person_face."personId" = shared_space_person.id INNER JOIN asset_face ON asset_face.id = shared_space_person_face."assetFaceId" INNER JOIN asset ON asset.id = asset_face."assetId" INNER JOIN face_search ON face_search."faceId" = asset_face.id WHERE shared_space_person."identityId" IS NOT NULL AND shared_space_person.type = {kind} AND shared_space_person."isHidden" = false AND asset_face."deletedAt" IS NULL AND asset_face."isVisible" = true AND asset."deletedAt" IS NULL AND asset."isOffline" = false AND asset.visibility = {visibility}::asset_visibility_enum AND NOT EXISTS (SELECT 1 FROM person existing_person INNER JOIN person_identity ON person_identity."personGroupId" = existing_person."personGroupId" WHERE existing_person."ownerId" = {owner_again}::uuid AND person_identity."identityId" = shared_space_person."identityId"){exclusion} GROUP BY shared_space_person."identityId", shared_space_person.type) SELECT "identityId", type, distance FROM identity_matches WHERE distance <= {distance}::float8 ORDER BY distance LIMIT 2) t"#
    ));
    let rows = sql.try_text_rows(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    tx.commit().await?;
    let text = rows.into_iter().next().and_then(|r| r.into_iter().next()).flatten();
    let matches: Vec<Value> = serde_json::from_str(text.as_deref().unwrap_or("[]"))?;
    Ok(if matches.len() == 1 { matches.into_iter().next() } else { None })
}

/// `queueSharedSpaceFaceMatchesForAsset`.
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

/// `replaceFaceIdentity(personId, faceId, source)`, the identity id back.
async fn place(state: &AppState, person: &str, face: &str, source: &str) -> anyhow::Result<Uuid> {
    let mut db = state.db();
    let identity =
        imora_people::edit::ensure_identity(&mut db, person.parse()?).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    imora_people::edit::replace_face_identity(&mut db, face.parse()?, identity, source)
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    Ok(identity)
}

/// `FacialRecognition`.
pub async fn recognize(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    db::with_lock(&state, LOCK, recognize_locked(state.clone(), data)).await
}

async fn recognize_locked(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !faces::enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let id = data["id"].as_str().unwrap_or_default();
    let deferred = data.get("deferred").and_then(Value::as_bool) == Some(true);
    let skip_space_match = data.get("skipSharedSpaceMatch").and_then(Value::as_bool) == Some(true);
    let rows = db::rows(
        &state,
        r#"select "asset_face"."id", "asset_face"."assetId", "asset_face"."personGroupId", "asset_face"."sourceType", (select to_json(obj) from (select "asset"."ownerId", "asset"."visibility", "asset"."fileCreatedAt", "user"."clusterGroupId" from "asset" inner join "user" on "user"."id" = "asset"."ownerId" where "asset"."id" = "asset_face"."assetId") as obj) as "asset", (select to_json(obj) from (select "face_search"."faceId", "face_search"."embedding"::text as "embedding" from "face_search" where "face_search"."faceId" = "asset_face"."id") as obj) as "faceSearch" from "asset_face" where "asset_face"."id" = $1::uuid and "asset_face"."deletedAt" is null"#,
        vec![id.to_owned()],
    )
    .await?;
    let Some(face) = rows.into_iter().next().filter(|f| !f["asset"].is_null()) else {
        tracing::warn!("Face {id} not found");
        return Ok(JobStatus::Failed);
    };
    if face["sourceType"] != "machine-learning" {
        tracing::warn!("Skipping face {id} due to source {}", face["sourceType"].as_str().unwrap_or_default());
        return Ok(JobStatus::Skipped);
    }
    let Some(embedding) = face["faceSearch"]["embedding"].as_str().filter(|e| !e.is_empty()).map(str::to_string) else {
        tracing::warn!("Face {id} does not have an embedding");
        return Ok(JobStatus::Failed);
    };
    let asset_id = face["assetId"].as_str().unwrap_or_default().to_string();
    if let Some(group) = face["personGroupId"].as_str() {
        tracing::debug!("Face {id} already has a person assigned");
        place(&state, group, id, "owner-person").await?;
        if !skip_space_match {
            queue_space_matches(&state, &asset_id).await?;
        }
        return Ok(JobStatus::Skipped);
    }

    let owner = face["asset"]["ownerId"].as_str().unwrap_or_default().to_string();
    let cluster = face["asset"]["clusterGroupId"].as_str().unwrap_or_default().to_string();
    let created = face["asset"]["fileCreatedAt"]
        .as_str()
        .and_then(|t| t.parse::<jiff::Timestamp>().ok())
        .map(js::iso)
        .unwrap_or_default();
    let (max_distance, min_faces) = recognition_config(&config);
    let matches = search_faces(
        &state,
        FaceScope::Cluster(&cluster),
        &embedding,
        max_distance,
        min_faces,
        FaceSearch { min_birth_date: Some(&created), ..Default::default() },
    )
    .await?;
    tracing::debug!("Face {id} has {} matches", matches.len());

    let mut group = matches.iter().find_map(|m| m["personGroupId"].as_str().map(str::to_string));
    let accessible = if group.is_some() {
        None
    } else {
        accessible_identity(&state, &owner, &embedding, max_distance, None).await?
    };
    let only_self = min_faces > 1 && matches.len() <= 1 && accessible.is_none();
    if only_self && !skip_space_match {
        tracing::debug!("Face {id} only matched the face itself, skipping");
        return Ok(JobStatus::Skipped);
    }
    let is_core =
        (matches.len() as i64 >= min_faces || accessible.is_some()) && face["asset"]["visibility"] == "timeline";
    if !is_core && !deferred {
        tracing::debug!("Deferring non-core face {id} for later processing");
        let data = if skip_space_match {
            json!({ "id": id, "deferred": true, "skipSharedSpaceMatch": true })
        } else {
            json!({ "id": id, "deferred": true })
        };
        state.jobs.queue(JobItem::new("FacialRecognition", data)).await?;
        return Ok(JobStatus::Skipped);
    }
    if only_self {
        tracing::debug!("Face {id} only matched the face itself, skipping");
        return Ok(JobStatus::Skipped);
    }
    if group.is_none() {
        let with_person = search_faces(
            &state,
            FaceScope::Cluster(&cluster),
            &embedding,
            max_distance,
            1,
            FaceSearch { has_person: Some(true), min_birth_date: Some(&created), ..Default::default() },
        )
        .await?;
        group = with_person.first().and_then(|m| m["personGroupId"].as_str()).map(str::to_string);
    }
    if group.is_none() && is_core {
        let created_group = db::returning(
            &state,
            r#"insert into "person_group" ("clusterGroupId") select "user"."clusterGroupId" from "user" where "user"."id" = $1::uuid returning *"#,
            vec![owner.clone()],
        )
        .await?;
        group = created_group.first().and_then(|g| g["id"].as_str()).map(str::to_string);
        tracing::info!("Created person group {} for face {id}", group.clone().unwrap_or_default());
    }

    let Some(group) = group else {
        tracing::debug!("Face {id} did not resolve to a person, skipping shared-space face matching");
        return Ok(JobStatus::Skipped);
    };
    let person = db::rows(
        &state,
        r#"select "person".* from "person" where "person"."personGroupId" = $1::uuid and "person"."ownerId" = $2::uuid"#,
        vec![group.clone(), owner.clone()],
    )
    .await?;
    let created_person = person.is_empty();
    if created_person {
        db::execute(
            &state,
            r#"insert into "person" ("ownerId", "faceAssetId", "personGroupId") values ($1::uuid, $2::uuid, $3::uuid)"#,
            vec![owner.clone(), id.to_owned(), group.clone()],
        )
        .await?;
        tracing::info!("Created person for face {id} in group {group}");
        state
            .jobs
            .queue(JobItem::new("PersonGenerateThumbnail", json!({ "ownerId": owner, "personGroupId": group })))
            .await?;
    }
    db::execute(
        &state,
        r#"update "asset_face" set "personGroupId" = $1::uuid from "asset" where "asset_face"."assetId" = "asset"."id" and "asset_face"."id" in ($2::uuid)"#,
        vec![group.clone(), id.to_owned()],
    )
    .await?;
    let source_identity = place(&state, &group, id, "owner-person").await?;
    // `mergeWithAccessibleSharedIdentity`, shared spaces imora does not serve.
    let match_found = match (created_person, accessible) {
        (true, Some(found)) => Some(found),
        _ => accessible_identity(&state, &owner, &embedding, max_distance, Some(&source_identity.to_string())).await?,
    };
    if let Some(found) = match_found
        && found["identityId"].as_str() != Some(source_identity.to_string().as_str())
    {
        anyhow::bail!("merging with a shared space identity is not supported yet: {found}");
    }

    if skip_space_match {
        return Ok(JobStatus::Success);
    }
    queue_space_matches(&state, &asset_id).await?;
    Ok(JobStatus::Success)
}
