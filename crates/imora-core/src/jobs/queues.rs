//! gallery's `QueueService` and the manual jobs of `JobService.create`.

use serde_json::{Map, Value, json};

use imora_bullmq::Queue;

use crate::{
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    state::AppState,
};

use super::{JobItem, QUEUES};

const STATISTICS: [&str; 6] = ["active", "completed", "failed", "delayed", "waiting", "paused"];
/// `QueueJobStatus`, in enum order.
const JOB_STATUSES: [&str; 6] = ["active", "failed", "completed", "delayed", "waiting", "paused"];
const COMMANDS: [&str; 5] = ["start", "pause", "resume", "empty", "clear-failed"];
const MANUAL_JOBS: [&str; 18] = [
    "person-cleanup",
    "tag-cleanup",
    "user-cleanup",
    "memory-cleanup",
    "memory-create",
    "backup-database",
    "integrity-missing-files",
    "integrity-untracked-files",
    "integrity-checksum-mismatch",
    "integrity-missing-files-refresh",
    "integrity-untracked-files-refresh",
    "integrity-checksum-mismatch-refresh",
    "integrity-missing-files-delete-all",
    "integrity-untracked-files-delete-all",
    "integrity-checksum-mismatch-delete-all",
    "face-identity-backfill",
    "face-suggestion-maintenance",
    "shared-space-person-metadata-backfill",
];

/// `QueueNameParamDto`.
pub struct QueueNameParam {
    pub name: String,
}

impl Dto for QueueNameParam {
    fn validate(v: &mut Validator) -> Self {
        Self { name: v.enum_value("name", &QUEUES) }
    }
}

/// `QueueCommandDto`.
pub struct QueueCommand {
    command: String,
    force: Option<bool>,
}

impl Dto for QueueCommand {
    fn validate(v: &mut Validator) -> Self {
        Self { command: v.enum_value("command", &COMMANDS), force: v.optional_bool("force") }
    }
}

/// `QueueUpdateDto`.
pub struct QueueUpdate {
    is_paused: Option<bool>,
}

impl Dto for QueueUpdate {
    fn validate(v: &mut Validator) -> Self {
        Self { is_paused: v.optional_bool("isPaused") }
    }
}

/// `QueueDeleteDto`.
pub struct QueueDelete {
    failed: Option<bool>,
}

impl Dto for QueueDelete {
    fn validate(v: &mut Validator) -> Self {
        Self { failed: v.optional_bool("failed") }
    }
}

/// `QueueJobSearchDto`.
pub struct QueueJobSearch {
    status: Option<Vec<String>>,
}

impl Dto for QueueJobSearch {
    fn validate(v: &mut Validator) -> Self {
        Self { status: v.enum_array("status", &JOB_STATUSES, true) }
    }
}

/// `JobCreateDto`.
pub struct JobCreate {
    name: String,
}

impl Dto for JobCreate {
    fn validate(v: &mut Validator) -> Self {
        Self { name: v.enum_value("name", &MANUAL_JOBS) }
    }
}

async fn queue(state: &AppState, name: &str) -> ApiResult<Queue> {
    state.jobs.queue_handle(name).await.map_err(|error| ApiError::internal(error.to_string()))
}

fn redis_error(error: redis::RedisError) -> ApiError {
    ApiError::internal(error.to_string())
}

/// `getByName`: counts, the pause flag and, unless left out, the sampled job types.
async fn by_name(state: &AppState, name: &str, include_job_types: bool) -> ApiResult<Value> {
    let queue = queue(state, name).await?;
    let counts = queue.counts(&STATISTICS).await.map_err(redis_error)?;
    let is_paused = queue.is_paused().await.map_err(redis_error)?;
    let mut statistics = Map::new();
    for (kind, count) in counts {
        statistics.insert(kind, Value::from(count));
    }

    let mut response = Map::new();
    response.insert("name".into(), Value::from(name));
    response.insert("isPaused".into(), Value::Bool(is_paused));
    response.insert("statistics".into(), Value::Object(statistics));
    if include_job_types {
        let types = job_types(&queue).await?;
        if !types.is_empty() {
            response.insert("jobTypes".into(), Value::Array(types));
        }
    }
    Ok(Value::Object(response))
}

/// `getJobTypes`: the first thousand jobs of each state, counted by name, paused before waiting.
async fn job_types(queue: &Queue) -> ApiResult<Vec<Value>> {
    let mut counts: Vec<(String, Map<String, Value>)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for status in ["active", "delayed", "paused", "waiting"] {
        for job in queue.jobs(&[status], 0, 1000, true).await.map_err(redis_error)? {
            if !seen.insert(job.id.clone()) {
                continue;
            }
            let index = match counts.iter().position(|(name, _)| *name == job.name) {
                Some(index) => index,
                None => {
                    let mut entry = Map::new();
                    entry.insert("name".into(), Value::from(job.name.clone()));
                    for kind in ["active", "waiting", "delayed", "paused"] {
                        entry.insert(kind.into(), Value::from(0));
                    }
                    counts.push((job.name.clone(), entry));
                    counts.len() - 1
                }
            };
            let entry = &mut counts[index].1;
            let current = entry[status].as_i64().unwrap_or(0);
            entry[status] = Value::from(current + 1);
        }
    }
    Ok(counts.into_iter().map(|(_, entry)| Value::Object(entry)).collect())
}

