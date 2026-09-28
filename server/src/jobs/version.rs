//! gallery's `VersionService` release check: on startup and hourly at a random minute, the fork's
//! release endpoint is asked for the latest version, stored, and announced when it is newer.

use std::time::Duration;

use serde_json::{Value, json};

use super::{JobItem, db, worker::JobStatus};
use crate::state::AppState;

/// `DatabaseLock.VersionCheck`.
const LOCK: i64 = 800;
/// the fork's `versionCheck.url`.
const URL: &str = "https://version.opennoodle.de/gallery";

/// `isProduction`, `IMMICH_ENV` defaults to production.
fn production() -> bool {
    std::env::var("IMMICH_ENV").map_or(true, |env| env.is_empty() || env == "production")
}

/// `getLatestRelease`.
async fn latest_release(channel: &str) -> anyhow::Result<Value> {
    let mut url = url::Url::parse(URL)?;
    match channel {
        "stable" => {
            url.query_pairs_mut().append_pair("channel", "stable");
        }
        "releaseCandidate" => {
            url.query_pairs_mut().append_pair("channel", "rc");
        }
        _ => {}
    }
    let response = reqwest::get(url).await.map_err(|e| anyhow::anyhow!("Failed to fetch latest release: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        anyhow::bail!(
            "Failed to fetch latest release: Version check request failed with status {}: {text}",
            status.as_u16()
        );
    }
    Ok(response.json().await?)
}

/// `handleVersionCheck`, the `VersionCheck` job.
pub async fn check(state: AppState, _: Value) -> anyhow::Result<JobStatus> {
    match run(&state).await {
        Ok(status) => Ok(status),
        Err(error) => {
            tracing::warn!("Unable to run version check: {error}");
            Ok(JobStatus::Failed)
        }
    }
}

async fn run(state: &AppState) -> anyhow::Result<JobStatus> {
    if !production() {
        return Ok(JobStatus::Skipped);
    }
    tracing::debug!("Running version check");
    let config = db::config(state).await?;
    if config["newVersionCheck"]["enabled"] != true {
        return Ok(JobStatus::Skipped);
    }

    let stored =
        db::rows(state, r#"select "value" from "system_metadata" where "key" = 'version-check-state'"#, vec![]).await?;
    if let Some(checked_at) = stored.first().and_then(|row| row["value"]["checkedAt"].as_str())
        && let Ok(checked_at) = checked_at.parse::<jiff::Timestamp>()
        && jiff::Timestamp::now().duration_since(checked_at).as_secs_f64() < 50.0
    {
        return Ok(JobStatus::Skipped);
    }

    let channel = config["newVersionCheck"]["channel"].as_str().unwrap_or_default();
    let release = latest_release(channel).await?;
    let metadata = json!({
        "checkedAt": crate::dto::iso(jiff::Timestamp::now()),
        "releaseVersion": release["version"].as_str().unwrap_or_default(),
    });
    db::execute(
        state,
        r#"insert into "system_metadata" ("key", "value") values ('version-check-state', $1::jsonb) on conflict ("key") do update set "value" = $1::jsonb"#,
        vec![metadata.to_string()],
    )
    .await?;

    let notice = crate::socket::events::release_notice(&config, &metadata).map_err(|e| anyhow::anyhow!(e))?;
    if notice["isAvailable"] == true {
        tracing::info!(
            "Found {}, released at {}",
            metadata["releaseVersion"].as_str().unwrap_or_default(),
            release["published_at"].as_str().unwrap_or_default()
        );
        state.socket.broadcast("on_new_release", vec![notice]);
    }
    Ok(JobStatus::Success)
}

/// `onBootstrap` on the worker: a check right away when no other server holds the lock, then the
/// job queued every hour at a random minute.
pub fn start(state: AppState) {
    if !state.jobs.microservices() {
        return;
    }
    tokio::spawn(async move {
        match try_lock(&state).await {
            Ok(true) => {
                check(state.clone(), Value::Null).await.ok();
            }
            Ok(false) => return,
            Err(error) => {
                tracing::warn!("taking the version check lock: {error}");
                return;
            }
        }
        let minute = i8::try_from(rand::random::<u8>() % 60).unwrap_or(0);
        tracing::debug!("Scheduling version check for cron {minute} * * * *");
        loop {
            let now = jiff::Zoned::now();
            let wait = 60.0 - f64::from(now.second()) - f64::from(now.subsec_nanosecond()) / 1e9;
            tokio::time::sleep(Duration::from_secs_f64(wait.max(0.001))).await;
            if jiff::Zoned::now().minute() == minute
                && let Err(error) = state.jobs.queue(JobItem::new("VersionCheck", json!({}))).await
            {
                tracing::warn!("queueing the version check: {error}");
            }
        }
    });
}

/// `tryLock(DatabaseLock.VersionCheck)`, released right away: gallery's api keeps it for good, so a
/// running gallery wins it and imora steps aside.
async fn try_lock(state: &AppState) -> anyhow::Result<bool> {
    let mut connection = state.db();
    let mut tx = connection.transaction().await?;
    let mut sql = crate::db::raw::Sql::default();
    sql.push(&format!("select pg_try_advisory_xact_lock({LOCK})::text"));
    let locked = sql.text(&mut tx).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    tx.commit().await?;
    Ok(locked.as_deref() == Some("true"))
}
