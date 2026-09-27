//! gallery's `OcrService`: text read from previews by the machine learning server, stored with
//! its boxes and as search tokens.

use std::path::Path;

use serde_json::{Value, json};

use super::{JobItem, db, smart_search, worker::JobStatus};
use crate::{db::raw::Sql, exif::js_number_string, search::builder::tokenize_for_search, state::AppState};

/// `isOcrEnabled`.
fn enabled(config: &Value) -> bool {
    let flag = |p: &str| config.pointer(p).and_then(Value::as_bool) == Some(true);
    flag("/machineLearning/enabled") && flag("/machineLearning/ocr/enabled")
}

/// `OcrQueueAll`.
pub async fn queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let force = data.get("force").and_then(Value::as_bool) == Some(true);
    if force {
        db::execute(&state, r#"truncate "asset_ocr""#, vec![]).await?;
        db::execute(&state, r#"truncate "ocr_search""#, vec![]).await?;
    }
    let sql = if force {
        r#"select "asset"."id" from "asset" where "asset"."deletedAt" is null and "asset"."visibility" != 'hidden'"#
    } else {
        r#"select "asset"."id" from "asset" inner join "asset_job_status" on "asset_job_status"."assetId" = "asset"."id" where "asset_job_status"."ocrAt" is null and "asset"."deletedAt" is null and "asset"."visibility" != 'hidden'"#
    };
    let rows = db::rows(&state, sql, vec![]).await?;
    for batch in rows.chunks(1000) {
        let jobs = batch.iter().map(|row| JobItem::new("Ocr", json!({ "id": row["id"] }))).collect();
        state.jobs.queue_all(jobs).await?;
    }
    Ok(JobStatus::Success)
}

fn at(list: &Value, index: usize) -> Value {
    list.as_array().and_then(|l| l.get(index)).cloned().unwrap_or(Value::Null)
}

/// `Ocr`.
pub async fn ocr(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let id = data["id"].as_str().unwrap_or_default();
    let rows = db::rows(
        &state,
        r#"select "asset"."visibility", (select "asset_file"."path" from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" = 'preview' and "asset_file"."isEdited" = false) as "previewFile" from "asset" where "asset"."id" = $1::uuid"#,
        vec![id.to_owned()],
    )
    .await?;
    let Some(asset) = rows.into_iter().next() else { return Ok(JobStatus::Failed) };
    let Some(preview) = asset["previewFile"].as_str() else { return Ok(JobStatus::Failed) };
    if asset["visibility"] == "hidden" {
        return Ok(JobStatus::Skipped);
    }

    let options = &config["machineLearning"]["ocr"];
    let entries = json!({
        "ocr": {
            "detection": { "modelName": options["modelName"], "options": { "minScore": options["minDetectionScore"], "maxResolution": options["maxResolution"] } },
            "recognition": { "modelName": options["modelName"], "options": { "minScore": options["minRecognitionScore"] } },
        }
    });
    let bytes = tokio::fs::read(Path::new(preview)).await?;
    let response = state
        .machine_learning
        .predict(&smart_search::urls(&config), &entries, crate::search::ml::Payload::Image(bytes), None)
        .await?;
    let result = &response["ocr"];
    let texts = result["text"].as_array().cloned().unwrap_or_default();

    let mut sql = Sql::default();
    let asset_param = sql.param(id);
    let mut ctes = vec![format!(r#""deleted_ocr" as (delete from "asset_ocr" where "assetId" = {asset_param}::uuid)"#)];
    let mut tokens = Vec::new();
    if texts.is_empty() {
        let again = sql.param(id);
        ctes.push(format!(r#""deleted_search" as (delete from "ocr_search" where "assetId" = {again}::uuid)"#));
    } else {
        let mut values = Vec::new();
        for (i, text) in texts.iter().enumerate() {
            let raw = text.as_str().unwrap_or_default();
            let mut row = vec![format!("{}::uuid", sql.param(id))];
            for k in 0..8 {
                let value = at(&result["box"], i * 8 + k);
                row.push(format!("{}::real", sql.param(js_number_string(value.as_f64().unwrap_or(f64::NAN)))));
            }
            for list in ["boxScore", "textScore"] {
                let value = at(&result[list], i);
                row.push(format!("{}::real", sql.param(js_number_string(value.as_f64().unwrap_or(f64::NAN)))));
            }
            row.push(sql.param(raw));
            values.push(format!("({})", row.join(", ")));
            tokens.extend(tokenize_for_search(raw));
        }
        ctes.push(format!(
            r#""inserted_ocr" as (insert into "asset_ocr" ("assetId", "x1", "y1", "x2", "y2", "x3", "y3", "x4", "y4", "boxScore", "textScore", "text") values {})"#,
            values.join(", ")
        ));
        let (search_asset, search_text) = (sql.param(id), sql.param(tokens.join(" ")));
        ctes.push(format!(
            r#""inserted_search" as (insert into "ocr_search" ("assetId", "text") values ({search_asset}::uuid, {search_text}) on conflict ("assetId") do update set "text" = "excluded"."text")"#
        ));
    }
    sql.push(&format!(r#"with {} select 1 as "dummy""#, ctes.join(", ")));
    sql.try_execute(&mut state.db()).await.map_err(|e| anyhow::anyhow!(e))?;

    db::execute(
        &state,
        r#"insert into "asset_job_status" ("assetId", "ocrAt") values ($1::uuid, $2::timestamptz) on conflict ("assetId") do update set "ocrAt" = "excluded"."ocrAt""#,
        vec![id.to_owned(), crate::dto::iso(jiff::Timestamp::now())],
    )
    .await?;
    tracing::debug!("Processed {} OCR result(s) for {id}", texts.len());
    Ok(JobStatus::Success)
}