fn legacy(response: &Value) -> Value {
    json!({
        "queueStatus": {
            "isPaused": response["isPaused"],
            "isActive": response["statistics"]["active"].as_i64().unwrap_or(0) > 0},
        "jobCounts": response["statistics"]})
}

pub async fn get_all(state: &AppState) -> ApiResult<Value> {
    let mut all = Vec::new();
    for name in QUEUES {
        all.push(by_name(state, name, true).await?);
    }
    Ok(Value::Array(all))
}

pub async fn get_all_legacy(state: &AppState) -> ApiResult<Value> {
    let mut all = Map::new();
    for name in QUEUES {
        all.insert(name.into(), legacy(&by_name(state, name, false).await?));
    }
    Ok(Value::Object(all))
}

pub async fn get(state: &AppState, name: &str) -> ApiResult<Value> {
    by_name(state, name, true).await
}

pub async fn update(state: &AppState, name: &str, dto: QueueUpdate) -> ApiResult<Value> {
    let queue = queue(state, name).await?;
    match dto.is_paused {
        Some(true) => {
            if name == "backgroundTask" {
                return Err(ApiError::bad_request("The BackgroundTask queue cannot be paused"));
            }
            queue.set_paused(true).await.map_err(redis_error)?;
        }
        Some(false) => queue.set_paused(false).await.map_err(redis_error)?,
        None => {}
    }
    by_name(state, name, true).await
}

/// `searchJobs`: dangling active entries are repaired before a search that includes them.
pub async fn search_jobs(state: &AppState, name: &str, dto: QueueJobSearch) -> ApiResult<Value> {
    let queue = queue(state, name).await?;
    let statuses: Vec<String> = dto.status.unwrap_or_else(|| JOB_STATUSES.iter().map(|s| s.to_string()).collect());
    if statuses.iter().any(|s| s == "active") {
        remove_dangling(&queue).await;
    }
    let statuses: Vec<&str> = statuses.iter().map(String::as_str).collect();
    let jobs = queue.jobs(&statuses, 0, 1000, false).await.map_err(redis_error)?;
    Ok(Value::Array(
        jobs.into_iter()
            .map(|job| json!({ "id": job.id, "name": job.name, "timestamp": job.timestamp, "data": job.data }))
            .collect(),
    ))
}

/// `removeDanglingActiveJobs`: active ids with neither a job hash nor a lock.
pub async fn remove_dangling(queue: &Queue) {
    let Ok(mut ids) = queue.active_ids().await else {
        return;
    };
    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    let mut removed = Vec::new();
    for id in ids {
        let job = queue.exists(&id).await.unwrap_or(true);
        let lock = queue.exists(&format!("{id}:lock")).await.unwrap_or(true);
        if job || lock {
            continue;
        }
        if queue.lrem_active(&id).await.unwrap_or(0) > 0 {
            let _ = queue.srem_stalled(&id).await;
            removed.push(id);
        }
    }
    if !removed.is_empty() {
        let sample = removed.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
        let suffix = if removed.len() > 5 { format!("{sample}, ...") } else { sample };
        let plural = if removed.len() == 1 { "" } else { "s" };
        tracing::warn!("Removed {} dangling active job id{plural} from {}: {suffix}", removed.len(), queue.name);
    }
}

pub async fn empty(state: &AppState, name: &str, dto: QueueDelete) -> ApiResult<()> {
    let queue = queue(state, name).await?;
    queue.drain(false).await.map_err(redis_error)?;
    if dto.failed == Some(true) {
        queue.clean("failed", 1000).await.map_err(redis_error)?;
    }
    Ok(())
}

pub async fn run_command_legacy(state: &AppState, name: &str, dto: QueueCommand) -> ApiResult<Value> {
    tracing::debug!("Handling command: queue={name},command={},force={:?}", dto.command, dto.force);
    let queue = queue(state, name).await?;
    match dto.command.as_str() {
        "start" => start(state, &queue, dto.force).await?,
        "pause" => queue.set_paused(true).await.map_err(redis_error)?,
        "resume" => queue.set_paused(false).await.map_err(redis_error)?,
        "empty" => queue.drain(false).await.map_err(redis_error)?,
        "clear-failed" => {
            let cleared = queue.clean("failed", 1000).await.map_err(redis_error)?;
            tracing::debug!("Cleared failed jobs: {}", cleared.join(","));
        }
        _ => {}
    }
    Ok(legacy(&by_name(state, name, false).await?))
}

