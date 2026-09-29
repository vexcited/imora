//! gallery's maintenance mode: `MaintenanceService` while the server runs normally, and
//! `MaintenanceWorkerService`, the small server it restarts into, which only answers the maintenance
//! routes until an admin holding the maintenance token ends it.
//!
//! gallery restarts by exiting with code 7 for its supervisor to boot the workers again. imora is one
//! process, so it closes its server and executes itself again, which reads the mode afresh.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};

use crate::{
    error::{ApiError, ApiResult},
    http::validate::{Dto, Validator},
    jobs::db,
    state::AppState,
};

pub const ACTIONS: [&str; 4] = ["start", "end", "select_database_restore", "restore_database"];

// `DatabaseLock.MaintenanceOperation`.
const OPERATION_LOCK: i64 = 621;

// `StorageFolder`, in its declaration order.
const FOLDERS: [&str; 6] = ["encoded-video", "library", "upload", "profile", "thumbs", "backups"];

/// `SetMaintenanceModeDto`.
pub struct SetMode {
    pub action: String,
    pub restore_backup_filename: Option<String>,
}

impl Dto for SetMode {
    fn validate(v: &mut Validator) -> Self {
        let action = v.enum_value("action", &ACTIONS);
        let restore_backup_filename = v.optional_string("restoreBackupFilename");
        if !v.has_aborting_issue() {
            let named = restore_backup_filename.as_ref().is_some_and(|name| !name.is_empty());
            v.refine(
                "restoreBackupFilename",
                action != "restore_database" || named,
                "Backup filename is required when action is restore_database",
            );
        }
        Self { action, restore_backup_filename }
    }
}

impl SetMode {
    /// the dto as zod outputs it, which is what gallery stores and hands the worker.
    pub fn to_json(&self) -> Value {
        let mut value = json!({ "action": self.action });
        if let Some(name) = &self.restore_backup_filename {
            value["restoreBackupFilename"] = Value::from(name.as_str());
        }
        value
    }
}

/// `MaintenanceLoginDto`.
pub struct Login {
    pub token: Option<String>,
}

impl Dto for Login {
    fn validate(v: &mut Validator) -> Self {
        Self { token: v.optional_string("token") }
    }
}

