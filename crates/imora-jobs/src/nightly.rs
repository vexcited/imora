//! gallery's `QueueService.handleNightlyJobs`, run by the `NightlyJobs` cron at the configured start
//! time. gallery's api process holds advisory lock 600 while it schedules them, so imora only queues
//! them when it can take that lock, and a gallery next to it keeps scheduling on its own.

use std::time::Duration;

use serde_json::{Value, json};

use super::{JobItem, db};
use imora_core::state::AppState;

// `DatabaseLock.NightlyJobs`.
const LOCK: i64 = 600;

/// the jobs `handleNightlyJobs` queues for `config`, in its order.
fn nightly_jobs(config: &Value) -> Vec<JobItem> {
    let tasks = &config["nightlyTasks"];
    let on = |key: &str| tasks[key].as_bool() == Some(true);
    let mut jobs = Vec::new();
    if on("databaseCleanup") {
        for name in [
            "AssetDeleteCheck",
            "UserDeleteCheck",
            "PersonCleanup",
            "MemoryCleanup",
            "SessionCleanup",
            "AuthChallengeCleanup",
            "HlsSessionCleanup",
            "AuditTableCleanup",
        ] {
            jobs.push(JobItem::new(name, Value::Null));
        }
    }
    if on("generateMemories") {
        jobs.push(JobItem::new("MemoryGenerate", Value::Null));
    }
    if on("syncQuotaUsage") {
        jobs.push(JobItem::new("UserSyncUsage", Value::Null));
    }
    if on("missingThumbnails") {
        jobs.push(JobItem::new("AssetGenerateThumbnailsQueueAll", json!({ "force": false })));
    }
    if on("clusterNewFaces") {
        // gallery also sweeps its shared spaces here, which imora does not have.
        jobs.push(JobItem::new("FacialRecognitionQueueAll", json!({ "force": false, "nightly": true })));
    }
    if on("clusterNewPets") {
        jobs.push(JobItem::new("PetRecognitionQueueAll", json!({ "force": false, "nightly": true })));
    }
    jobs
}

/// `asNightlyTasksCron`: `startTime` is `HH:mm` in the server's zone.
fn start_time(config: &Value) -> Option<(i8, i8)> {
    let (hours, minutes) = config["nightlyTasks"]["startTime"].as_str()?.split_once(':')?;
    Some((hours.parse().ok()?, minutes.parse().ok()?))
}

/// queues the nightly jobs when no other server holds the lock, gallery's api holds it for good.
async fn run(state: &AppState, config: &Value) -> anyhow::Result<()> {
    let mut db = state.db();
    let mut tx = db.transaction().await?;
    let mut sql = imora_core::db::raw::Sql::default();
    sql.push(&format!("select pg_try_advisory_xact_lock({LOCK})::text"));
    let locked = sql.text(&mut tx).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    if locked.as_deref() != Some("true") {
        tracing::debug!("another server schedules the nightly jobs");
        return Ok(());
    }
    state.jobs.queue_all(nightly_jobs(config)).await?;
    // held until the jobs are queued, so a second imora ticking at the same minute skips.
    tx.commit().await?;
    Ok(())
}

/// wakes at every minute and runs the nightly jobs when the clock reaches `startTime`, reading the
/// config each time so a changed start time applies like gallery's `ConfigUpdate` reschedule.
pub fn start(state: AppState) {
    if !state.jobs.microservices() {
        return;
    }
    tokio::spawn(async move {
        loop {
            let now = jiff::Zoned::now();
            let wait = 60.0 - f64::from(now.second()) - f64::from(now.subsec_nanosecond()) / 1e9;
            tokio::time::sleep(Duration::from_secs_f64(wait.max(0.001))).await;

            let now = jiff::Zoned::now();
            let config = match db::config(&state).await {
                Ok(config) => config,
                Err(error) => {
                    tracing::warn!("reading the config for the nightly jobs: {error}");
                    continue;
                }
            };
            if start_time(&config) == Some((now.hour(), now.minute())) {
                tracing::info!("Queueing nightly jobs");
                if let Err(error) = run(&state, &config).await {
                    tracing::error!("queueing the nightly jobs: {error}");
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_task_switches() {
        let config = json!({ "nightlyTasks": {
            "startTime": "00:00", "databaseCleanup": true, "generateMemories": false, "syncQuotaUsage": true,
            "missingThumbnails": true, "clusterNewFaces": false, "clusterNewPets": true}});
        let names: Vec<&str> = nightly_jobs(&config).iter().map(|j| j.name).collect();
        assert_eq!(names[0], "AssetDeleteCheck");
        assert!(names.contains(&"UserSyncUsage") && names.contains(&"PetRecognitionQueueAll"));
        assert!(!names.contains(&"MemoryGenerate") && !names.contains(&"FacialRecognitionQueueAll"));
        assert_eq!(start_time(&json!({ "nightlyTasks": { "startTime": "03:30" } })), Some((3, 30)));

        let config = json!({ "nightlyTasks": { "databaseCleanup": true, "generateMemories": true }});
        let names: Vec<&str> = nightly_jobs(&config).iter().map(|j| j.name).collect();
        assert!(names.contains(&"MemoryCleanup") && names.contains(&"MemoryGenerate"));

        let everything = json!({ "nightlyTasks": { "databaseCleanup": true, "generateMemories": true,
            "syncQuotaUsage": true, "missingThumbnails": true, "clusterNewFaces": true, "clusterNewPets": true }});
        for job in nightly_jobs(&everything) {
            assert!(crate::handlers::HANDLERS.jobs.contains_key(job.name), "{} has no handler", job.name);
        }
    }
}
