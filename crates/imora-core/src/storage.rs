//! gallery's `StorageCore`: where generated files live, and moving generated and original files with
//! a move history, so a move a crash interrupted finishes on the next attempt.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::{jobs::db, state::AppState};

/// `StorageCore.getNestedPath(folder, ownerId, filename)`.
pub fn nested_path(state: &AppState, folder: &str, owner: &str, filename: &str) -> PathBuf {
    let prefix: String = filename.chars().take(2).collect();
    let second: String = filename.chars().skip(2).take(2).collect();
    state.config.media_location.join(folder).join(owner).join(prefix).join(second).join(filename)
}

/// `StorageCore.moveFile` for an original or a sidecar, finishing a move a crash interrupted.
pub async fn move_file(
    state: &AppState,
    entity: &str,
    owner: Option<&str>,
    path_type: &str,
    old_path: &str,
    new_path: &str,
    asset_info: Option<(i64, &str)>,
) -> anyhow::Result<()> {
    if old_path.is_empty() || old_path == new_path || !Path::new(old_path).is_absolute() {
        return Ok(());
    }
    if let Some(parent) = Path::new(new_path).parent() {
        std::fs::create_dir_all(parent)?;
    }
    let existing = db::rows(
        state,
        r#"select * from "move_history" where "entityId" = $1::uuid and "pathType" = $2"#,
        vec![entity.to_owned(), path_type.to_owned()],
    )
    .await?;
    let moved = match existing.into_iter().next() {
        Some(previous) => {
            let (prev_old, prev_new) = (previous["oldPath"].as_str().unwrap_or_default(), previous["newPath"].as_str().unwrap_or_default());
            tracing::info!("Attempting to finish incomplete move: {prev_old} => {prev_new}");
            let actual = if Path::new(prev_old).exists() {
                prev_old
            } else if Path::new(prev_new).exists() {
                prev_new
            } else {
                tracing::warn!("Unable to complete move. File does not exist at either location.");
                return Ok(());
            };
            if actual == prev_new && !contents_match(state, prev_old, prev_new, asset_info).await? {
                tracing::error!("Skipping move as file verification failed, old file is missing and new file is different to what was expected");
                return Ok(());
            }
            let id = previous["id"].as_str().unwrap_or_default().to_owned();
            db::returning(
                state,
                r#"update "move_history" set "id" = $1::uuid, "oldPath" = $2, "newPath" = $3 where "id" = $4::uuid returning *"#,
                vec![id.clone(), actual.to_owned(), new_path.to_owned(), id],
            )
            .await?
            .into_iter()
            .next()
        }
        None => db::returning(
            state,
            r#"insert into "move_history" ("entityId", "pathType", "oldPath", "newPath") values ($1::uuid, $2, $3, $4) returning *"#,
            vec![entity.to_owned(), path_type.to_owned(), old_path.to_owned(), new_path.to_owned()],
        )
        .await?
        .into_iter()
        .next()}
    .ok_or_else(|| anyhow::anyhow!("no move history row"))?;

    if path_type == "original" && asset_info.is_none() {
        tracing::warn!("Unable to complete move. Missing asset info for {entity}");
        return Ok(());
    }
    let from = moved["oldPath"].as_str().unwrap_or_default().to_owned();
    if from != new_path {
        tracing::debug!("Attempting to rename file: {from} => {new_path}");
        if let Err(error) = std::fs::rename(&from, new_path) {
            if error.raw_os_error() != Some(libc_exdev()) {
                tracing::warn!(
                    "Unable to complete move. Error renaming file with code {:?} and message: {error}",
                    error.kind()
                );
                return Ok(());
            }
            tracing::debug!("Unable to rename file. Falling back to copy, verify and delete");
            std::fs::copy(&from, new_path)?;
            if !contents_match(state, &from, new_path, asset_info).await? {
                tracing::warn!("Skipping move due to file size mismatch");
                std::fs::remove_file(new_path)?;
                return Ok(());
            }
            let metadata = std::fs::metadata(&from)?;
            let file = std::fs::File::options().write(true).open(new_path)?;
            file.set_times(
                std::fs::FileTimes::new().set_accessed(metadata.accessed()?).set_modified(metadata.modified()?),
            )?;
            if let Err(error) = std::fs::remove_file(&from) {
                tracing::warn!("Unable to delete old file, it will now no longer be tracked by Immich: {error}");
            }
        }
    }

    save_path(state, path_type, entity, new_path, owner).await?;
    db::execute(
        state,
        r#"delete from "move_history" where "id" = $1::uuid"#,
        vec![moved["id"].as_str().unwrap_or_default().to_owned()],
    )
    .await?;
    Ok(())
}

const fn libc_exdev() -> i32 {
    18
}

/// `verifyNewPathContentsMatchesExpected`: the size, and the checksum when the admin asks for it.
async fn contents_match(
    state: &AppState,
    old: &str,
    new: &str,
    asset_info: Option<(i64, &str)>,
) -> anyhow::Result<bool> {
    let old_size = match asset_info {
        Some((size, _)) => size,
        None => std::fs::metadata(old)?.len() as i64,
    };
    let new_size = std::fs::metadata(new)?.len() as i64;
    if new_size != old_size {
        tracing::warn!("Unable to complete move. File size mismatch: {new_size} !== {old_size}");
        return Ok(false);
    }
    let config = db::config(state).await?;
    if let Some((_, checksum)) = asset_info
        && config.pointer("/storageTemplate/hashVerificationEnabled").and_then(Value::as_bool) == Some(true)
    {
        use sha1::Digest;
        let bytes = std::fs::read(new)?;
        let actual: String = sha1::Sha1::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        if actual != checksum {
            tracing::warn!("Unable to complete move. File checksum mismatch");
            return Ok(false);
        }
    }
    Ok(true)
}

