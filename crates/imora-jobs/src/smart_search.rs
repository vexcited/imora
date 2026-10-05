//! gallery's `SmartInfoService`: clip embeddings of previews, and of videos from eight frames.

use std::path::Path;

use serde_json::{Value, json};

use super::{JobItem, db, worker::JobStatus};
use imora_core::state::AppState;
use imora_js as js;

/// `CLIP_MODEL_INFO`, the embedding size of every supported model.
const CLIP_DIMENSIONS: &[(&str, i64)] = &[
    ("RN101__openai", 512),
    ("RN101__yfcc15m", 512),
    ("ViT-B-16__laion400m_e31", 512),
    ("ViT-B-16__laion400m_e32", 512),
    ("ViT-B-16__openai", 512),
    ("ViT-B-32__laion2b-s34b-b79k", 512),
    ("ViT-B-32__laion2b_e16", 512),
    ("ViT-B-32__laion400m_e31", 512),
    ("ViT-B-32__laion400m_e32", 512),
    ("ViT-B-32__openai", 512),
    ("XLM-Roberta-Base-ViT-B-32__laion5b_s13b_b90k", 512),
    ("XLM-Roberta-Large-Vit-B-32", 512),
    ("RN50x4__openai", 640),
    ("ViT-B-16-plus-240__laion400m_e31", 640),
    ("ViT-B-16-plus-240__laion400m_e32", 640),
    ("XLM-Roberta-Large-Vit-B-16Plus", 640),
    ("LABSE-Vit-L-14", 768),
    ("RN50x16__openai", 768),
    ("ViT-B-16-SigLIP-256__webli", 768),
    ("ViT-B-16-SigLIP-384__webli", 768),
    ("ViT-B-16-SigLIP-512__webli", 768),
    ("ViT-B-16-SigLIP-i18n-256__webli", 768),
    ("ViT-B-16-SigLIP__webli", 768),
    ("ViT-L-14-336__openai", 768),
    ("ViT-L-14-quickgelu__dfn2b", 768),
    ("ViT-L-14__laion2b-s32b-b82k", 768),
    ("ViT-L-14__laion400m_e31", 768),
    ("ViT-L-14__laion400m_e32", 768),
    ("ViT-L-14__openai", 768),
    ("XLM-Roberta-Large-Vit-L-14", 768),
    ("nllb-clip-base-siglip__mrl", 768),
    ("nllb-clip-base-siglip__v1", 768),
    ("RN50__cc12m", 1024),
    ("RN50__openai", 1024),
    ("RN50__yfcc15m", 1024),
    ("RN50x64__openai", 1024),
    ("ViT-H-14-378-quickgelu__dfn5b", 1024),
    ("ViT-H-14-quickgelu__dfn5b", 1024),
    ("ViT-H-14__laion2b-s32b-b79k", 1024),
    ("ViT-L-16-SigLIP-256__webli", 1024),
    ("ViT-L-16-SigLIP-384__webli", 1024),
    ("ViT-g-14__laion2b-s12b-b42k", 1024),
    ("XLM-Roberta-Large-ViT-H-14__frozen_laion5b_s13b_b90k", 1024),
    ("ViT-SO400M-14-SigLIP-384__webli", 1152),
    ("nllb-clip-large-siglip__mrl", 1152),
    ("nllb-clip-large-siglip__v1", 1152),
    ("ViT-B-16-SigLIP2__webli", 768),
    ("ViT-B-32-SigLIP2-256__webli", 768),
    ("ViT-L-16-SigLIP2-256__webli", 1024),
    ("ViT-L-16-SigLIP2-384__webli", 1024),
    ("ViT-L-16-SigLIP2-512__webli", 1024),
    ("ViT-SO400M-14-SigLIP2__webli", 1152),
    ("ViT-SO400M-14-SigLIP2-378__webli", 1152),
    ("ViT-SO400M-16-SigLIP2-256__webli", 1152),
    ("ViT-SO400M-16-SigLIP2-384__webli", 1152),
    ("ViT-SO400M-16-SigLIP2-512__webli", 1152),
    ("ViT-gopt-16-SigLIP2-256__webli", 1536),
    ("ViT-gopt-16-SigLIP2-384__webli", 1536),
];

