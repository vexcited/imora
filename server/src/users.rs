//! user and session helpers shared by the auth routes.

use serde_json::Value;
use uuid::Uuid;

use crate::{
    auth::{DeviceDetails, crypto},
    db::{ClusterGroup, Session, User, UserMetadata},
    dto::LoginResponse,
    error::{ApiError, ApiResult},
};

pub fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

pub async fn find_by_email(db: &mut toasty::Db, email: &str) -> ApiResult<Option<User>> {
    let user = User::filter_by_email(normalize_email(email)).first().exec(db).await?;
    Ok(user.filter(|user| user.deleted_at.is_none()))
}

pub async fn find_by_oauth_id(db: &mut toasty::Db, oauth_id: &str) -> ApiResult<Option<User>> {
    if oauth_id.is_empty() {
        return Ok(None);
    }

    let users = User::filter_by_oauth_id(oauth_id).exec(db).await?;
    Ok(users.into_iter().find(|user| user.deleted_at.is_none()))
}

pub async fn has_admin(db: &mut toasty::Db) -> ApiResult<bool> {
    let admin = User::filter(User::fields().is_admin().eq(true)).first().exec(db).await?;
    Ok(admin.is_some())
}

pub async fn metadata(db: &mut toasty::Db, user_id: Uuid, key: &str) -> ApiResult<Option<Value>> {
    let row = UserMetadata::filter_by_user_id_and_key(user_id, key).first().exec(db).await?;
    Ok(row.map(|row| row.value))
}

pub async fn is_onboarded(db: &mut toasty::Db, user_id: Uuid) -> ApiResult<bool> {
    let onboarding = metadata(db, user_id, "onboarding").await?;
    Ok(onboarding.and_then(|v| v.get("isOnboarded").and_then(Value::as_bool)).unwrap_or(false))
}

pub async fn license(db: &mut toasty::Db, user_id: Uuid) -> ApiResult<Option<Value>> {
    metadata(db, user_id, "license").await
}

/// strips characters that are not valid in a folder name, like immich does.
pub fn sanitize_storage_label(label: &str) -> String {
    label
        .chars()
        .filter(|c| !matches!(c, '.' | '/' | '\\' | '?' | '<' | '>' | ':' | '*' | '|' | '"') && !c.is_control())
        .collect()
}

pub struct NewUser {
    pub email: String,
    pub name: String,
    pub password: Option<String>,
    pub is_admin: bool,
    pub oauth_id: String,
    pub storage_label: Option<String>,
    pub quota_size_in_bytes: Option<i64>,
    pub avatar_color: Option<String>,
    pub pin_code: Option<String>,
    pub should_change_password: Option<bool>,
}

pub async fn create(db: &mut toasty::Db, new: NewUser) -> ApiResult<User> {
    if find_by_email(db, &new.email).await?.is_some() {
        return Err(ApiError::bad_request("Email is not available"));
    }

    if !new.is_admin && !has_admin(db).await? {
        return Err(ApiError::bad_request("The first registered account must the administrator."));
    }

    // an empty password is stored as sent, like gallery which only hashes a non empty one.
    let password = match new.password {
        Some(password) if !password.is_empty() => Some(crypto::hash_secret(&password).map_err(ApiError::internal)?),
        other => other,
    };

    // an empty label is stored as sent, only a non empty one is sanitized.
    let storage_label =
        new.storage_label.map(|label| if label.is_empty() { label } else { sanitize_storage_label(&label) });
    let pin_code = match new.pin_code {
        Some(pin) => Some(crypto::hash_secret(&pin).map_err(ApiError::internal)?),
        None => None,
    };

    let cluster_group = toasty::create!(ClusterGroup {}).exec(db).await?;
    let user = toasty::create!(User {
        email: normalize_email(&new.email),
        name: new.name,
        password,
        is_admin: new.is_admin,
        oauth_id: new.oauth_id,
        storage_label,
        quota_size_in_bytes: new.quota_size_in_bytes,
        avatar_color: new.avatar_color,
        pin_code,
        should_change_password: new.should_change_password.unwrap_or(true),
        cluster_group_id: cluster_group.id,
    })
    .exec(db)
    .await?;

    tracing::info!("created user {} ({})", user.id, user.email);
    Ok(user)
}

pub struct NewSession<'a> {
    pub device: &'a DeviceDetails,
    pub oauth_sid: Option<String>,
    pub oauth_bearer_token: Option<String>,
}

/// creates a session for `user` and returns the login response with its token.
pub async fn login(db: &mut toasty::Db, user: &User, session: NewSession<'_>) -> ApiResult<LoginResponse> {
    let token = crypto::random_token();

    toasty::create!(Session {
        token: crypto::sha256(&token),
        user_id: user.id,
        device_os: &session.device.device_os,
        device_type: &session.device.device_type,
        app_version: session.device.app_version.clone(),
        oauth_sid: session.oauth_sid,
        oauth_bearer_token: session.oauth_bearer_token,
    })
    .exec(db)
    .await?;

    Ok(LoginResponse {
        access_token: token,
        user_id: user.id,
        user_email: user.email.clone(),
        name: user.name.clone(),
        profile_image_path: user.profile_image_path.clone(),
        is_admin: user.is_admin,
        should_change_password: user.should_change_password,
        is_onboarded: is_onboarded(db, user.id).await?,
    })
}
