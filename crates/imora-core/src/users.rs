//! user and session helpers shared by the auth routes.

use serde_json::Value;
use uuid::Uuid;

use crate::{
    auth::{DeviceDetails, crypto},
    db::{Db, NewSession as SessionRow, NewUser as UserRow, Session, User},
    dto::LoginResponse,
    error::{ApiError, ApiResult},
};

pub fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

pub async fn find_by_email(db: &mut Db, email: &str) -> ApiResult<Option<User>> {
    let user = User::find_by_email(db, &normalize_email(email)).await?;
    Ok(user.filter(|user| user.deleted_at.is_none()))
}

pub async fn find_by_oauth_id(db: &mut Db, oauth_id: &str) -> ApiResult<Option<User>> {
    if oauth_id.is_empty() {
        return Ok(None);
    }

    let users = User::by_oauth_id(db, oauth_id).await?;
    Ok(users.into_iter().find(|user| user.deleted_at.is_none()))
}

/// `getByStorageLabel`: the active user holding a storage label.
pub async fn find_by_storage_label(db: &mut Db, label: &str) -> ApiResult<Option<Uuid>> {
    let mut sql = crate::db::raw::Sql::default();
    let label = sql.param(label);
    sql.push(&format!(r#"select "id" from "user" where "storageLabel" = {label} and "deletedAt" is null limit 1"#));
    Ok(sql.uuids_column(db).await?.into_iter().next())
}

pub async fn has_admin(db: &mut Db) -> ApiResult<bool> {
    Ok(User::any_admin(db).await?.is_some())
}

pub async fn metadata(db: &mut Db, user_id: Uuid, key: &str) -> ApiResult<Option<Value>> {
    Ok(crate::db::user_metadata(db, user_id, key).await?)
}

pub async fn is_onboarded(db: &mut Db, user_id: Uuid) -> ApiResult<bool> {
    let onboarding = metadata(db, user_id, "onboarding").await?;
    Ok(onboarding.and_then(|v| v.get("isOnboarded").and_then(Value::as_bool)).unwrap_or(false))
}

pub async fn license(db: &mut Db, user_id: Uuid) -> ApiResult<Option<Value>> {
    metadata(db, user_id, "license").await
}

/// `sanitize-filename` 1.6.4 with an empty replacement, which gallery runs on storage labels.
pub fn sanitize_storage_label(label: &str) -> String {
    let mut s: String = label
        .chars()
        .filter(|c| !matches!(c, '/' | '?' | '<' | '>' | '\\' | ':' | '*' | '|' | '"'))
        .filter(|c| !matches!(*c as u32, 0x00..=0x1f | 0x80..=0x9f))
        .collect();
    if !s.is_empty() && s.chars().all(|c| c == '.') {
        s.clear();
    }
    static RESERVED: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\..*)?$").unwrap());
    if RESERVED.is_match(&s) {
        s.clear();
    }
    let trimmed = s.trim_end_matches(['.', ' ']).len();
    s.truncate(trimmed);
    // `truncate-utf8-bytes`, whole characters within 255 bytes.
    let mut out = String::new();
    for c in s.chars() {
        if out.len() + c.len_utf8() > 255 {
            break;
        }
        out.push(c);
    }
    out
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

pub async fn create(db: &mut Db, new: NewUser) -> ApiResult<User> {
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

    let cluster_group_id = crate::db::create_cluster_group(db).await?;
    let user = User::create(
        db,
        &UserRow {
            email: &normalize_email(&new.email),
            name: &new.name,
            password: password.as_deref(),
            is_admin: new.is_admin,
            oauth_id: &new.oauth_id,
            storage_label: storage_label.as_deref(),
            quota_size_in_bytes: new.quota_size_in_bytes,
            avatar_color: new.avatar_color.as_deref(),
            pin_code: pin_code.as_deref(),
            should_change_password: new.should_change_password.unwrap_or(true),
            cluster_group_id,
        },
    )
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
pub async fn login(db: &mut Db, user: &User, session: NewSession<'_>) -> ApiResult<LoginResponse> {
    let token = crypto::random_token();

    Session::create(
        db,
        &SessionRow {
            token: &crypto::sha256(&token),
            user_id: user.id,
            parent_id: None,
            device_type: &session.device.device_type,
            device_os: &session.device.device_os,
            app_version: session.device.app_version.as_deref(),
            expires_at: None,
            oauth_sid: session.oauth_sid.as_deref(),
            oauth_bearer_token: session.oauth_bearer_token.as_deref(),
        },
    )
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_dots_in_storage_labels() {
        assert_eq!(sanitize_storage_label("synced.label"), "synced.label");
        assert_eq!(sanitize_storage_label("../a/b"), "..ab");
        assert_eq!(sanitize_storage_label(".."), "");
        assert_eq!(sanitize_storage_label("label. "), "label");
        assert_eq!(sanitize_storage_label("con.txt"), "");
    }
}
