use std::{path::PathBuf, sync::LazyLock};

use regex::Regex;
use serde_json::{Value, json};

use super::{JobItem, db, worker::JobStatus};
use imora_assets::cleanup::{QUALITY_VERSION, SCREENSHOT_VERSION};
use imora_core::{db::raw::Sql, state::AppState};

const ANALYSIS_SIZE: i32 = 512;
/// `DatabaseLock.CleanupQualityRerun`.
const RERUN_LOCK: i64 = 870;

static SCREENSHOT_PATTERNS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        "(?i)(screen ?shot|screen recording|bildschirmfoto|capture d.écran|schermafbeelding|captura de pantalla|截屏|スクリーンショット)",
    )
    .unwrap()
});

/// `laplacianVariance`: the variance of the 4 neighbour laplacian over the inner pixels.
pub fn laplacian_variance(pixels: &[u8], width: usize, height: usize) -> f64 {
    if width < 3 || height < 3 {
        return 0.0;
    }
    let (mut sum, mut sum_sq, mut n) = (0.0f64, 0.0f64, 0.0f64);
    for y in 1..height - 1 {
        let row = y * width;
        for x in 1..width - 1 {
            let i = row + x;
            let v = i32::from(pixels[i - width])
                + i32::from(pixels[i + width])
                + i32::from(pixels[i - 1])
                + i32::from(pixels[i + 1])
                - 4 * i32::from(pixels[i]);
            let v = f64::from(v);
            sum += v;
            sum_sq += v * v;
            n += 1.0;
        }
    }
    let mean = sum / n;
    (sum_sq / n - mean * mean).max(0.0)
}

/// `exposureStats`: the mean grey level, and the shares of pixels clipped dark and bright.
pub fn exposure_stats(pixels: &[u8]) -> (f64, f64, f64) {
    if pixels.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let (mut sum, mut dark, mut bright) = (0.0f64, 0.0f64, 0.0f64);
    for &v in pixels {
        sum += f64::from(v);
        if v <= 8 {
            dark += 1.0;
        } else if v >= 247 {
            bright += 1.0;
        }
    }
    let n = pixels.len() as f64;
    (sum / n, dark / n, bright / n)
}

/// `isScreenshotCandidate`: a screenshot by its name, or a png or a very long image without a camera.
pub fn is_screenshot_candidate(
    original_file_name: &str,
    mime_type: &str,
    make: Option<&str>,
    model: Option<&str>,
    width: Option<i64>,
    height: Option<i64>,
) -> bool {
    if SCREENSHOT_PATTERNS.is_match(original_file_name) {
        return true;
    }
    if mime_type.starts_with("video/") {
        return false;
    }
    if make.is_some_and(|make| !make.is_empty()) || model.is_some_and(|model| !model.is_empty()) {
        return false;
    }
    if mime_type == "image/png" || original_file_name.to_lowercase().ends_with(".png") {
        return true;
    }
    match (width.filter(|w| *w != 0), height.filter(|h| *h != 0)) {
        (Some(width), Some(height)) => {
            let (width, height) = (width as f64, height as f64);
            width.max(height) / width.min(height) >= 2.0
        }
        _ => false,
    }
}

/// `CleanupService.onBootstrap`: after a version bump, one "Missing" run re-analyses the stale rows.
pub fn start(state: AppState) {
    if !state.jobs.microservices() {
        return;
    }
    tokio::spawn(async move {
        if let Err(error) = rerun_stale(&state).await {
            tracing::warn!("checking the quality analysis versions: {error}");
        }
    });
}

async fn rerun_stale(state: &AppState) -> anyhow::Result<()> {
    db::with_lock(state, RERUN_LOCK, async {
        let stale = db::rows(
            state,
            &format!(
                r#"select 1 as "one" from "asset" inner join "asset_quality" on "asset_quality"."assetId" = "asset"."id" where ("asset_quality"."version" < {QUALITY_VERSION} or "asset_quality"."screenshotVersion" < {SCREENSHOT_VERSION}) and "asset"."deletedAt" is null and "asset"."visibility" in ('timeline', 'archive') and "asset"."isOffline" = false limit 1"#
            ),
            vec![],
        )
        .await?;
        if stale.is_empty() {
            return Ok(());
        }
        let queue = state.jobs.queue_handle("qualityAnalysis").await?;
        let pending = queue.jobs(&["active", "delayed", "paused", "waiting"], 0, -1, true).await?;
        if pending.iter().any(|job| job.name == "AssetAnalyzeQualityQueueAll") {
            return Ok(());
        }
        tracing::info!(
            "Quality analysis is out of date (quality v{QUALITY_VERSION}, screenshot v{SCREENSHOT_VERSION}); queueing a re-run of the stale assets"
        );
        state.jobs.queue(JobItem::new("AssetAnalyzeQualityQueueAll", json!({ "force": false }))).await
    })
    .await
}

