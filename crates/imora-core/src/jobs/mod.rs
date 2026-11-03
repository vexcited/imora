//! gallery's job system: bullmq queues in redis, the same job names and options, and the worker
//! loop the handlers run under.
//! like gallery's api, imora always queues. its `microservices` worker, on unless
//! `IMORA_WORKERS_EXCLUDE` names it, works the queues. they are gallery's own, under its
//! `imora_bull` prefix, so imora and gallery workers can share them.

pub mod db;
pub mod queues;
pub mod worker;

use std::{collections::HashMap, sync::Arc};

use serde_json::{Map, Value, json};
use tokio::sync::OnceCell;

use imora_bullmq::Queue;

/// `QueueName`, in gallery's enum order.
pub const QUEUES: [&str; 26] = [
    "thumbnailGeneration",
    "metadataExtraction",
    "videoConversion",
    "faceDetection",
    "facialRecognition",
    "smartSearch",
    "duplicateDetection",
    "backgroundTask",
    "peopleBackfill",
    "storageTemplateMigration",
    "migration",
    "search",
    "sidecar",
    "library",
    "notifications",
    "backupDatabase",
    "ocr",
    "petDetection",
    "petRecognition",
    "workflow",
    "integrityCheck",
    "editor",
    "storageBackendMigration",
    "classification",
    "qualityAnalysis",
    "spatialScene",
];

/// the queue each job's `@OnJob` handler listens on.
pub fn queue_of(job: &str) -> Option<&'static str> {
    Some(match job {
        "AssetGenerateThumbnails" | "AssetGenerateThumbnailsQueueAll" | "PersonGenerateThumbnail" => {
            "thumbnailGeneration"
        }
        "AssetExtractMetadata" | "AssetExtractMetadataQueueAll" => "metadataExtraction",
        "AssetEncodeVideo" | "AssetEncodeVideoQueueAll" => "videoConversion",
        "AssetDetectFaces" | "AssetDetectFacesQueueAll" => "faceDetection",
        "FacialRecognition"
        | "FacialRecognitionQueueAll"
        | "FaceIdentityMaintenanceAfterRecognition"
        | "SharedSpaceAlbumFaceSync"
        | "SharedSpaceFaceMatch"
        | "SharedSpaceFaceMatchAll"
        | "SharedSpaceFaceMatchPage"
        | "SharedSpaceIdentityReconciliation"
        | "SharedSpaceLibraryFaceSync"
        | "SharedSpacePersonDedup" => "facialRecognition",
        "SmartSearch" | "SmartSearchQueueAll" => "smartSearch",
        "AssetDetectDuplicates" | "AssetDetectDuplicatesQueueAll" => "duplicateDetection",
        "AssetDelete"
        | "AssetDeleteCheck"
        | "AssetEmptyTrash"
        | "AuditTableCleanup"
        | "AuthChallengeCleanup"
        | "FaceRepairScan"
        | "FileDelete"
        | "HlsSessionCleanup"
        | "MemoryCleanup"
        | "MemoryGenerate"
        | "NotificationsCleanup"
        | "PersonCleanup"
        | "SessionCleanup"
        | "SharedSpaceAlbumGrantReconcile"
        | "SharedSpaceAlbumGrantReconcileSweep"
        | "SharedSpaceBulkAddAssets"
        | "SharedSpaceIdentityReconciliationSweep"
        | "TagCleanup"
        | "UserDelete"
        | "UserDeleteCheck"
        | "UserSyncUsage"
        | "VersionCheck" => "backgroundTask",
        "FaceIdentityBackfill"
        | "FaceSuggestionMaintenance"
        | "PersonSuggestionScan"
        | "PersonSuggestionScanQueueAll"
        | "SharedSpaceFaceMatchFromBackfill"
        | "SharedSpacePersonMetadataBackfill"
        | "SpacePersonSuggestionScan"
        | "SpacePersonSuggestionScanQueueAll" => "peopleBackfill",
        "StorageTemplateMigration" | "StorageTemplateMigrationSingle" => "storageTemplateMigration",
        "AssetFileMigration" | "FileMigrationQueueAll" | "PersonFileMigration" => "migration",
        "SidecarCheck" | "SidecarQueueAll" | "SidecarWrite" => "sidecar",
        "LibraryDelete"
        | "LibraryDeleteCheck"
        | "LibraryRemoveAsset"
        | "LibraryScanQueueAll"
        | "LibraryScanAssetsQueueAll"
        | "LibrarySyncAssets"
        | "LibrarySyncFiles"
        | "LibrarySyncFilesQueueAll" => "library",
        "NotifyAlbumInvite" | "NotifyAlbumUpdate" | "NotifyUserSignup" | "SendMail" => "notifications",
        "DatabaseBackup" => "backupDatabase",
        "Ocr" | "OcrQueueAll" => "ocr",
        "PetDetection" | "PetDetectionQueueAll" => "petDetection",
        "PetRecognition" | "PetRecognitionQueueAll" => "petRecognition",
        "WorkflowAssetTrigger" => "workflow",
        "IntegrityChecksumFiles"
        | "IntegrityChecksumFilesRefresh"
        | "IntegrityDeleteReports"
        | "IntegrityDeleteReportType"
        | "IntegrityMissingFiles"
        | "IntegrityMissingFilesQueueAll"
        | "IntegrityMissingFilesRefresh"
        | "IntegrityUntrackedFiles"
        | "IntegrityUntrackedFilesQueueAll"
        | "IntegrityUntrackedRefresh" => "integrityCheck",
        "AssetEditThumbnailGeneration" => "editor",
        "StorageBackendMigrationQueueAll" | "StorageBackendMigrationSingle" => "storageBackendMigration",
        "AssetClassify" | "AssetClassifyQueueAll" => "classification",
        "AssetAnalyzeQuality" | "AssetAnalyzeQualityQueueAll" => "qualityAnalysis",
        "SpatialScene" | "SpatialSceneQueueAll" => "spatialScene",
        _ => return None,
    })
}

