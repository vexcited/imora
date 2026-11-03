//! gallery's `UserService.handleUserDeleteCheck` and `handleUserDelete`: users deleted longer than
//! the configured delay, or deleted with `force`, lose their files and rows, then every client hears
//! `on_user_delete`.

use serde_json::{Value, json};

use super::{JobItem, db, worker::JobStatus};
use imora_core::state::AppState;
use imora_js as js;

/// luxon's `DateTime.now().minus({ days })`, calendar days in the server's zone.
fn days_ago(days: i64) -> anyhow::Result<jiff::Timestamp> {
    Ok(jiff::Zoned::now().checked_sub(jiff::Span::new().days(days))?.timestamp())
}

fn delete_delay(config: &Value) -> i64 {
    config["user"]["deleteDelay"].as_i64().unwrap_or(7)
}

/// `UserDeleteCheck`: every user deleted before the delay gets a `UserDelete`.
pub async fn check(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    let before = js::iso(days_ago(delete_delay(&config))?);
    let users =
        db::rows(&state, r#"select "id" from "user" where "user"."deletedAt" < $1::timestamptz"#, vec![before]).await?;
    let jobs = users.iter().map(|user| JobItem::new("UserDelete", json!({ "id": user["id"] }))).collect();
    state.jobs.queue_all(jobs).await?;
    Ok(JobStatus::Success)
}

/// `rm -rf`, a folder that is not there is fine.
async fn unlink_dir(path: &std::path::Path) -> anyhow::Result<()> {
    match tokio::fs::remove_dir_all(path).await {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// `UserDelete`.
pub async fn delete(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    let Some(id) = data["id"].as_str() else { return Ok(JobStatus::Success) };
    let rows = db::rows(
        &state,
        r#"select "id", "storageLabel", "deletedAt" from "user" where "user"."id" = $1::uuid"#,
        vec![id.to_string()],
    )
    .await?;
    let Some(user) = rows.first() else { return Ok(JobStatus::Success) };

    let force = data["force"].as_bool() == Some(true);
    let deleted_at = user["deletedAt"].as_str().and_then(|value| value.parse::<jiff::Timestamp>().ok());
    let ready = deleted_at.is_some_and(|deleted| days_ago(delete_delay(&config)).is_ok_and(|limit| limit > deleted));
    if !force && !ready {
        tracing::warn!("Skipped user that was not ready for deletion: id={id}");
        return Ok(JobStatus::Success);
    }

    tracing::info!("Deleting user: {id}");
    let media = &state.config.media_location;
    let label = user["storageLabel"].as_str().filter(|label| !label.is_empty()).unwrap_or(id);
    let folders = [
        media.join("library").join(label),
        media.join("upload").join(id),
        media.join("profile").join(id),
        media.join("thumbs").join(id),
        media.join("encoded-video").join(id),
    ];
    for folder in &folders {
        tracing::warn!("Removing user from filesystem: {}", folder.display());
        unlink_dir(folder).await?;
    }

    tracing::warn!("Removing user from database: {id}");
    // gallery's `AlbumDelete` listener only cleans shared space face projections.
    let linked = db::rows(
        &state,
        r#"select "album"."id" from "album" inner join "album_user" on "album_user"."albumId" = "album"."id"
             and "album_user"."userId" = $1::uuid and "album_user"."role" = 'owner'
           inner join "shared_space_album" on "shared_space_album"."albumId" = "album"."id""#,
        vec![id.to_string()],
    )
    .await?;
    if !linked.is_empty() {
        anyhow::bail!("deleting a user with albums in shared spaces is not supported by imora");
    }
    db::execute(
        &state,
        r#"delete from "album" where exists (select from "album_user" where "album_user"."albumId" = "album"."id"
             and "album_user"."role" = 'owner' and "album_user"."userId" = $1::uuid)"#,
        vec![id.to_string()],
    )
    .await?;
    db::execute(&state, r#"delete from "user" where "id" = $1::uuid"#, vec![id.to_string()]).await?;

    state.socket.broadcast("on_user_delete", vec![Value::from(id)]);
    Ok(JobStatus::Success)
}

/// `AuthChallengeCleanup`: the passkey challenges nobody answered in time.
/// `SessionCleanup`: sessions unused for 90 days or past their expiry are signed out.
pub async fn session_cleanup(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    let before = js::iso(days_ago(90)?);
    let count = db::execute(
        &state,
        r#"delete from "session" where "updatedAt" <= $1::timestamptz or ("expiresAt" is not null and "expiresAt" <= now())"#,
        vec![before],
    )
    .await?;
    tracing::info!("Deleted {count} expired session tokens");
    Ok(JobStatus::Success)
}

/// `UserSyncUsage`: every user's quota usage counted again from the size of their originals.
pub async fn sync_usage(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    if config["storageUsage"]["includeDerivatives"] == true {
        tracing::warn!("Skipped syncing quota usage: counting generated files is not supported yet");
        return Ok(JobStatus::Skipped);
    }
    db::execute(
        &state,
        r#"update "user" set "quotaUsageInBytes" = (select coalesce(sum("asset_exif"."fileSizeInByte"), 0) from "asset" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where "asset"."libraryId" is null and "asset"."ownerId" = "user"."id"), "updatedAt" = now() where "user"."deletedAt" is null"#,
        vec![],
    )
    .await?;
    Ok(JobStatus::Success)
}

pub async fn auth_challenge_cleanup(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    let count = imora_core::passkeys::delete_expired_challenges(&mut state.db()).await?;
    if count > 0 {
        tracing::info!("Deleted {count} expired auth challenges");
    }
    Ok(JobStatus::Success)
}