/// `AssetAnalyzeQualityQueueAll`: "All" analyses everything again, "Missing" only what is stale.
pub async fn queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let force = data.get("force").and_then(Value::as_bool) == Some(true);
    if force {
        db::execute(
            &state,
            r#"update "asset_job_status_gallery" set "qualityAnalyzedAt" = null where "qualityAnalyzedAt" is not null"#,
            vec![],
        )
        .await?;
    }
    let mut query = String::from(
        r#"select "asset"."id" from "asset" left join "asset_job_status_gallery" on "asset_job_status_gallery"."assetId" = "asset"."id" left join "asset_quality" on "asset_quality"."assetId" = "asset"."id" where "asset"."deletedAt" is null and "asset"."visibility" in ('timeline', 'archive') and "asset"."isOffline" = false"#,
    );
    if !force {
        query.push_str(&format!(
            r#" and ("asset_job_status_gallery"."qualityAnalyzedAt" is null or "asset_quality"."version" < {QUALITY_VERSION} or "asset_quality"."screenshotVersion" < {SCREENSHOT_VERSION})"#
        ));
    }
    let rows = db::rows(&state, &query, vec![]).await?;
    for batch in rows.chunks(1000) {
        let jobs = batch
            .iter()
            .map(|row| {
                let data =
                    if force { json!({ "id": row["id"] }) } else { json!({ "id": row["id"], "staleOnly": true }) };
                JobItem::new("AssetAnalyzeQuality", data)
            })
            .collect();
        state.jobs.queue_all(jobs).await?;
    }
    Ok(JobStatus::Success)
}

struct Scores {
    sharpness: Option<f64>,
    brightness: Option<f64>,
    clipped_dark: Option<f64>,
    clipped_bright: Option<f64>,
}

const NO_SCORES: Scores = Scores { sharpness: None, brightness: None, clipped_dark: None, clipped_bright: None };

/// `upsertQuality`: the row and the analysed time, in one transaction.
async fn upsert(state: &AppState, asset: &Value, scores: Scores, is_screenshot: bool) -> anyhow::Result<()> {
    let text = |value: Option<f64>| value.map(|v| v.to_string());
    let mut connection = state.db();
    let mut tx = connection.transaction().await?;
    let mut sql = Sql::default();
    let id = sql.param(asset["id"].as_str().unwrap_or_default());
    let owner = sql.param(asset["ownerId"].as_str().unwrap_or_default());
    let values: Vec<String> = [scores.sharpness, scores.brightness, scores.clipped_dark, scores.clipped_bright]
        .into_iter()
        .map(|value| match text(value) {
            Some(value) => format!("{}::real", sql.param(value)),
            None => "null::real".to_owned(),
        })
        .collect();
    let screenshot = sql.param(is_screenshot);
    sql.push(&format!(
        r#"insert into "asset_quality" ("assetId", "ownerId", "sharpness", "brightness", "clippedDark", "clippedBright", "isScreenshot", "version", "screenshotVersion") values ({id}::uuid, {owner}::uuid, {}, {}, {}, {}, {screenshot}::boolean, {QUALITY_VERSION}, {SCREENSHOT_VERSION}) on conflict ("assetId") do update set "sharpness" = "excluded"."sharpness", "brightness" = "excluded"."brightness", "clippedDark" = "excluded"."clippedDark", "clippedBright" = "excluded"."clippedBright", "isScreenshot" = "excluded"."isScreenshot", "version" = "excluded"."version", "screenshotVersion" = "excluded"."screenshotVersion""#,
        values[0], values[1], values[2], values[3]
    ));
    sql.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    let mut sql = Sql::default();
    let id = sql.param(asset["id"].as_str().unwrap_or_default());
    sql.push(&format!(
        r#"insert into "asset_job_status_gallery" ("assetId", "qualityAnalyzedAt") values ({id}::uuid, now()) on conflict ("assetId") do update set "qualityAnalyzedAt" = now()"#
    ));
    sql.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    tx.commit().await?;
    Ok(())
}