/// queues whose concurrency comes from `config.job`, every other one runs one job at a time.
pub fn is_concurrent(queue: &str) -> bool {
    !matches!(
        queue,
        "facialRecognition"
            | "petRecognition"
            | "storageTemplateMigration"
            | "duplicateDetection"
            | "backupDatabase"
            | "storageBackendMigration"
    )
}

/// the queues whose jobs call the machine learning servers, sized by their capacity.
pub fn uses_machine_learning(queue: &str) -> bool {
    matches!(queue, "smartSearch" | "faceDetection" | "ocr" | "petDetection" | "classification" | "spatialScene")
}

/// a job to queue, `JobItem`.
#[derive(Debug, Clone)]
pub struct JobItem {
    pub name: &'static str,
    pub data: Value,
}

impl JobItem {
    pub fn new(name: &'static str, data: Value) -> Self {
        Self { name, data }
    }
}

/// `getJobOptions`: stable ids, delays and priorities for the jobs that have them.
fn job_options(item: &JobItem) -> Option<Map<String, Value>> {
    let data = &item.data;
    let text = |key: &str| data.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    let options = match item.name {
        "NotifyAlbumUpdate" => {
            let mut options = json!({ "jobId": format!("{}/{}", text("id"), text("recipientId")) });
            if let Some(delay) = data.get("delay") {
                options["delay"] = delay.clone();
            }
            options
        }
        "StorageTemplateMigrationSingle" => json!({ "jobId": text("id") }),
        "PersonGenerateThumbnail" => json!({ "priority": 1 }),
        "FacialRecognitionQueueAll" => json!({ "jobId": "FacialRecognitionQueueAll", "removeOnComplete": true }),
        "FaceIdentityBackfill" => {
            if let Some(cursor) = data.get("cursor").and_then(Value::as_str).filter(|c| !c.is_empty()) {
                let stage = data.get("stage").and_then(Value::as_str).unwrap_or("person");
                json!({ "jobId": format!("face-identity-backfill/{stage}/{cursor}"), "removeOnFail": true })
            } else if let Some(id) = data.get("continuationId").and_then(Value::as_str).filter(|c| !c.is_empty()) {
                json!({ "jobId": format!("face-identity-backfill/continuation/{id}"), "removeOnFail": true })
            } else {
                json!({ "jobId": "face-identity-backfill/root", "removeOnFail": true, "removeOnComplete": true })
            }
        }
        "FaceIdentityMaintenanceAfterRecognition" => match data.get("delay") {
            Some(delay) if !delay.is_null() => json!({ "delay": delay, "removeOnFail": true }),
            _ => json!({ "jobId": "face-identity-maintenance-after-recognition", "removeOnFail": true }),
        },
        "FaceSuggestionMaintenance" => {
            json!({ "jobId": "face-suggestion-maintenance", "removeOnComplete": true, "removeOnFail": true })
        }
        "PersonSuggestionScanQueueAll" => {
            json!({ "jobId": "person-suggestion-scan/all", "removeOnComplete": true, "removeOnFail": true })
        }
        "SpacePersonSuggestionScanQueueAll" => {
            json!({ "jobId": "space-person-suggestion-scan/all", "removeOnComplete": true, "removeOnFail": true })
        }
        "PersonSuggestionScan" => {
            let owner = text("ownerId");
            let id = if owner.is_empty() { text("id") } else { format!("{}/{owner}", text("id")) };
            json!({ "jobId": format!("person-suggestion-scan/{id}"), "removeOnComplete": true, "removeOnFail": true })
        }
        "SpacePersonSuggestionScan" => json!({
            "jobId": format!("space-person-suggestion-scan/{}", text("id")), "removeOnComplete": true, "removeOnFail": true
        }),
        "VersionCheck" => json!({ "deduplication": { "id": "VersionCheck" } }),
        "DatabaseBackup" => json!({ "deduplication": { "id": "DatabaseBackup" } }),
        "SharedSpaceBulkAddAssets" => json!({ "jobId": format!("bulk-add-{}-{}", text("spaceId"), text("userId")) }),
        "SharedSpaceAlbumGrantReconcile" => {
            let mut ids: Vec<String> = data["albumIds"]
                .as_array()
                .map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
                .unwrap_or_default();
            ids.sort();
            json!({
                "jobId": format!("space-album-grant-reconcile-{}", ids.join(",")),
                "removeOnComplete": true,
                "removeOnFail": true
            })
        }
        "SharedSpaceAlbumGrantReconcileSweep" => {
            json!({ "jobId": "space-album-grant-reconcile-sweep", "removeOnComplete": true, "removeOnFail": true })
        }
        "SharedSpaceIdentityReconciliationSweep" => json!({
            "jobId": "shared-space-identity-reconciliation-sweep", "removeOnComplete": true, "removeOnFail": true
        }),
        "SharedSpaceFaceMatch" => {
            let prefix = if text("source") == "identity-backfill" {
                "shared-space-face-match/identity-backfill"
            } else {
                "shared-space-face-match"
            };
            json!({ "jobId": format!("{prefix}/{}/{}", text("spaceId"), text("assetId")), "removeOnComplete": true })
        }
        "SharedSpaceFaceMatchFromBackfill" => json!({
            "jobId": format!("shared-space-face-match/from-backfill/{}/{}", text("spaceId"), text("assetId")),
            "removeOnComplete": true
        }),
        "SharedSpaceFaceMatchAll" => json!({
            "jobId": format!("shared-space-face-match-all/{}", text("spaceId")), "removeOnComplete": true, "removeOnFail": true
        }),
        "SharedSpaceFaceMatchPage" => {
            let after = text("afterAssetId");
            let cursor = if after.is_empty() { "start".to_owned() } else { format!("after/{after}") };
            json!({ "jobId": format!("shared-space-face-match-page/{}/{cursor}", text("spaceId")), "removeOnComplete": true })
        }
        "SharedSpacePersonDedup" => {
            let pass = data.get("pass").and_then(Value::as_i64).unwrap_or(0);
            let id = if pass > 1 {
                format!("space-dedup-{}-pass-{pass}", text("spaceId"))
            } else {
                format!("space-dedup-{}", text("spaceId"))
            };
            json!({ "jobId": id, "removeOnComplete": true })
        }
        "SharedSpaceIdentityReconciliation" => {
            let or = |key: &str, fallback: &str| {
                let value = text(key);
                if value.is_empty() { fallback.to_owned() } else { value }
            };
            json!({
                "jobId": format!(
                    "space-identity-reconcile-{}-{}-{}",
                    text("spaceId"),
                    or("userId", "all-members"),
                    or("spacePersonId", "all-people")
                ),
                "removeOnComplete": true
            })
        }
        "SharedSpacePersonMetadataBackfill" => {
            let identity = text("identityId");
            let scope = if identity.is_empty() { "all".to_owned() } else { format!("identity/{identity}") };
            let cursor = text("cursor");
            let id = if cursor.is_empty() {
                format!("shared-space-person-metadata-backfill/{scope}")
            } else {
                format!("shared-space-person-metadata-backfill/{scope}/{cursor}")
            };
            json!({ "jobId": id, "removeOnFail": true })
        }
        "FaceRepairScan" => json!({ "jobId": "FaceRepairScan", "removeOnComplete": true, "removeOnFail": true }),
        _ => return None,
    };
    options.as_object().cloned()
}

