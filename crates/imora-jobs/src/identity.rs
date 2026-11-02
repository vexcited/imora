//! gallery's `FaceIdentityBackfill`: every person gets an identity, every face a link to its
//! person's identity, and links that drifted are repaired. the shared space half only has work
//! when spaces exist, which imora does not serve yet.

use serde_json::{Value, json};

use super::{JobItem, db, worker::JobStatus};
use imora_core::{person_sidecar, state::AppState};

const CHUNK: usize = 1000;
const MAX_CONTINUATIONS: i64 = 5;
const CENTROID_SAMPLE: i64 = 200;
const REPAIR_MAX_DISTANCE: f64 = 0.5;

/// shared spaces exist, so the space half of the backfill would have work.
async fn spaces_exist(state: &AppState) -> anyhow::Result<bool> {
    let rows = db::rows(state, r#"select exists (select 1 from "shared_space") as "exists""#, vec![]).await?;
    Ok(rows.first().and_then(|r| r["exists"].as_bool()) == Some(true))
}

fn ids(rows: &[Value]) -> Vec<String> {
    rows.iter().filter_map(|r| r["id"].as_str().map(str::to_string)).collect()
}

fn uuid_list(list: &[String]) -> String {
    format!("{{{}}}", list.join(","))
}

async fn ensure_identity(state: &AppState, person: &str) -> anyhow::Result<String> {
    let identity = imora_people::edit::ensure_identity(&mut state.db(), person.parse()?)
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    Ok(identity.to_string())
}

/// `realignFacesToPersonIdentity`, manual placements keep their source.
async fn realign(state: &AppState, person: &str, faces: &[String]) -> anyhow::Result<()> {
    if faces.is_empty() {
        return Ok(());
    }
    let identity = ensure_identity(state, person).await?;
    db::execute(
        state,
        r#"update "face_identity_face" set "identityId" = $1::uuid, "source" = CASE WHEN "face_identity_face"."source" = 'manual' THEN 'manual' ELSE 'backfill' END where "assetFaceId" = any($2::uuid[])"#,
        vec![identity, uuid_list(faces)],
    )
    .await?;
    Ok(())
}

const VISIBLE_FACE: &str =
    r#""asset_face"."deletedAt" is null and "asset_face"."isVisible" = true and "asset"."deletedAt" is null"#;

/// `filterFacesResemblingPerson`: faces close enough to the target person's centroid, or unassessable.
async fn resembling(state: &AppState, target: &str, faces: &[String]) -> anyhow::Result<Vec<String>> {
    if faces.is_empty() {
        return Ok(vec![]);
    }
    let rows = db::rows(
        state,
        &format!(
            r#"WITH target_centroid AS (SELECT grouped."group_key" AS "group_key", array_agg(grouped.v ORDER BY grouped.idx)::real[]::vector AS centroid FROM (SELECT sampled."group_key" AS "group_key", dims.idx AS idx, avg(dims.val) AS v FROM (SELECT 'target' AS "group_key", target_search.embedding AS embedding FROM (SELECT asset_face.id FROM asset_face WHERE asset_face."personGroupId" = $1::uuid AND asset_face."deletedAt" IS NULL AND asset_face."isVisible" = true LIMIT {CENTROID_SAMPLE}) AS target_face INNER JOIN face_search AS target_search ON target_search."faceId" = target_face.id) AS sampled, LATERAL unnest(sampled.embedding::real[]) WITH ORDINALITY AS dims(val, idx) GROUP BY sampled."group_key", dims.idx) AS grouped GROUP BY grouped."group_key") SELECT candidate.id AS id FROM asset_face AS candidate LEFT JOIN face_search AS candidate_search ON candidate_search."faceId" = candidate.id LEFT JOIN target_centroid ON true WHERE candidate.id = any($2::uuid[]) AND (candidate_search.embedding IS NULL OR target_centroid.centroid IS NULL OR (target_centroid.centroid <=> candidate_search.embedding) <= {REPAIR_MAX_DISTANCE})"#
        ),
        vec![target.to_owned(), uuid_list(faces)],
    )
    .await?;
    Ok(ids(&rows))
}

async fn faces_for_identity(state: &AppState, group: &str, owner: &str, identity: &str) -> anyhow::Result<Vec<String>> {
    let rows = db::rows(
        state,
        &format!(
            r#"select "asset_face"."id" from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId" inner join "face_identity_face" on "face_identity_face"."assetFaceId" = "asset_face"."id" where "asset_face"."personGroupId" = $1::uuid and "asset_face"."ownerId" = $3::uuid and "face_identity_face"."identityId" = $2::uuid and {VISIBLE_FACE}"#
        ),
        vec![group.to_owned(), identity.to_owned(), owner.to_owned()],
    )
    .await?;
    Ok(ids(&rows))
}

/// the personal half of a page for one group: its identity, shared by every owner's person in it, links
/// for unlinked faces, then repairs of drifted links, owner by owner.
async fn backfill_group(state: &AppState, group: &str, owners: &[String]) -> anyhow::Result<()> {
    let unlinked = db::rows(
        state,
        &format!(
            r#"select "asset_face"."id" from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId" left join "face_identity_face" on "face_identity_face"."assetFaceId" = "asset_face"."id" where "asset_face"."personGroupId" = $1::uuid and {VISIBLE_FACE} and "face_identity_face"."assetFaceId" is null"#
        ),
        vec![group.to_owned()],
    )
    .await?;
    let identity = ensure_identity(state, group).await?;
    for face in ids(&unlinked) {
        imora_people::edit::replace_face_identity(&mut state.db(), face.parse()?, identity.parse()?, "backfill")
            .await
            .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    }
    for owner in owners {
        repair_owner(state, group, owner, &identity).await?;
    }
    // `repairRemainingPersonalIdentityFaceLinks`.
    let mismatched = db::rows(
        state,
        &format!(
            r#"select "asset_face"."id" from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId" inner join "face_identity_face" on "face_identity_face"."assetFaceId" = "asset_face"."id" where "asset_face"."personGroupId" = $1::uuid and "face_identity_face"."identityId" != $2::uuid and {VISIBLE_FACE}"#
        ),
        vec![group.to_owned(), identity.clone()],
    )
    .await?;
    if !mismatched.is_empty() {
        db::execute(
            state,
            r#"insert into "face_identity_face" ("assetFaceId", "identityId", "source", "confidence") select "asset_face"."id" as "assetFaceId", $1::uuid as "identityId", 'backfill' as "source", null as "confidence" from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId" left join "face_identity_face" on "face_identity_face"."assetFaceId" = "asset_face"."id" where "asset_face"."personGroupId" = $2::uuid and "asset_face"."deletedAt" is null and "asset_face"."isVisible" = true and "asset"."deletedAt" is null and ("face_identity_face"."identityId" is null or "face_identity_face"."identityId" != $1::uuid) on conflict ("assetFaceId") do update set "identityId" = $1::uuid, "source" = CASE WHEN "face_identity_face"."source" = 'manual' THEN 'manual' ELSE 'backfill' END, "confidence" = null"#,
            vec![identity, group.to_owned()],
        )
        .await?;
    }
    Ok(())
}

/// `repairPersonalIdentityAssignments` for one owner: faces on their assets linked to another identity move to
/// their person on it when they resemble it, or take this group's identity.
async fn repair_owner(state: &AppState, group: &str, owner: &str, identity: &str) -> anyhow::Result<()> {
    let groups = db::rows(
        state,
        &format!(
            r#"select "face_identity_face"."identityId" from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId" inner join "face_identity_face" on "face_identity_face"."assetFaceId" = "asset_face"."id" where "asset_face"."personGroupId" = $1::uuid and "asset_face"."ownerId" = $3::uuid and {VISIBLE_FACE} and "face_identity_face"."identityId" != $2::uuid group by "face_identity_face"."identityId""#
        ),
        vec![group.to_owned(), identity.to_owned(), owner.to_owned()],
    )
    .await?;
    for row in groups {
        let other = row["identityId"].as_str().unwrap_or_default().to_string();
        let target = db::rows(
            state,
            r#"select "person"."personGroupId" from "person" inner join "person_identity" on "person_identity"."personGroupId" = "person"."personGroupId" where "person"."ownerId" = $1::uuid and "person_identity"."identityId" = $2::uuid and "person"."personGroupId" != $3::uuid order by "person"."createdAt", "person"."personGroupId" limit 1"#,
            vec![owner.to_owned(), other.clone(), group.to_owned()],
        )
        .await?;
        let candidates = faces_for_identity(state, group, owner, &other).await?;
        let Some(target) = target.first().and_then(|t| t["personGroupId"].as_str()).map(str::to_string) else {
            realign(state, group, &candidates).await?;
            continue;
        };
        if candidates.is_empty() {
            continue;
        }
        let moving = resembling(state, &target, &candidates).await?;
        let blocked: Vec<String> = candidates.iter().filter(|c| !moving.contains(c)).cloned().collect();
        realign(state, group, &blocked).await?;
        if moving.is_empty() {
            continue;
        }
        db::execute(
            state,
            r#"update "asset_face" set "personGroupId" = $1::uuid where "personGroupId" = $2::uuid and "ownerId" = $4::uuid and "id" = any($3::uuid[])"#,
            vec![target, group.to_owned(), uuid_list(&moving), owner.to_owned()],
        )
        .await?;
    }
    Ok(())
}

/// `getBackfillWork`, personal work only; space work needs spaces.
async fn personal_work(state: &AppState) -> anyhow::Result<bool> {
    let rows = db::rows(
        state,
        &format!(
            r#"SELECT (EXISTS (SELECT 1 FROM person WHERE {identity} IS NULL) OR EXISTS (SELECT 1 FROM asset_face INNER JOIN asset ON asset.id = asset_face."assetId" LEFT JOIN face_identity_face ON face_identity_face."assetFaceId" = asset_face.id WHERE asset_face."personGroupId" IS NOT NULL AND asset_face."deletedAt" IS NULL AND asset_face."isVisible" = true AND asset."deletedAt" IS NULL AND face_identity_face."assetFaceId" IS NULL) OR EXISTS (SELECT 1 FROM asset_face INNER JOIN asset ON asset.id = asset_face."assetId" INNER JOIN person ON person."personGroupId" = asset_face."personGroupId" INNER JOIN face_identity_face ON face_identity_face."assetFaceId" = asset_face.id WHERE asset_face."personGroupId" IS NOT NULL AND asset_face."deletedAt" IS NULL AND asset_face."isVisible" = true AND asset."deletedAt" IS NULL AND {identity} IS DISTINCT FROM face_identity_face."identityId")) AS "work""#,
            identity = person_sidecar::identity_id("person")
        ),
        vec![],
    )
    .await?;
    Ok(rows.first().and_then(|r| r["work"].as_bool()) == Some(true))
}

/// `FaceIdentityBackfill`.
pub async fn backfill(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    if spaces_exist(&state).await? {
        anyhow::bail!("face identity backfill with shared spaces is not supported yet");
    }
    let stage = data.get("stage").and_then(Value::as_str).unwrap_or("person").to_string();
    let cursor = data.get("cursor").and_then(Value::as_str).map(str::to_string);
    let continuation_id = data.get("continuationId").and_then(Value::as_str).map(str::to_string);
    let continuation_count = data.get("continuationCount").cloned();

    if stage == "person" {
        let (filter, params) = match &cursor {
            Some(cursor) => (r#" where "personGroupId" > $1::uuid"#, vec![cursor.clone()]),
            None => ("", vec![]),
        };
        let groups = db::rows(
            &state,
            &format!(
                r#"select "personGroupId", array_agg("ownerId" order by "ownerId") as "ownerIds" from "person"{filter} group by "personGroupId" order by "personGroupId" limit {}"#,
                CHUNK + 1
            ),
            params,
        )
        .await?;
        let page = &groups[..groups.len().min(CHUNK)];
        for group in page {
            let owners: Vec<String> = group["ownerIds"]
                .as_array()
                .map(|o| o.iter().filter_map(|o| o.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            backfill_group(&state, group["personGroupId"].as_str().unwrap_or_default(), &owners).await?;
        }
        if groups.len() > CHUNK
            && let Some(next) = page.last().and_then(|p| p["personGroupId"].as_str())
        {
            let mut data = json!({ "stage": "person", "cursor": next });
            if let Some(count) = &continuation_count {
                data["continuationCount"] = count.clone();
            }
            state.jobs.queue(JobItem::new("FaceIdentityBackfill", data)).await?;
            return Ok(JobStatus::Success);
        }
    }
    // the space person page is empty without spaces.

    if personal_work(&state).await? {
        let passes = continuation_count.as_ref().and_then(Value::as_i64).unwrap_or(0);
        if passes >= MAX_CONTINUATIONS {
            tracing::error!(
                "Face identity backfill still reports work after {passes} continuation passes — stopping to prevent an endless re-queue loop"
            );
            return Ok(JobStatus::Success);
        }
        let next = if continuation_id.as_deref() == Some("a") { "b" } else { "a" };
        state
            .jobs
            .queue(JobItem::new(
                "FaceIdentityBackfill",
                json!({ "continuationId": next, "continuationCount": passes + 1 }),
            ))
            .await?;
        return Ok(JobStatus::Success);
    }

    let pending = db::rows(
        &state,
        r#"select "spaceId", "assetId", "updatedAt", "updateId" from "shared_space_face_match_backfill_target" order by "spaceId", "assetId""#,
        vec![],
    )
    .await?;
    if !pending.is_empty() {
        anyhow::bail!("face identity backfill with shared space targets is not supported yet");
    }
    state.jobs.queue(JobItem::new("SharedSpacePersonMetadataBackfill", json!({}))).await?;
    let config = db::config(&state).await?;
    if suggestions_enabled(&config) {
        state.jobs.queue(JobItem::new("PersonSuggestionScanQueueAll", json!({}))).await?;
        state.jobs.queue(JobItem::new("SpacePersonSuggestionScanQueueAll", json!({}))).await?;
    }
    Ok(JobStatus::Success)
}

/// `isFaceSuggestionEnabled`, gated on recognition alone since suggestions never call the model.
pub fn suggestions_enabled(config: &Value) -> bool {
    let recognition = &config["machineLearning"]["facialRecognition"];
    recognition["enabled"] == true
        && recognition["suggestions"]["enabled"] == true
        && recognition["suggestions"]["maxDistance"].as_f64().unwrap_or(0.0)
            > recognition["maxDistance"].as_f64().unwrap_or(0.0)
}