/// `SystemMetadataKey.MaintenanceMode`, off when never set.
pub async fn read_mode(db: &mut crate::db::Db) -> anyhow::Result<Value> {
    let mut sql = crate::db::raw::Sql::default();
    sql.push(r#"select "value"::text from "system_metadata" where "key" = 'maintenance-mode'"#);
    let text = sql.text(db).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    Ok(match text {
        Some(text) => serde_json::from_str(&text)?,
        None => json!({ "isMaintenanceMode": false }),
    })
}

/// the statuses other nodes send, kept by the maintenance server.
pub fn listen(state: AppState) {
    let Some(worker) = state.maintenance.clone() else { return };
    let mut events = state.socket.server_events();
    tokio::spawn(async move {
        while let Ok((name, payload)) = events.recv().await {
            if name == "MaintenanceStatus" {
                worker.replace_status(payload);
            }
        }
    });
}

/// `CliService.enableMaintenanceMode` and `disableMaintenanceMode`, the restart sent like
/// `sendOneShotAppRestart`.
pub async fn command(state: &AppState, enable: bool) -> anyhow::Result<String> {
    let current = read_mode(&mut state.db()).await?;
    let active = current["isMaintenanceMode"].as_bool() == Some(true);
    let config = db::config(state).await?;
    if !enable {
        if !active {
            return Ok("The server is already out of maintenance mode!".into());
        }
        let value = json!({ "isMaintenanceMode": false });
        set_mode(state, &value).await?;
        state.socket.broadcast("AppRestartV1", vec![value.clone()]);
        state.socket.server_send("AppRestart", vec![value]);
        return Ok("Maintenance mode has been disabled.".into());
    }
    if active {
        let url = login_url(&config, current["secret"].as_str().unwrap_or_default(), "cli-admin");
        return Ok(format!("The server is already in maintenance mode!\n\nLog in using the following URL:\n{url}"));
    }
    let secret = generate_secret();
    set_mode(state, &json!({ "isMaintenanceMode": true, "secret": secret, "action": { "action": "start" } })).await?;
    let event = json!({ "isMaintenanceMode": true });
    state.socket.broadcast("AppRestartV1", vec![event.clone()]);
    state.socket.server_send("AppRestart", vec![event]);
    Ok(format!(
        "Maintenance mode has been enabled.\n\nLog in using the following URL:\n{}",
        login_url(&config, &secret, "cli-admin")
    ))
}

async fn set_mode(state: &AppState, value: &Value) -> anyhow::Result<()> {
    db::execute(
        state,
        r#"insert into "system_metadata" ("key", "value") values ('maintenance-mode', $1::jsonb)
           on conflict ("key") do update set "value" = $1::jsonb"#,
        vec![value.to_string()],
    )
    .await?;
    Ok(())
}

/// `generateMaintenanceSecret`: 64 random bytes as hex.
fn generate_secret() -> String {
    let mut bytes = [0u8; 64];
    rand::Rng::fill_bytes(&mut rand::rng(), &mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `signMaintenanceJwt`: jose's `SignJWT` with `HS256`, issued now, expiring in 4 hours.
pub fn sign(secret: &str, username: &str) -> String {
    let now = jiff::Timestamp::now().as_second();
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"HS256"}"#);
    let payload = json!({ "username": username, "iat": now, "exp": now + 4 * 60 * 60 });
    let message = format!("{header}.{}", URL_SAFE_NO_PAD.encode(payload.to_string()));
    let key = jsonwebtoken::EncodingKey::from_secret(secret.as_bytes());
    let signature = jsonwebtoken::crypto::sign(message.as_bytes(), &key, jsonwebtoken::Algorithm::HS256)
        .expect("hmac keys of any length");
    format!("{message}.{signature}")
}

/// `jwtVerify`: the payload of a valid, unexpired token signed with `secret`.
fn verify(secret: &str, token: &str) -> Option<Value> {
    let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS256);
    validation.leeway = 0;
    validation.required_spec_claims.clear();
    validation.validate_exp = true;
    let key = jsonwebtoken::DecodingKey::from_secret(secret.as_bytes());
    jsonwebtoken::decode::<Value>(token, &key, &validation).ok().map(|data| data.claims)
}

/// `createMaintenanceLoginUrl`.
pub fn login_url(config: &Value, secret: &str, username: &str) -> String {
    let base = match config["server"]["externalDomain"].as_str() {
        Some(domain) if !domain.is_empty() => domain.to_string(),
        _ => "https://my.immich.app".into(),
    };
    format!("{base}/maintenance?token={}", sign(secret, username))
}

/// `detectPriorInstall`: each storage folder, whether its `.immich` marker reads and rewrites, and
/// how many entries it holds besides the marker.
pub async fn detect_install(state: &AppState) -> ApiResult<Value> {
    let mut storage = Vec::new();
    for folder in FOLDERS {
        let path = state.config.media_location.join(folder);
        let mut entries = tokio::fs::read_dir(&path).await.map_err(ApiError::internal)?;
        let mut files = 0;
        while let Some(entry) = entries.next_entry().await.map_err(ApiError::internal)? {
            if entry.file_name() != ".immich" {
                files += 1;
            }
        }
        let marker = path.join(".immich");
        let readable = tokio::fs::read(&marker).await.is_ok();
        let writable =
            readable && tokio::fs::write(&marker, jiff::Timestamp::now().as_millisecond().to_string()).await.is_ok();
        storage.push(json!({ "folder": folder, "readable": readable, "writable": writable, "files": files }));
    }
    Ok(json!({ "storage": storage }))
}

static RESTARTING: AtomicBool = AtomicBool::new(false);
static RESTART: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// `exitApp`: the server closes, then the process starts again, and 2 seconds later regardless.
pub fn exit_app() {
    if RESTARTING.swap(true, Ordering::SeqCst) {
        return;
    }
    RESTART.notify_waiters();
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(2));
        restart_now();
    });
}

/// resolves once a restart is asked for, for the server's graceful shutdown.
pub async fn restart_requested() {
    if RESTARTING.load(Ordering::SeqCst) {
        return;
    }
    RESTART.notified().await;
}

pub fn restarting() -> bool {
    RESTARTING.load(Ordering::SeqCst)
}

/// runs this binary again in place of the process, exits with gallery's restart code when it cannot.
pub fn restart_now() -> ! {
    use std::os::unix::process::CommandExt;

    let mut args = std::env::args();
    let program = args
        .next()
        .filter(|path| path.starts_with('/'))
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_exe().ok());
    if let Some(program) = program {
        let error = std::process::Command::new(program).args(args).exec();
        tracing::error!("unable to restart: {error}");
    }
    std::process::exit(7);
}

/// gallery's `AppRestart` event: every client hears `AppRestartV1`, the other nodes restart, and so
/// does this one.
pub fn app_restart(state: &AppState, is_maintenance_mode: bool) {
    let event = json!({ "isMaintenanceMode": is_maintenance_mode });
    state.socket.broadcast("AppRestartV1", vec![event.clone()]);
    state.socket.server_send("AppRestart", vec![event.clone()]);
    tracing::info!("Restarting due to event... {event}");
    exit_app();
}

/// `startMaintenance`: a new secret stored with the action, a restart, and a token for the admin.
pub async fn start(state: &AppState, dto: &SetMode, username: &str) -> ApiResult<String> {
    let secret = generate_secret();
    let value = json!({ "isMaintenanceMode": true, "secret": secret, "action": dto.to_json() });
    set_mode(state, &value).await.map_err(ApiError::internal)?;
    app_restart(state, true);
    Ok(sign(&secret, username))
}