/// a job and the bullmq options gallery gives it.
type Prepared = (JobItem, Map<String, Value>);

/// the producer side, shared through the app state.
#[derive(Clone)]
pub struct Jobs(Arc<Inner>);

/// gallery's bullmq prefix.
const PREFIX: &str = "imora_bull";

struct Inner {
    microservices: bool,
    client: redis::Client,
    conn: OnceCell<redis::aio::MultiplexedConnection>,
}

impl Jobs {
    pub fn new(microservices: bool, redis: redis::ConnectionInfo) -> anyhow::Result<Self> {
        let client = redis::Client::open(redis)?;
        Ok(Self(Arc::new(Inner { microservices, client, conn: OnceCell::new() })))
    }

    /// whether this process runs gallery's `microservices` worker.
    pub fn microservices(&self) -> bool {
        self.0.microservices
    }

    pub fn client(&self) -> &redis::Client {
        &self.0.client
    }

    /// the shared redis connection, also used outside the queues.
    pub async fn connection(&self) -> anyhow::Result<redis::aio::MultiplexedConnection> {
        let client = &self.0.client;
        let conn = self.0.conn.get_or_try_init(|| client.get_multiplexed_async_connection()).await?;
        Ok(conn.clone())
    }

    /// the queues an immich or gallery install left under `immich_bull`, moved under imora's prefix.
    pub async fn rename_upstream_queues(&self) -> anyhow::Result<usize> {
        use redis::AsyncCommands;
        let mut conn = self.connection().await?;
        let keys: Vec<String> = {
            let mut iter: redis::AsyncIter<String> = conn.scan_match("immich_bull:*").await?;
            let mut keys = Vec::new();
            while let Some(key) = iter.next_item().await {
                keys.push(key?);
            }
            keys
        };
        for key in &keys {
            let renamed = format!("{PREFIX}{}", &key["immich_bull".len()..]);
            let _: bool = conn.rename_nx(key, &renamed).await?;
        }
        Ok(keys.len())
    }

