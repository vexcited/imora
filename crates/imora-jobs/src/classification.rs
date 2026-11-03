//! the fork's auto classification: clip embeddings compared to each category's prompts, matches
//! tagged `Auto/<category>` and, for some categories, archived.

use serde_json::{Value, json};

use super::{JobItem, db, faces, recognition, smart_search, tags, worker::JobStatus};
use imora_core::state::AppState;
use imora_js as js;

/// `AssetClassifyQueueAll`.
pub async fn queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if config.pointer("/classification/enabled").and_then(Value::as_bool) != Some(true) {
        return Ok(JobStatus::Skipped);
    }
    if data.get("force").and_then(Value::as_bool) == Some(true) {
        db::execute(
            &state,
            r#"update "asset_job_status_gallery" set "classifiedAt" = null where "classifiedAt" is not null"#,
            vec![],
        )
        .await?;
    }
    let rows = db::rows(
        &state,
        r#"select "a"."id", "a"."ownerId" from "asset_job_status" as "ajs" inner join "asset" as "a" on "a"."id" = "ajs"."assetId" inner join "smart_search" as "ss" on "ss"."assetId" = "a"."id" left join "asset_job_status_gallery" as "ajsg" on "ajsg"."assetId" = "a"."id" where "ajsg"."classifiedAt" is null"#,
        vec![],
    )
    .await?;
    for batch in rows.chunks(1000) {
        let jobs = batch.iter().map(|row| JobItem::new("AssetClassify", json!({ "id": row["id"] }))).collect();
        state.jobs.queue_all(jobs).await?;
    }
    Ok(JobStatus::Success)
}

async fn set_classified(state: &AppState, id: &str) -> anyhow::Result<()> {
    db::execute(
        state,
        r#"insert into "asset_job_status_gallery" ("assetId", "classifiedAt") select "asset"."id", $1::timestamptz from "asset" where "asset"."id" = $2::uuid on conflict ("assetId") do update set "classifiedAt" = "excluded"."classifiedAt""#,
        vec![js::iso(jiff::Timestamp::now()), id.to_owned()],
    )
    .await?;
    Ok(())
}

/// `parseEmbedding`, the vector's text as numbers.
fn parse_embedding(raw: &str) -> Vec<f64> {
    raw.replace(['[', ']'], "").split(',').map(|v| v.trim().parse().unwrap_or(f64::NAN)).collect()
}

