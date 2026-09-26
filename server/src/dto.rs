//! response shapes shared by several routes, matching the immich openapi spec.

use jiff::Timestamp;
use serde::Serialize;
use uuid::Uuid;

use crate::db::{Session, User};

/// formats like javascript `Date.toISOString`, which clients parse.
pub fn iso(timestamp: Timestamp) -> String {
    timestamp.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

const AVATAR_COLORS: [&str; 10] =
    ["primary", "pink", "red", "yellow", "blue", "green", "purple", "orange", "gray", "amber"];

/// `emailToAvatarColor`, which sums the utf-16 code units of the email.
pub fn email_avatar_color(email: &str) -> &'static str {
    let sum: u64 = email.encode_utf16().map(u64::from).sum();
    AVATAR_COLORS[(sum % AVATAR_COLORS.len() as u64) as usize]
}

fn avatar_color(user: &User) -> String {
    user.avatar_color.clone().unwrap_or_else(|| email_avatar_color(&user.email).to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserResponse {
    pub id: Uuid,
    pub email: String,
    pub name: String,
    pub profile_image_path: String,
    pub avatar_color: String,
    pub profile_changed_at: String,
}

impl From<&User> for UserResponse {
    fn from(user: &User) -> Self {
        Self {
            id: user.id,
            email: user.email.clone(),
            name: user.name.clone(),
            profile_image_path: user.profile_image_path.clone(),
            avatar_color: avatar_color(user),
            profile_changed_at: iso(user.profile_changed_at),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserAdminResponse {
    #[serde(flatten)]
    pub user: UserResponse,
    pub cluster_group_id: Uuid,
    pub storage_label: Option<String>,
    pub should_change_password: bool,
    pub is_admin: bool,
    pub created_at: String,
    pub deleted_at: Option<String>,
    pub updated_at: String,
    pub oauth_id: String,
    pub quota_size_in_bytes: Option<i64>,
    pub quota_usage_in_bytes: Option<i64>,
    pub status: String,
    pub license: Option<serde_json::Value>,
}

impl UserAdminResponse {
    pub fn new(user: &User, license: Option<serde_json::Value>) -> Self {
        Self {
            user: user.into(),
            cluster_group_id: user.cluster_group_id,
            storage_label: user.storage_label.clone(),
            should_change_password: user.should_change_password,
            is_admin: user.is_admin,
            created_at: iso(user.created_at),
            deleted_at: user.deleted_at.map(iso),
            updated_at: iso(user.updated_at),
            oauth_id: user.oauth_id.clone(),
            quota_size_in_bytes: user.quota_size_in_bytes,
            quota_usage_in_bytes: Some(user.quota_usage_in_bytes),
            status: user.status.clone(),
            license,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginResponse {
    pub access_token: String,
    pub user_id: Uuid,
    pub user_email: String,
    pub name: String,
    pub is_admin: bool,
    pub profile_image_path: String,
    pub should_change_password: bool,
    pub is_onboarded: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionResponse {
    pub id: Uuid,
    pub created_at: String,
    pub updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    pub current: bool,
    pub app_version: Option<String>,
    #[serde(rename = "deviceOS")]
    pub device_os: String,
    pub device_type: String,
    pub is_pending_sync_reset: bool,
}

impl SessionResponse {
    pub fn new(session: &Session, current: Option<Uuid>) -> Self {
        Self {
            id: session.id,
            created_at: iso(session.created_at),
            updated_at: iso(session.updated_at),
            expires_at: session.expires_at.map(iso),
            current: current == Some(session.id),
            app_version: session.app_version.clone(),
            device_os: session.device_os.clone(),
            device_type: session.device_type.clone(),
            is_pending_sync_reset: session.is_pending_sync_reset,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_like_javascript() {
        let ts: Timestamp = "2026-09-25T23:49:00.369654Z".parse().unwrap();
        assert_eq!(iso(ts), "2026-09-25T23:49:00.369Z");
        let ts: Timestamp = "2026-09-25T23:49:00Z".parse().unwrap();
        assert_eq!(iso(ts), "2026-09-25T23:49:00.000Z");
    }
}
