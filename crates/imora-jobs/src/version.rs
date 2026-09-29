//! gallery's `VersionService`: on startup and hourly at a random minute, imora's forgejo repository
//! is asked for its latest release, stored, and announced when it is newer. startup also records the
//! version in the server's history.

use std::time::Duration;

use serde_json::{Value, json};

use super::{JobItem, db, worker::JobStatus};
use imora_core::state::AppState;
use imora_js as js;

/// `DatabaseLock.VersionCheck`.
const LOCK: i64 = 800;
/// `DatabaseLock.VersionHistory`.
const HISTORY_LOCK: i64 = 500;
/// imora's releases, forgejo answers like the github api upstream immich reads.
const RELEASES: &str = "https://code.vexcited.com/api/v1/repos/imora/imora/releases";

fn current_version() -> String {
    let (major, minor, patch) = imora_core::config::VERSION;
    format!("{major}.{minor}.{patch}")
}

/// `isProduction`, `IMMICH_ENV` defaults to production.
fn production() -> bool {
    std::env::var("IMMICH_ENV").map_or(true, |env| env.is_empty() || env == "production")
}

/// `getLatestRelease`: the newest release, prereleases included on the release candidate channel.
/// none published yet reads as this version, so nothing is announced.
async fn latest_release(channel: &str) -> anyhow::Result<Value> {
    let url = if channel == "releaseCandidate" { format!("{RELEASES}?limit=1") } else { format!("{RELEASES}/latest") };
    let response = reqwest::get(url).await.map_err(|e| anyhow::anyhow!("Failed to fetch latest release: {e}"))?;
    let status = response.status();
    let none = || json!({ "tag_name": format!("v{}", current_version()) });
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(none());
    }
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        anyhow::bail!(
            "Failed to fetch latest release: Version check request failed with status {}: {text}",
            status.as_u16()
        );
    }
    let body: Value = response.json().await?;
    Ok(match body {
        Value::Array(releases) => releases.into_iter().next().unwrap_or_else(none),
        release => release,
    })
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
        "checkedAt": js::iso(jiff::Timestamp::now()),
        "releaseVersion": release["tag_name"].as_str().unwrap_or_default()});
    db::execute(
        state,
        r#"insert into "system_metadata" ("key", "value") values ('version-check-state', $1::jsonb) on conflict ("key") do update set "value" = $1::jsonb"#,
        vec![metadata.to_string()],
    )
    .await?;

    let notice = imora_core::socket::events::release_notice(&config, &metadata).map_err(|e| anyhow::anyhow!(e))?;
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
        if let Err(error) = record_history(&state).await {
            tracing::warn!("recording the version history: {error}");
        }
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
    let mut sql = imora_core::db::raw::Sql::default();
    sql.push(&format!("select pg_try_advisory_xact_lock({LOCK})::text"));
    let locked = sql.text(&mut tx).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    tx.commit().await?;
    Ok(locked.as_deref() == Some("true"))
}

/// `onBootstrap`'s history step: the version is added when it differs from the last one recorded.
async fn record_history(state: &AppState) -> anyhow::Result<()> {
    let current = current_version();
    let mut connection = state.db();
    let mut tx = connection.transaction().await?;
    let mut sql = imora_core::db::raw::Sql::default();
    sql.push(&format!("select pg_advisory_xact_lock({HISTORY_LOCK})::text"));
    sql.text(&mut tx).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let mut sql = imora_core::db::raw::Sql::default();
    sql.push(r#"select "version" from "version_history" order by "createdAt" desc limit 1"#);
    let previous = sql.text(&mut tx).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    if previous.as_deref() == Some(current.as_str()) {
        tx.commit().await?;
        return Ok(());
    }
    if previous.is_some() {
        tracing::info!("Adding {current} to upgrade history");
    }
    let mut sql = imora_core::db::raw::Sql::default();
    let version = sql.param(&current);
    sql.push(&format!(r#"insert into "version_history" ("version") values ({version})"#));
    sql.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    tx.commit().await?;

    // servers upgraded from before 1.129.0 generate their memories again.
    let old = previous
        .as_deref()
        .and_then(imora_core::socket::semver::Version::parse)
        .zip(imora_core::socket::semver::Version::parse("1.129.0"))
        .is_some_and(|(previous, cutoff)| imora_core::socket::semver::is_newer(&previous, &cutoff, true));
    if old {
        state.jobs.queue(JobItem::new("MemoryGenerate", json!({}))).await?;
    }
    Ok(())
}