/// `start`: the queue's queue-all job, refused while the queue is already working.
async fn start(state: &AppState, queue: &Queue, force: Option<bool>) -> ApiResult<()> {
    let name = queue.name.as_str();
    let replace_pending = name == "facialRecognition" && force == Some(true);
    let active = queue.counts(&["active"]).await.map_err(redis_error)?;
    if active.first().is_some_and(|(_, count)| *count > 0) && !replace_pending {
        return Err(ApiError::bad_request("Job is already running"));
    }

    // `{ force }` loses an undefined force when stringified.
    let with_force =
        |job: &'static str| JobItem::new(job, force.map_or_else(|| json!({}), |force| json!({ "force": force })));
    let item = match name {
        "videoConversion" => with_force("AssetEncodeVideoQueueAll"),
        "storageTemplateMigration" => JobItem::new("StorageTemplateMigration", Value::Null),
        "migration" => JobItem::new("FileMigrationQueueAll", Value::Null),
        "smartSearch" => with_force("SmartSearchQueueAll"),
        "duplicateDetection" => with_force("AssetDetectDuplicatesQueueAll"),
        "metadataExtraction" => with_force("AssetExtractMetadataQueueAll"),
        "sidecar" => with_force("SidecarQueueAll"),
        "thumbnailGeneration" => with_force("AssetGenerateThumbnailsQueueAll"),
        "faceDetection" => with_force("AssetDetectFacesQueueAll"),
        "facialRecognition" => with_force("FacialRecognitionQueueAll"),
        "library" => with_force("LibraryScanQueueAll"),
        "backupDatabase" => with_force("DatabaseBackup"),
        "ocr" => with_force("OcrQueueAll"),
        "petDetection" => with_force("PetDetectionQueueAll"),
        "petRecognition" => with_force("PetRecognitionQueueAll"),
        "classification" => with_force("AssetClassifyQueueAll"),
        "qualityAnalysis" => with_force("AssetAnalyzeQualityQueueAll"),
        "spatialScene" => with_force("SpatialSceneQueueAll"),
        "peopleBackfill" => JobItem::new("FaceIdentityBackfill", json!({})),
        "storageBackendMigration" => {
            return Err(ApiError::bad_request("Use POST /storage-migration/start to begin a storage migration"));
        }
        _ => return Err(ApiError::bad_request(format!("Invalid job name: {name}"))),
    };
    state.jobs.queue(item).await.map_err(|error| ApiError::internal(error.to_string()))
}

/// `JobService.create`: the manual jobs the admin can start.
pub async fn create(state: &AppState, dto: JobCreate) -> ApiResult<()> {
    let item = match dto.name.as_str() {
        "tag-cleanup" => JobItem::new("TagCleanup", Value::Null),
        "person-cleanup" => JobItem::new("PersonCleanup", Value::Null),
        "user-cleanup" => JobItem::new("UserDeleteCheck", Value::Null),
        "memory-cleanup" => JobItem::new("MemoryCleanup", Value::Null),
        "memory-create" => JobItem::new("MemoryGenerate", Value::Null),
        "backup-database" => JobItem::new("DatabaseBackup", Value::Null),
        "integrity-missing-files" => JobItem::new("IntegrityMissingFilesQueueAll", Value::Null),
        "integrity-untracked-files" => JobItem::new("IntegrityUntrackedFilesQueueAll", Value::Null),
        "integrity-checksum-mismatch" => JobItem::new("IntegrityChecksumFiles", Value::Null),
        "integrity-missing-files-refresh" => {
            JobItem::new("IntegrityMissingFilesQueueAll", json!({ "refreshOnly": true }))
        }
        "integrity-untracked-files-refresh" => {
            JobItem::new("IntegrityUntrackedFilesQueueAll", json!({ "refreshOnly": true }))
        }
        "integrity-checksum-mismatch-refresh" => JobItem::new("IntegrityChecksumFiles", json!({ "refreshOnly": true })),
        "integrity-missing-files-delete-all" => {
            JobItem::new("IntegrityDeleteReportType", json!({ "type": "missing_file" }))
        }
        "integrity-untracked-files-delete-all" => {
            JobItem::new("IntegrityDeleteReportType", json!({ "type": "untracked_file" }))
        }
        "integrity-checksum-mismatch-delete-all" => {
            JobItem::new("IntegrityDeleteReportType", json!({ "type": "checksum_mismatch" }))
        }
        "face-identity-backfill" => JobItem::new("FaceIdentityBackfill", json!({})),
        "face-suggestion-maintenance" => JobItem::new("FaceSuggestionMaintenance", json!({})),
        "shared-space-person-metadata-backfill" => JobItem::new("SharedSpacePersonMetadataBackfill", json!({})),
        _ => return Err(ApiError::bad_request("Invalid job name")),
    };
    state.jobs.queue(item).await.map_err(|error| ApiError::internal(error.to_string()))
}
