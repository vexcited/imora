use serde_json::Value;

use imora_core::state::AppState;

use super::{db, worker::JobStatus};

/// `MAX_DAYS + 1`, a day past the oldest checkpoint the sync still trusts.
const PRUNE_DAYS: u32 = 31;

/// `SyncService.onAuditTableCleanup` then `GallerySyncStreams.cleanupAuditTables`, in their order.
const TABLES: [&str; 30] = [
    "album_audit",
    "album_user_audit",
    "album_asset_audit",
    "asset_audit",
    "asset_face_audit",
    "asset_metadata_audit",
    "asset_edit_audit",
    "memory_audit",
    "memory_asset_audit",
    "partner_audit",
    "person_audit",
    "person_group_audit",
    "stack_audit",
    "user_audit",
    "user_metadata_audit",
    "asset_ocr_audit",
    "asset_favorite_audit",
    "shared_space_audit",
    "shared_space_member_audit",
    "shared_space_asset_audit",
    "library_audit",
    "library_asset_audit",
    "shared_space_library_asset_audit",
    "shared_space_library_audit",
    "shared_space_album_user_audit",
    "shared_space_album_audit",
    "shared_space_album_hidden_audit",
    "shared_space_album_folder_audit",
    "shared_space_album_asset_audit",
    "album_space_asset_audit",
];

/// `AuditTableCleanup`.
pub async fn cleanup(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    for table in TABLES {
        db::execute(
            &state,
            &format!(r#"delete from "{table}" as "{table}" where "{table}"."deletedAt" < now() - interval '{PRUNE_DAYS} days'"#),
            vec![],
        )
        .await?;
    }
    Ok(JobStatus::None)
}