/// `AssetAnalyzeQuality`. with `staleOnly` only the stale part is computed again: nothing when both
/// versions are current, the screenshot flag alone when only its version moved.
pub async fn analyze(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let id = data["id"].as_str().unwrap_or_default().to_owned();
    let stale_only = data.get("staleOnly").is_some_and(|value| !matches!(value, Value::Null | Value::Bool(false)));
    let rows = db::rows(
        &state,
        r#"select "asset"."id", "asset"."ownerId", "asset"."type", "asset"."originalFileName", "asset"."deletedAt", (select "asset_file"."path" from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" = 'preview' and "asset_file"."isEdited" = false) as "previewPath", "asset_exif"."make", "asset_exif"."model", "asset"."width", "asset"."height", "asset_quality"."version", "asset_quality"."screenshotVersion", "asset_job_status_gallery"."qualityAnalyzedAt" from "asset" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id" left join "asset_quality" on "asset_quality"."assetId" = "asset"."id" left join "asset_job_status_gallery" on "asset_job_status_gallery"."assetId" = "asset"."id" where "asset"."id" = $1::uuid"#,
        vec![id.clone()],
    )
    .await?;
    let Some(asset) = rows.into_iter().next() else { return Ok(JobStatus::Skipped) };
    if !asset["deletedAt"].is_null() {
        return Ok(JobStatus::Skipped);
    }

    let name = asset["originalFileName"].as_str().unwrap_or_default();
    let is_screenshot = is_screenshot_candidate(
        name,
        imora_media::lookup(name),
        asset["make"].as_str(),
        asset["model"].as_str(),
        asset["width"].as_i64(),
        asset["height"].as_i64(),
    );

    let version = asset["version"].as_i64();
    let pixels_current = !asset["qualityAnalyzedAt"].is_null() && version.is_some_and(|v| v >= QUALITY_VERSION);
    if stale_only && pixels_current {
        if asset["screenshotVersion"].as_i64().is_some_and(|v| v >= SCREENSHOT_VERSION) {
            return Ok(JobStatus::Skipped);
        }
        db::execute(
            &state,
            &format!(
                r#"update "asset_quality" set "isScreenshot" = $1::boolean, "screenshotVersion" = {SCREENSHOT_VERSION} where "assetId" = $2::uuid"#
            ),
            vec![is_screenshot.to_string(), id],
        )
        .await?;
        return Ok(JobStatus::Success);
    }

    if asset["type"] != "IMAGE" {
        upsert(&state, &asset, NO_SCORES, is_screenshot).await?;
        return Ok(JobStatus::Success);
    }
    let Some(preview) = asset["previewPath"].as_str().map(PathBuf::from) else { return Ok(JobStatus::Skipped) };

    let read =
        tokio::task::spawn_blocking(move || imora_media::quality::read_greyscale_pixels(&preview, ANALYSIS_SIZE))
            .await?;
    let scores = match read {
        Ok((pixels, width, height)) => {
            let (brightness, clipped_dark, clipped_bright) = exposure_stats(&pixels);
            Scores {
                sharpness: Some(laplacian_variance(&pixels, width as usize, height as usize)),
                brightness: Some(brightness),
                clipped_dark: Some(clipped_dark),
                clipped_bright: Some(clipped_bright),
            }
        }
        Err(error) => {
            tracing::warn!("Quality analysis could not decode preview for {id}: {error}");
            NO_SCORES
        }
    };
    upsert(&state, &asset, scores, is_screenshot).await?;
    Ok(JobStatus::Success)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_screenshots_like_gallery() {
        assert!(is_screenshot_candidate("Screenshot 2024-01-01.jpg", "image/jpeg", Some("Apple"), None, None, None));
        assert!(is_screenshot_candidate("Capture d'écran.jpg", "image/jpeg", None, None, None, None));
        assert!(is_screenshot_candidate("SCREEN RECORDING.mov", "video/quicktime", None, None, None, None));
        assert!(!is_screenshot_candidate("clip.mov", "video/quicktime", None, None, Some(100), Some(1000)));
        assert!(!is_screenshot_candidate("a.png", "image/png", Some("Canon"), None, None, None));
        assert!(is_screenshot_candidate("a.PNG", "application/octet-stream", Some(""), None, None, None));
        assert!(is_screenshot_candidate("tall.jpg", "image/jpeg", None, None, Some(1170), Some(2532)));
        assert!(!is_screenshot_candidate("photo.jpg", "image/jpeg", None, None, Some(4032), Some(3024)));
        assert!(!is_screenshot_candidate("photo.jpg", "image/jpeg", None, None, Some(0), Some(3024)));
    }

    #[test]
    fn scores_like_gallery() {
        // a flat image has no edges, a checkerboard has strong ones.
        assert_eq!(laplacian_variance(&[128; 25], 5, 5), 0.0);
        let board: Vec<u8> = (0..25).map(|i| if i % 2 == 0 { 0 } else { 255 }).collect();
        let mean = 1020.0 / 9.0;
        assert_eq!(laplacian_variance(&board, 5, 5), 9.0 * 1020.0 * 1020.0 / 9.0 - mean * mean);
        assert_eq!(laplacian_variance(&[0; 4], 2, 2), 0.0);
        assert_eq!(exposure_stats(&[0, 8, 9, 247, 255, 100]), (619.0 / 6.0, 2.0 / 6.0, 2.0 / 6.0));
        assert_eq!(exposure_stats(&[]), (0.0, 0.0, 0.0));
    }
}