/// `getCLIPModelInfo(model).dimSize`.
pub(crate) fn clip_dimension(model: &str) -> anyhow::Result<i64> {
    let token = model.rsplit('/').next().unwrap_or_default().replace(':', "_");
    CLIP_DIMENSIONS
        .iter()
        .find(|(name, _)| *name == token)
        .map(|(_, dim)| *dim)
        .ok_or_else(|| anyhow::anyhow!("Unknown CLIP model: {model}"))
}

pub fn urls(config: &Value) -> Vec<String> {
    config
        .pointer("/machineLearning/urls")
        .and_then(Value::as_array)
        .map(|urls| urls.iter().filter_map(|u| u.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn flag(config: &Value, pointer: &str) -> bool {
    config.pointer(pointer).and_then(Value::as_bool) == Some(true)
}

/// `isSmartSearchEnabled`.
pub fn enabled(config: &Value) -> bool {
    flag(config, "/machineLearning/enabled") && flag(config, "/machineLearning/clip/enabled")
}

pub(crate) fn model(config: &Value) -> String {
    config.pointer("/machineLearning/clip/modelName").and_then(Value::as_str).unwrap_or_default().to_string()
}

/// `getVectorExtension`: `DB_VECTOR_EXTENSION`, else vectorchord before pgvector.
pub async fn vector_extension(state: &AppState) -> anyhow::Result<String> {
    if let Some(extension) = imora_core::db::bootstrap::configured_vector_extension()? {
        return Ok(extension.to_string());
    }
    let rows =
        db::rows(state, "SELECT name FROM pg_available_extensions WHERE name IN ('vchord', 'vector')", vec![]).await?;
    let names: Vec<&str> = rows.iter().filter_map(|r| r["name"].as_str()).collect();
    ["vchord", "vector"]
        .into_iter()
        .find(|ext| names.contains(ext))
        .map(str::to_string)
        .ok_or_else(|| anyhow::anyhow!("No vector extension found. Available extensions: vchord, vector"))
}

/// `vectorIndexQuery`.
pub fn vector_index_query(extension: &str, table: &str, index: &str, lists: Option<i64>) -> anyhow::Result<String> {
    Ok(match extension {
        "vchord" => format!(
            "\n        CREATE INDEX IF NOT EXISTS {index} ON {table} USING vchordrq (embedding vector_cosine_ops) WITH (options = $$\n        residual_quantization = false\n        [build.internal]\n        lists = [{}]\n        spherical_centroids = true\n        build_threads = 4\n        sampling_factor = 1024\n        $$)",
            lists.unwrap_or(1)
        ),
        "vector" => format!(
            "\n        CREATE INDEX IF NOT EXISTS {index} ON {table}\n        USING hnsw (embedding vector_cosine_ops)\n        WITH (ef_construction = 300, m = 16)"
        ),
        other => anyhow::bail!("Unsupported vector extension: '{other}'"),
    })
}

/// `getDimensionSize`: the size the embedding column is typed with.
pub(crate) async fn dimension_size(state: &AppState, table: &str) -> anyhow::Result<i64> {
    let rows = db::rows(
        state,
        r#"SELECT atttypmod as dimsize FROM pg_attribute f JOIN pg_class c ON c.oid = f.attrelid WHERE c.relkind = 'r'::char AND f.attnum > 0 AND c.relname = $1::text AND f.attname = $2::text"#,
        vec![table.to_owned(), "embedding".to_owned()],
    )
    .await?;
    match rows.first().and_then(|row| row["dimsize"].as_i64()).filter(|size| (1..=65536).contains(size)) {
        Some(size) => Ok(size),
        None => {
            tracing::warn!("Could not retrieve dimension size of column 'embedding' in table '{table}', assuming 512");
            Ok(512)
        }
    }
}

/// `setDimensionSize`: every embedding dropped and the column retyped, in two transactions.
pub(crate) async fn set_dimension_size(state: &AppState, dimension: i64) -> anyhow::Result<()> {
    if !(1..=65536).contains(&dimension) {
        anyhow::bail!("Invalid CLIP dimension size: {dimension}");
    }
    let run = |statements: Vec<String>| async move {
        let mut db = state.db();
        let mut tx = db.transaction().await?;
        for statement in statements {
            let mut sql = imora_core::db::raw::Sql::default();
            sql.push(&statement);
            sql.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
        }
        tx.commit().await?;
        anyhow::Ok(())
    };
    run(vec![
        r#"delete from "smart_search""#.into(),
        r#"alter table "smart_search" drop constraint if exists "dim_size_constraint""#.into(),
        format!(r#"alter table "smart_search" add constraint dim_size_constraint check (array_length(embedding::real[], 1) = {dimension})"#),
    ])
    .await?;
    let extension = vector_extension(state).await?;
    run(vec![
        "drop index if exists clip_index".into(),
        format!(r#"alter table "smart_search" alter column "embedding" type vector({dimension})"#),
        vector_index_query(&extension, "smart_search", "clip_index", None)?,
        r#"alter table "smart_search" drop constraint if exists "dim_size_constraint""#.into(),
    ])
    .await?;
    db::execute(state, r#"vacuum analyze "smart_search""#, vec![]).await?;
    Ok(())
}

/// `SmartSearchQueueAll`.
pub async fn queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let force = data.get("force").and_then(Value::as_bool) == Some(true);
    // imora's own: every asset again, each embedding kept until its new one replaces it.
    let refresh = data.get("refresh").and_then(Value::as_bool) == Some(true);
    if force {
        set_dimension_size(&state, clip_dimension(&model(&config))?).await?;
    }
    let missing = if force || refresh {
        ""
    } else {
        r#" and not exists (select from "smart_search" where "assetId" = "asset"."id")"#
    };
    let sql = format!(
        r#"select "asset"."id" from "asset" inner join "asset_job_status" as "job_status" on "assetId" = "asset"."id" where "asset"."visibility" != 'hidden' and "asset"."deletedAt" is null and exists (select from "asset_file" where "assetId" = "asset"."id" and "asset_file"."type" = 'preview'){missing}"#
    );
    let rows = db::rows(&state, &sql, vec![]).await?;
    for batch in rows.chunks(1000) {
        let jobs = batch.iter().map(|row| JobItem::new("SmartSearch", json!({ "id": row["id"] }))).collect();
        state.jobs.queue_all(jobs).await?;
    }
    Ok(JobStatus::Success)
}

/// queues every asset for smart search without deleting the embeddings first, for a model whose
/// embeddings keep their size but change, like a switch of model revision.
/// with ids, those assets only.
pub async fn refresh(state: AppState, ids: &[String]) -> anyhow::Result<JobStatus> {
    if ids.is_empty() {
        return queue_all(state, json!({ "refresh": true })).await;
    }
    let jobs = ids.iter().map(|id| JobItem::new("SmartSearch", json!({ "id": id }))).collect();
    state.jobs.queue_all(jobs).await?;
    Ok(JobStatus::Success)
}

/// `SmartSearch`.
pub async fn encode(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if !enabled(&config) {
        return Ok(JobStatus::Skipped);
    }
    let id = data["id"].as_str().unwrap_or_default();
    let rows = db::rows(
        &state,
        r#"select "asset"."id", "asset"."visibility", "asset"."type", "asset"."originalPath", (select coalesce(json_agg(agg), '[]') from (select "asset_file"."id", "asset_file"."path", "asset_file"."type", "asset_file"."isEdited" from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" = 'preview') as agg) as "files" from "asset" where "asset"."id" = $1::uuid"#,
        vec![id.to_owned()],
    )
    .await?;
    let Some(asset) = rows.into_iter().next() else { return Ok(JobStatus::Failed) };
    let files = asset["files"].as_array().cloned().unwrap_or_default();
    if files.len() != 1 {
        return Ok(JobStatus::Failed);
    }
    if asset["visibility"] == "hidden" {
        return Ok(JobStatus::Skipped);
    }
    let model_name = model(&config);
    let embedding = if asset["type"] == "VIDEO" {
        match encode_video(&state, &config, asset["originalPath"].as_str().unwrap_or_default()).await {
            Some(embedding) => embedding,
            None => return Ok(JobStatus::Failed),
        }
    } else {
        let preview = files[0]["path"].as_str().unwrap_or_default();
        state.machine_learning.encode_image(&urls(&config), &model_name, Path::new(preview)).await?
    };
    // the model may have changed while the embedding was computed.
    if model(&db::config(&state).await?) != model_name {
        return Ok(JobStatus::Skipped);
    }
    db::execute(
        &state,
        r#"insert into "smart_search" ("assetId", "embedding") values ($1::uuid, $2::vector) on conflict ("assetId") do update set "embedding" = "excluded"."embedding""#,
        vec![id.to_owned(), embedding],
    )
    .await?;
    Ok(JobStatus::Success)
}

/// `encodeVideoClip`: the mean embedding of eight frames spread over the video, `None` on failure.
async fn encode_video(state: &AppState, config: &Value, original: &str) -> Option<String> {
    let info = match imora_media::probe::probe(Path::new(original)).await {
        Ok(info) => info,
        Err(error) => {
            tracing::error!("Failed to probe video: {original} {error}");
            return None;
        }
    };
    let duration = info.format.duration;
    let timestamps: Vec<f64> = if duration <= 0.0 || !duration.is_finite() {
        vec![0.0]
    } else if duration < 2.0 {
        vec![duration / 2.0]
    } else {
        (0..8).map(|i| duration * (0.05 + (0.9 * f64::from(i)) / 7.0)).collect()
    };
    let dir = std::env::temp_dir().join(format!("immich-video-clip-{}", uuid::Uuid::new_v4()));
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let result = async {
        let mut frames = Vec::new();
        for timestamp in &timestamps {
            let output = dir.join(format!("frame-{timestamp:.3}.jpg"));
            let status = tokio::process::Command::new(imora_media::ffmpeg::ffmpeg_path())
                .args(["-ss", &js::number_to_string(*timestamp), "-i", original, "-y", "-frames:v", "1", "-q:v", "2"])
                .arg(&output)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .await;
            match status {
                Ok(status) if status.success() => frames.push(output),
                other => tracing::warn!(
                    "Failed to extract frame at {}s from {original}: {other:?}",
                    js::number_to_string(*timestamp)
                ),
            }
        }
        if frames.is_empty() {
            tracing::error!("Failed to extract video frames: {original}");
            return None;
        }
        let model_name = model(config);
        let mut embeddings: Vec<Vec<f64>> = Vec::new();
        for frame in &frames {
            match state.machine_learning.encode_image(&urls(config), &model_name, frame).await {
                Ok(raw) => match serde_json::from_str::<Vec<f64>>(&raw) {
                    Ok(vector) => embeddings.push(vector),
                    Err(error) => {
                        tracing::error!("Failed to encode video frames: {original} {error}");
                        return None;
                    }
                },
                Err(error) => {
                    tracing::error!("Failed to encode video frames: {original} {error}");
                    return None;
                }
            }
        }
        // `elementWiseMean`, summed in order then divided.
        let dim = embeddings[0].len();
        let mut mean = vec![0f64; dim];
        for vector in &embeddings {
            for (i, sum) in mean.iter_mut().enumerate() {
                *sum += vector.get(i).copied().unwrap_or(f64::NAN);
            }
        }
        let count = embeddings.len() as f64;
        let values: Vec<String> = mean.iter().map(|v| js::number_to_string(v / count)).collect();
        Some(format!("[{}]", values.join(",")))
    }
    .await;
    let _ = std::fs::remove_dir_all(&dir);
    result
}
