//! toasty models mapped onto the existing immich schema.
//!
//! the schema is owned by immich migrations, so these models only describe the
//! columns we read or write. columns left out fall back to their database defaults
//! on insert, like `updateId`.

use jiff::Timestamp;
use uuid::Uuid;

#[derive(Debug, Clone, toasty::Model)]
#[table = "user"]
pub struct User {
    #[key]
    #[auto(uuid(v4))]
    pub id: Uuid,

    #[unique]
    pub email: String,

    pub password: Option<String>,

    pub name: String,

    #[column("isAdmin")]
    pub is_admin: bool,

    #[column("shouldChangePassword")]
    #[default(true)]
    pub should_change_password: bool,

    #[column("oauthId")]
    #[index]
    #[default(String::new())]
    pub oauth_id: String,

    #[column("profileImagePath")]
    #[default(String::new())]
    pub profile_image_path: String,

    #[column("profileChangedAt")]
    #[default(Timestamp::now())]
    pub profile_changed_at: Timestamp,

    #[column("avatarColor")]
    pub avatar_color: Option<String>,

    #[column("storageLabel")]
    pub storage_label: Option<String>,

    #[column("quotaSizeInBytes")]
    pub quota_size_in_bytes: Option<i64>,

    #[column("quotaUsageInBytes")]
    #[default(0)]
    pub quota_usage_in_bytes: i64,

    #[default(String::from("active"))]
    pub status: String,

    #[column("pinCode")]
    pub pin_code: Option<String>,

    #[column("clusterGroupId")]
    pub cluster_group_id: Uuid,

    #[column("createdAt")]
    #[default(Timestamp::now())]
    pub created_at: Timestamp,

    #[column("updatedAt")]
    #[default(Timestamp::now())]
    pub updated_at: Timestamp,

    #[column("deletedAt")]
    pub deleted_at: Option<Timestamp>,
}

#[derive(Debug, Clone, toasty::Model)]
#[table = "session"]
pub struct Session {
    #[key]
    #[auto(uuid(v4))]
    pub id: Uuid,

    #[index]
    pub token: Vec<u8>,

    #[column("userId")]
    #[index]
    pub user_id: Uuid,

    #[column("parentId")]
    pub parent_id: Option<Uuid>,

    #[column("deviceType")]
    #[default(String::new())]
    pub device_type: String,

    #[column("deviceOS")]
    #[default(String::new())]
    pub device_os: String,

    #[column("appVersion")]
    pub app_version: Option<String>,

    #[column("isPendingSyncReset")]
    #[default(false)]
    pub is_pending_sync_reset: bool,

    #[column("pinExpiresAt")]
    pub pin_expires_at: Option<Timestamp>,

    #[column("expiresAt")]
    pub expires_at: Option<Timestamp>,

    #[column("oauthSid")]
    #[index]
    pub oauth_sid: Option<String>,

    #[column("oauthBearerToken")]
    pub oauth_bearer_token: Option<String>,

    #[column("createdAt")]
    #[default(Timestamp::now())]
    pub created_at: Timestamp,

    #[column("updatedAt")]
    #[default(Timestamp::now())]
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, toasty::Model)]
#[table = "api_key"]
pub struct ApiKey {
    #[key]
    #[auto(uuid(v4))]
    pub id: Uuid,

    pub name: String,

    #[index]
    pub key: Vec<u8>,

    #[column("userId")]
    #[index]
    pub user_id: Uuid,

    pub permissions: Vec<String>,

    #[column("createdAt")]
    #[default(Timestamp::now())]
    pub created_at: Timestamp,

    #[column("updatedAt")]
    #[default(Timestamp::now())]
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, toasty::Model)]
#[table = "system_metadata"]
pub struct SystemMetadata {
    #[key]
    pub key: String,

    #[column(type = jsonb)]
    pub value: serde_json::Value,
}

#[derive(Debug, Clone, toasty::Model)]
#[table = "user_metadata"]
pub struct UserMetadata {
    #[key]
    #[column("userId")]
    pub user_id: Uuid,

    #[key]
    pub key: String,

    #[column(type = jsonb)]
    pub value: serde_json::Value,
}

#[derive(Debug, Clone, toasty::Model)]
#[table = "cluster_group"]
pub struct ClusterGroup {
    #[key]
    #[auto(uuid(v4))]
    pub id: Uuid,

    pub name: Option<String>,
}