/// `Workers.waitForFreeLock`: a normal start waits while a maintenance operation holds its lock.
pub async fn wait_for_free_lock(state: &AppState) -> anyhow::Result<()> {
    loop {
        let mut db = state.db();
        let mut tx = db.transaction().await?;
        let mut sql = crate::db::raw::Sql::default();
        sql.push(&format!("select pg_try_advisory_xact_lock({OPERATION_LOCK})::text"));
        let locked = sql.text(&mut tx).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
        tx.commit().await?;
        if locked.as_deref() == Some("true") {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}

/// `MaintenanceWorkerService`: the secret the tokens are checked against and the current status.
pub struct Worker {
    secret: String,
    status: Mutex<Value>,
}

impl Worker {
    /// `init`: the stored secret and action, the login url logged for the admin.
    pub fn new(mode: &Value) -> Arc<Self> {
        let action = mode["action"]["action"].as_str().unwrap_or("start");
        Arc::new(Self {
            secret: mode["secret"].as_str().unwrap_or_default().to_string(),
            status: Mutex::new(json!({ "active": true, "action": action })),
        })
    }

    /// `login`: 401 without a token, or with one this server did not sign.
    pub fn login(&self, token: Option<&str>) -> ApiResult<Value> {
        let Some(token) = token.filter(|token| !token.is_empty()) else {
            return Err(ApiError::unauthorized("Missing JWT Token"));
        };
        verify(&self.secret, token).ok_or_else(|| ApiError::unauthorized("Invalid JWT Token"))
    }

    pub fn is_authenticated(&self, token: Option<&str>) -> bool {
        self.login(token).is_ok()
    }

    fn public_status(&self) -> Value {
        let mut status = self.status.lock().unwrap().clone();
        if status.get("error").is_some() {
            status["error"] = Value::from("Something went wrong, see logs!");
        }
        status
    }

    /// `status`: the whole status for a logged in admin, the error hidden from everyone else.
    pub fn status(&self, token: Option<&str>) -> Value {
        if self.is_authenticated(token) { self.status.lock().unwrap().clone() } else { self.public_status() }
    }

    /// a status sent by another node.
    pub fn replace_status(&self, status: Value) {
        *self.status.lock().unwrap() = status;
    }

    /// `setStatus`: kept, sent to the other nodes, and to the private and public socket rooms.
    fn set_status(&self, state: &AppState, status: Value) {
        *self.status.lock().unwrap() = status.clone();
        state.socket.server_send("MaintenanceStatus", vec![status.clone()]);
        state.socket.send("MaintenanceStatusV1", "private", vec![status]);
        state.socket.send("MaintenanceStatusV1", "public", vec![self.public_status()]);
    }

    /// `setAction`.
    pub async fn set_action(self: Arc<Self>, state: AppState, action: Value) {
        let name = action["action"].as_str().unwrap_or_default().to_string();
        self.set_status(&state, json!({ "active": true, "action": name }));
        self.run_action(&state, &action).await;
    }

    /// `runAction`: starting or choosing a backup waits for the admin, ending restarts, restoring
    /// fails, imora keeps no database backups.
    pub async fn run_action(&self, state: &AppState, action: &Value) {
        match action["action"].as_str() {
            Some("end") => {
                if let Err(error) = set_mode(state, &json!({ "isMaintenanceMode": false })).await {
                    tracing::error!("ending maintenance mode: {error}");
                    return;
                }
                app_restart(state, false);
            }
            Some("restore_database") => {
                tracing::info!("Running maintenance action restore_database");
                let reset =
                    json!({ "isMaintenanceMode": true, "secret": self.secret, "action": { "action": "start" } });
                if let Err(error) = set_mode(state, &reset).await {
                    tracing::error!("{error}");
                }
                self.set_status(
                    state,
                    json!({ "active": true, "action": "restore_database", "task": "ready", "progress": 0 }),
                );
                let error = "Error: restoring database backups is not supported by imora";
                tracing::error!("Encountered error running action: {error}");
                self.set_status(
                    state,
                    json!({ "active": true, "action": "restore_database", "task": "error", "error": error }),
                );
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_tokens_it_can_verify() {
        let secret = generate_secret();
        assert_eq!(secret.len(), 128);
        let token = sign(&secret, "immich-admin");
        assert!(token.starts_with("eyJhbGciOiJIUzI1NiJ9."));
        let payload = verify(&secret, &token).unwrap();
        assert_eq!(payload["username"], "immich-admin");
        assert_eq!(payload.as_object().unwrap().keys().collect::<Vec<_>>(), ["username", "iat", "exp"]);
        assert!(verify("other", &token).is_none());
    }
}