    pub async fn queue_handle(&self, name: &str) -> anyhow::Result<Queue> {
        Ok(Queue::new(PREFIX, name, self.connection().await?))
    }

    /// `queue(item)`.
    pub async fn queue(&self, item: JobItem) -> anyhow::Result<()> {
        self.queue_all(vec![item]).await
    }

    /// `queueAll(items)`: jobs with an id go one by one, the rest in bulk per queue.
    pub async fn queue_all(&self, items: Vec<JobItem>) -> anyhow::Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let conn = self.connection().await?;
        let mut bulk: HashMap<&'static str, Vec<Prepared>> = HashMap::new();
        let mut order: Vec<&'static str> = Vec::new();
        for item in items {
            let Some(queue_name) = queue_of(item.name) else {
                anyhow::bail!("no queue handles {}", item.name);
            };
            let mut options = job_options(&item).unwrap_or_default();
            let data = if item.data.is_null() { json!({}) } else { item.data.clone() };
            let queue = Queue::new(PREFIX, queue_name, conn.clone());
            if options.contains_key("jobId") || options.contains_key("deduplication") {
                if item.name == "FacialRecognitionQueueAll" {
                    match prepare_facial_recognition(&queue, &data, options).await? {
                        Some(prepared) => options = prepared,
                        None => continue,
                    }
                }
                queue.add(item.name, &data, options).await?;
            } else {
                if !bulk.contains_key(queue_name) {
                    order.push(queue_name);
                }
                bulk.entry(queue_name).or_default().push((JobItem { name: item.name, data }, options));
            }
        }
        for queue_name in order {
            let queue = Queue::new(PREFIX, queue_name, conn.clone());
            for (item, options) in bulk.remove(queue_name).unwrap_or_default() {
                queue.add(item.name, &item.data, options).await?;
            }
        }
        Ok(())
    }
}

