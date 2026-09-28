//! the client events gallery's services send, from the same actions.

use std::time::Duration;

use serde_json::{Value, json};
use uuid::Uuid;

use super::semver::{self, Version};
use crate::{db::raw::Sql, routes::COMPAT_VERSION, state::AppState, system_config};

fn server_version() -> Version {
    let (major, minor, patch) = COMPAT_VERSION;
    Version::parse(&format!("{major}.{minor}.{patch}")).expect("server version")
}

/// `VersionService.onWebsocketConnection`: the server version, then the last release check when
/// checks are on. a release gallery cannot parse fails the connection like its handler throwing.
pub async fn websocket_connect(state: &AppState, user_id: Uuid) -> Result<(), String> {
    let user = user_id.to_string();
    state.socket.send("on_server_version", &user, vec![server_version().to_json()]);

    let mut db = state.db();
    let config = system_config::load_value(&mut db).await.map_err(|e| e.message)?;
    if config["newVersionCheck"]["enabled"] != Value::Bool(true) {
        return Ok(());
    }
    let mut sql = Sql::default();
    sql.push(r#"select value::text from system_metadata where key = 'version-check-state'"#);
    let Some(text) = sql.text(&mut db).await.map_err(|e| e.message)? else {
        return Ok(());
    };
    let metadata: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    state.socket.send("on_new_release", &user, vec![release_notice(&config, &metadata)?]);
    Ok(())
}

/// `asNotification`: how the stored release check compares to this server.
pub fn release_notice(config: &Value, metadata: &Value) -> Result<Value, String> {
    let current = server_version();
    let release_text = metadata["releaseVersion"].as_str().unwrap_or_default();
    let release = Version::parse(release_text).ok_or_else(|| format!("Invalid Version: {release_text}"))?;
    let include_prerelease = config["newVersionCheck"]["channel"] == "releaseCandidate";

    let mut notice = serde_json::Map::new();
    notice.insert("isAvailable".into(), Value::Bool(semver::is_newer(&current, &release, include_prerelease)));
    if let Some(checked_at) = metadata.get("checkedAt") {
        notice.insert("checkedAt".into(), checked_at.clone());
    }
    notice.insert("serverVersion".into(), current.to_json());
    notice.insert("releaseVersion".into(), release.to_json());
    notice.insert("type".into(), semver::diff(&current, &release).map_or(Value::Null, Value::from));
    Ok(Value::Object(notice))
}

/// `onSessionDelete`, half a second after the response.
pub fn session_delete(state: &AppState, session_id: Uuid) {
    let state = state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let id = session_id.to_string();
        state.socket.send("on_session_delete", &id, vec![Value::from(id.clone())]);
    });
}

fn ids(ids: &[Uuid]) -> Value {
    Value::Array(ids.iter().map(|id| Value::from(id.to_string())).collect())
}

/// `AssetTrashAll`.
pub fn assets_trashed(state: &AppState, user_id: Uuid, asset_ids: &[Uuid]) {
    state.socket.send("on_asset_trash", &user_id.to_string(), vec![ids(asset_ids)]);
}

/// `AssetRestoreAll`.
pub fn assets_restored(state: &AppState, user_id: Uuid, asset_ids: &[Uuid]) {
    state.socket.send("on_asset_restore", &user_id.to_string(), vec![ids(asset_ids)]);
}

/// `AlbumUpdate`, every member of the album is told, the one who changed it included.
/// `onStackCreate`, `onStackUpdate`, `onStackDelete` and `onStacksDelete`.
pub fn stack_updated(state: &AppState, user_id: Uuid) {
    state.socket.send("on_asset_stack_update", &user_id.to_string(), vec![]);
}

pub fn album_updated(state: &AppState, album_id: Uuid, user_ids: &[Uuid]) {
    for user in user_ids {
        state.socket.send("on_album_update", &user.to_string(), vec![Value::from(album_id.to_string())]);
    }
}

/// `ConfigUpdate`: every client reloads the config, and gallery's nodes reload theirs.
pub fn config_updated(state: &AppState, old: Value, new: Value) {
    state.socket.broadcast("on_config_update", vec![]);
    state.socket.server_send("ConfigUpdate", vec![json!({ "oldConfig": old, "newConfig": new })]);
}

/// `on_notification` with `mapNotification` of a new row.
pub fn notification(state: &AppState, user_id: Uuid, notification: Value) {
    state.socket.send("on_notification", &user_id.to_string(), vec![notification]);
}