/// `savePath`: where the database records the file of each path type.
async fn save_path(state: &AppState, path_type: &str, id: &str, path: &str, owner: Option<&str>) -> anyhow::Result<()> {
    match path_type {
        "original" => {
            db::execute(
                state,
                r#"update "asset" set "id" = $1::uuid, "originalPath" = $2 where "id" = $3::uuid"#,
                vec![id.to_owned(), path.to_owned(), id.to_owned()],
            )
            .await?;
        }
        "fullsize" | "encoded_video" | "thumbnail" | "preview" | "sidecar" => {
            db::execute(
                state,
                r#"insert into "asset_file" ("assetId", "type", "path") values ($1::uuid, $2, $3) on conflict ("assetId", "type", "isEdited") do update set "path" = "excluded"."path""#,
                vec![id.to_owned(), path_type.to_owned(), path.to_owned()],
            )
            .await?;
        }
        "face" => {
            let Some(owner) = owner else {
                tracing::warn!("Unable to save person path without an owner");
                return Ok(());
            };
            db::execute(
                state,
                r#"update "person" set "ownerId" = $1::uuid, "personGroupId" = $2::uuid, "thumbnailPath" = $3 where "person"."ownerId" = $4::uuid and "person"."personGroupId" = $5::uuid"#,
                vec![owner.to_owned(), id.to_owned(), path.to_owned(), owner.to_owned(), id.to_owned()],
            )
            .await?;
        }
        other => tracing::warn!("Unexpected path type: {other}"),
    }
    Ok(())
}

/// `removeEmptyDirs`, depth first, the root itself kept.
pub fn remove_empty_dirs(directory: &Path, remove_self: bool) {
    let Ok(metadata) = std::fs::symlink_metadata(directory) else { return };
    if !metadata.is_dir() {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(directory) {
        for entry in entries.flatten() {
            remove_empty_dirs(&entry.path(), true);
        }
    }
    if remove_self
        && std::fs::read_dir(directory).is_ok_and(|mut e| e.next().is_none())
        && let Err(error) = std::fs::remove_dir(directory)
    {
        tracing::warn!("Attempted to remove directory, but failed: {error}");
    }
}

/// `StorageService.onBootstrap`'s media location check: when the media folder moved since the last
/// start, every stored path is rewritten from the old folder to the new one, like gallery does.
pub async fn sync_media_location(state: &AppState) -> anyhow::Result<()> {
    const LOCK: i64 = 700;
    let current = state.config.media_location.to_string_lossy().trim_end_matches('/').to_string();
    let mut db = state.db();
    let mut tx = db.transaction().await?;
    let mut sql = crate::db::raw::Sql::default();
    sql.push(&format!("select pg_advisory_xact_lock({LOCK})::text"));
    sql.text(&mut tx).await.map_err(|e| anyhow::anyhow!("{}", e.message))?;

    let mut sql = crate::db::raw::Sql::default();
    sql.push(r#"select "path" from "asset_file" limit 3"#);
    let sample = sql.text(&mut tx).await.map_err(|e| anyhow::anyhow!("{}", e.message))?;
    let mut sql = crate::db::raw::Sql::default();
    sql.push(r#"select "value"->>'location' from "system_metadata" where "key" = 'MediaLocation'"#);
    let saved = sql.text(&mut tx).await.map_err(|e| anyhow::anyhow!("{}", e.message))?.filter(|s| !s.is_empty());

    if let Some(path) = sample {
        let previous = match &saved {
            Some(saved) => saved.clone(),
            None if std::env::var_os("IMORA_MEDIA_LOCATION").is_some() => current.clone(),
            None if path.starts_with("upload/") => "upload".into(),
            None => "/usr/src/app/upload".into(),
        };
        let previous = previous.trim_end_matches('/').to_string();
        if previous != current {
            tracing::info!("Media location changed (from={previous}, to={current})");
            if !path.starts_with(&previous) {
                anyhow::bail!(
                    "Detected an inconsistent media location. For more information, see https://docs.immich.app/errors#inconsistent-media-location"
                );
            }
            tracing::warn!(
                "Detected a change to media location, performing an automatic migration of file paths from {previous} to {current}, this may take awhile"
            );
            let pattern = format!("^{}", regex::escape(&previous));
            for (table, column) in [
                ("asset", "originalPath"),
                ("asset_file", "path"),
                ("person", "thumbnailPath"),
                ("user", "profileImagePath"),
            ] {
                let mut sql = crate::db::raw::Sql::default();
                let (from, to) = (sql.param(&pattern), sql.param(&current));
                sql.push(&format!(r#"update "{table}" set "{column}" = regexp_replace("{column}", {from}, {to})"#));
                sql.execute(&mut tx).await.map_err(|e| anyhow::anyhow!("{}", e.message))?;
            }
        }
    }

    if saved.as_deref() != Some(current.as_str()) {
        let mut sql = crate::db::raw::Sql::default();
        let value = sql.param(serde_json::json!({ "location": current }));
        sql.push(&format!(
            r#"insert into "system_metadata" ("key", "value") values ('MediaLocation', {value}::jsonb)
              on conflict ("key") do update set "value" = excluded."value""#
        ));
        sql.execute(&mut tx).await.map_err(|e| anyhow::anyhow!("{}", e.message))?;
    }
    tx.commit().await?;
    Ok(())
}
