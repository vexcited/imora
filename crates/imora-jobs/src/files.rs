//! gallery's `StorageService.handleDeleteFiles`.

use serde_json::Value;

use super::worker::JobStatus;
use imora_core::state::AppState;

/// `FileDelete`: removes each file, a missing one only warns.
pub async fn delete(_state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    for file in data["files"].as_array().into_iter().flatten() {
        let Some(path) = file.as_str().filter(|p| !p.is_empty()) else {
            continue;
        };
        if !std::path::Path::new(path).is_absolute() {
            tracing::warn!("Unable to remove file {path}: object storage is not supported");
            continue;
        }
        match tokio::fs::remove_file(path).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => tracing::warn!("File {path} does not exist."),
            Err(error) => tracing::warn!("Unable to remove file {path}: {error}"),
        }
    }
    Ok(JobStatus::Success)
}