const FORCE_FACIAL_RECOGNITION_ID: &str = "FacialRecognitionQueueAll/force";

/// `prepareFacialRecognitionQueueAll`: a forced run replaces a pending one and drains the queue.
async fn prepare_facial_recognition(
    queue: &Queue,
    data: &Value,
    options: Map<String, Value>,
) -> anyhow::Result<Option<Map<String, Value>>> {
    let force = data.get("force").and_then(Value::as_bool) == Some(true);
    let Some(existing) = queue.job("FacialRecognitionQueueAll").await? else {
        if force {
            if let Some(follow_up) = queue.job(FORCE_FACIAL_RECOGNITION_ID).await? {
                let state = queue.state(&follow_up.id).await?;
                if state == "active" && follow_up.data.get("force").and_then(Value::as_bool) == Some(true) {
                    return Ok(None);
                }
            }
            queue.drain(true).await?;
        }
        return Ok(Some(options));
    };

    let state = queue.state(&existing.id).await?;
    if state == "failed" {
        queue.remove(&existing.id).await?;
        if force {
            queue.drain(true).await?;
        }
        return Ok(Some(options));
    }
    if !force {
        return Ok(Some(options));
    }
    if ["waiting", "delayed", "paused"].contains(&state.as_str()) {
        queue.remove(&existing.id).await?;
        queue.drain(true).await?;
        return Ok(Some(options));
    }
    if state == "active" {
        if existing.data.get("force").and_then(Value::as_bool) == Some(true) {
            return Ok(None);
        }
        queue.drain(true).await?;
        if let Some(follow_up) = queue.job(FORCE_FACIAL_RECOGNITION_ID).await?
            && queue.state(&follow_up.id).await? == "failed"
        {
            queue.remove(&follow_up.id).await?;
        }
        let mut options = options;
        options.insert("jobId".into(), Value::from(FORCE_FACIAL_RECOGNITION_ID));
        return Ok(Some(options));
    }
    Ok(Some(options))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_queue_is_known() {
        for job in ["AssetGenerateThumbnails", "SidecarWrite", "AssetClassify", "PersonGenerateThumbnail"] {
            assert!(QUEUES.contains(&queue_of(job).unwrap()));
        }
    }

    #[test]
    fn options_follow_gallery() {
        let item = JobItem::new("NotifyAlbumUpdate", json!({ "id": "a", "recipientId": "b", "delay": 300000 }));
        assert_eq!(Value::Object(job_options(&item).unwrap()), json!({ "jobId": "a/b", "delay": 300000 }));
        let item = JobItem::new("AssetGenerateThumbnails", json!({ "id": "a" }));
        assert!(job_options(&item).is_none());
    }
}