fn cosine(a: &[f64], b: &[f64]) -> f64 {
    let (mut dot, mut norm_a, mut norm_b) = (0.0, 0.0, 0.0);
    for (i, x) in a.iter().enumerate() {
        let y = b.get(i).copied().unwrap_or(f64::NAN);
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    dot / (norm_a.sqrt() * norm_b.sqrt())
}

/// the categories whose face rule this asset does not trip.
async fn eligible(state: &AppState, config: &Value, categories: Vec<Value>, id: &str) -> anyhow::Result<Vec<Value>> {
    let rule = |c: &Value| c["faceExclusion"].as_str().unwrap_or("off").to_string();
    if categories.iter().all(|c| rule(c) == "off") {
        return Ok(categories);
    }
    if !faces::enabled(config) {
        return Ok(categories.into_iter().filter(|c| rule(c) == "off").collect());
    }
    recognition::wait_for_completion(state, &["faceDetection", "facialRecognition"], None).await?;
    let summary = db::rows(
        state,
        r#"select count(*) > 0 as "hasAssignedFace", count(*) filter (where btrim("person"."name") != '') > 0 as "hasNamedPerson", count(*) filter (where btrim("person"."name") != '' and "person"."isHidden" is false) > 0 as "hasNamedVisiblePerson" from "asset_face" inner join "person" on "person"."personGroupId" = "asset_face"."personGroupId" and "person"."ownerId" = "asset_face"."ownerId" where "asset_face"."assetId" = $1::uuid and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true and "asset_face"."personGroupId" is not null and not exists (select from "person_pet" where "person_pet"."personGroupId" = "person"."personGroupId")"#,
        vec![id.to_owned()],
    )
    .await?;
    let summary = summary.into_iter().next().unwrap_or(Value::Null);
    let has = |key: &str| summary[key].as_bool() == Some(true);
    Ok(categories
        .into_iter()
        .filter(|c| match rule(c).as_str() {
            "any_assigned_face" => !has("hasAssignedFace"),
            "named_people" => !has("hasNamedPerson"),
            "named_visible_people" => !has("hasNamedVisiblePerson"),
            _ => true,
        })
        .collect())
}

/// `AssetClassify`.
pub async fn classify(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let id = data["id"].as_str().unwrap_or_default();
    let assets =
        db::rows(&state, r#"select "asset".* from "asset" where "asset"."id" = $1::uuid limit 1"#, vec![id.to_owned()])
            .await?;
    let Some(asset) = assets.into_iter().next() else { return Ok(JobStatus::Failed) };
    let config = db::config(&state).await?;
    if config.pointer("/classification/enabled").and_then(Value::as_bool) != Some(true) {
        return Ok(JobStatus::Skipped);
    }
    let embedding = db::rows(
        &state,
        r#"select "embedding"::text as "embedding" from "smart_search" where "assetId" = $1::uuid"#,
        vec![id.to_owned()],
    )
    .await?;
    let Some(embedding) = embedding.first().and_then(|r| r["embedding"].as_str()).map(str::to_string) else {
        return Ok(JobStatus::Skipped);
    };
    let categories: Vec<Value> = config["classification"]["categories"]
        .as_array()
        .map(|list| list.iter().filter(|c| c["enabled"] == true).cloned().collect())
        .unwrap_or_default();
    if categories.is_empty() {
        set_classified(&state, id).await?;
        return Ok(JobStatus::Skipped);
    }
    let categories = eligible(&state, &config, categories, id).await?;
    if categories.is_empty() {
        set_classified(&state, id).await?;
        return Ok(JobStatus::Skipped);
    }

    let asset_embedding = parse_embedding(&embedding);
    let model =
        config.pointer("/machineLearning/clip/modelName").and_then(Value::as_str).unwrap_or_default().to_string();
    let servers = smart_search::servers(&config);
    let owner = asset["ownerId"].as_str().unwrap_or_default().to_string();
    let mut archive = false;
    for category in &categories {
        let mut best = -1.0;
        for prompt in category["prompts"].as_array().cloned().unwrap_or_default() {
            let prompt = prompt.as_str().unwrap_or_default();
            let raw = state
                .machine_learning
                .encode_text(&servers, &model, prompt, None)
                .await
                .map_err(|e| anyhow::anyhow!("{e:?}"))?;
            let similarity = cosine(&asset_embedding, &parse_embedding(&raw));
            if similarity > best {
                best = similarity;
            }
        }
        if best >= category["similarity"].as_f64().unwrap_or(f64::INFINITY) {
            let name = category["name"].as_str().unwrap_or_default();
            let leaves = tags::upsert_tags(&state, &owner, &[format!("Auto/{name}")]).await?;
            let tag = leaves.first().ok_or_else(|| anyhow::anyhow!("no tag created"))?;
            db::execute(
                &state,
                r#"insert into "tag_asset" ("tagId", "assetId") values ($1::uuid, $2::uuid) on conflict do nothing"#,
                vec![tag.clone(), id.to_owned()],
            )
            .await?;
            if category["action"] == "tag_and_archive" {
                archive = true;
            }
        }
    }
    if archive && asset["visibility"] == "timeline" {
        db::execute(
            &state,
            r#"update "asset" set "visibility" = 'archive' where "id" = any($1::uuid[])"#,
            vec![format!("{{{id}}}")],
        )
        .await?;
    }
    set_classified(&state, id).await?;
    Ok(JobStatus::Success)
}
