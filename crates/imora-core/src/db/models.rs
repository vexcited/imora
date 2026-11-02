//! the rows the auth and settings code reads and writes, on the existing immich schema.
//!
//! the schema is owned by immich migrations: these structs only describe the columns imora uses,
//! inserts leave every other column to its database default, and updates return the row as
//! stored, with what its triggers changed.

use jiff::Timestamp;
use tokio_postgres::Row;
use uuid::Uuid;

use super::pool::{DbError, Executor, ExecutorExt};

type Result<T> = std::result::Result<T, DbError>;

/// the columns of a table, qualified, as one string literal in the order the struct reads them.
macro_rules! qualified {
    ($table:literal: $first:literal $(, $column:literal)*) => {
        concat!("\"", $table, "\".\"", $first, "\"" $(, ", \"", $table, "\".\"", $column, "\"")*)
    };
}

#[derive(Debug, Clone)]
pub struct User {
    pub id: Uuid,
    pub email: String,
    pub password: Option<String>,
    pub name: String,
    pub is_admin: bool,
    pub should_change_password: bool,
    pub oauth_id: String,
    pub profile_image_path: String,
    pub profile_changed_at: Timestamp,
    pub avatar_color: Option<String>,
    pub storage_label: Option<String>,
    pub quota_size_in_bytes: Option<i64>,
    pub quota_usage_in_bytes: i64,
    pub status: String,
    pub pin_code: Option<String>,
    pub cluster_group_id: Uuid,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,
}

const USER: &str = qualified!("user": "id", "email", "password", "name", "isAdmin", "shouldChangePassword", "oauthId", "profileImagePath", "profileChangedAt", "avatarColor", "storageLabel", "quotaSizeInBytes", "quotaUsageInBytes", "status", "pinCode", "clusterGroupId", "createdAt", "updatedAt", "deletedAt");

impl User {
    fn from_row(row: &Row) -> Self {
        Self::from_row_at(row, 0)
    }

    /// the user whose [`USER`] columns start at column `at`.
    fn from_row_at(row: &Row, at: usize) -> Self {
        Self {
            id: row.get(at),
            email: row.get(at + 1),
            password: row.get(at + 2),
            name: row.get(at + 3),
            is_admin: row.get(at + 4),
            should_change_password: row.get(at + 5),
            oauth_id: row.get::<_, Option<String>>(at + 6).unwrap_or_default(),
            profile_image_path: row.get(at + 7),
            profile_changed_at: row.get(at + 8),
            avatar_color: row.get(at + 9),
            storage_label: row.get(at + 10),
            quota_size_in_bytes: row.get(at + 11),
            quota_usage_in_bytes: row.get(at + 12),
            status: row.get(at + 13),
            pin_code: row.get(at + 14),
            cluster_group_id: row.get(at + 15),
            created_at: row.get(at + 16),
            updated_at: row.get(at + 17),
            deleted_at: row.get(at + 18),
        }
    }

    async fn one(db: &mut dyn Executor, filter: &str, params: &[super::Param<'_>]) -> Result<Option<Self>> {
        let sql = format!(r#"select {USER} from "user" where {filter} limit 1"#);
        Ok(db.query_opt(&sql, params).await?.as_ref().map(Self::from_row))
    }

    async fn many(db: &mut dyn Executor, filter: &str, params: &[super::Param<'_>]) -> Result<Vec<Self>> {
        let sql = format!(r#"select {USER} from "user" where {filter}"#);
        Ok(db.query_all(&sql, params).await?.iter().map(Self::from_row).collect())
    }

    /// the user with `id`, deleted or not.
    pub async fn find(db: &mut dyn Executor, id: Uuid) -> Result<Option<Self>> {
        Self::one(db, r#""id" = $1"#, &[&id]).await
    }

    /// the user with `id`, which must exist.
    pub async fn get(db: &mut dyn Executor, id: Uuid) -> Result<Self> {
        Self::find(db, id).await?.ok_or(DbError::NotFound("user"))
    }

    pub async fn find_by_email(db: &mut dyn Executor, email: &str) -> Result<Option<Self>> {
        Self::one(db, r#""email" = $1"#, &[&email]).await
    }

    pub async fn by_storage_label(db: &mut dyn Executor, label: &str) -> Result<Vec<Self>> {
        Self::many(db, r#""storageLabel" = $1"#, &[&label]).await
    }

    pub async fn any_admin(db: &mut dyn Executor) -> Result<Option<Self>> {
        Self::one(db, r#""isAdmin""#, &[]).await
    }

    pub async fn by_oauth_id(db: &mut dyn Executor, oauth_id: &str) -> Result<Vec<Self>> {
        Self::many(db, r#""oauthId" = $1"#, &[&oauth_id]).await
    }

    pub async fn all(db: &mut dyn Executor) -> Result<Vec<Self>> {
        Self::many(db, "true", &[]).await
    }

    pub async fn create(db: &mut dyn Executor, new: &NewUser<'_>) -> Result<Self> {
        let sql = format!(
            r#"insert into "user" ("email", "name", "password", "isAdmin", "oauthId", "storageLabel",
                "quotaSizeInBytes", "avatarColor", "pinCode", "shouldChangePassword", "clusterGroupId")
            values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) returning {USER}"#
        );
        let row = db
            .query_opt(
                &sql,
                &[
                    &new.email,
                    &new.name,
                    &new.password,
                    &new.is_admin,
                    &new.oauth_id,
                    &new.storage_label,
                    &new.quota_size_in_bytes,
                    &new.avatar_color,
                    &new.pin_code,
                    &new.should_change_password,
                    &new.cluster_group_id,
                ],
            )
            .await?;
        Ok(Self::from_row(&row.expect("an insert returns its row")))
    }

    async fn set(db: &mut dyn Executor, id: Uuid, assignments: &str, params: &[super::Param<'_>]) -> Result<Self> {
        let sql = format!(r#"update "user" set {assignments} where "id" = $1 returning {USER}"#);
        let mut all: Vec<super::Param<'_>> = vec![&id];
        all.extend_from_slice(params);
        let row = db.query_opt(&sql, &all).await?;
        Ok(Self::from_row(&row.expect("an updated user exists")))
    }

    /// a new password, which no longer needs changing.
    pub async fn set_password(db: &mut dyn Executor, id: Uuid, hash: &str) -> Result<Self> {
        Self::set(db, id, r#""password" = $2, "shouldChangePassword" = false"#, &[&hash]).await
    }

    pub async fn set_pin_code(db: &mut dyn Executor, id: Uuid, hash: Option<&str>) -> Result<Self> {
        Self::set(db, id, r#""pinCode" = $2"#, &[&hash]).await
    }

    pub async fn set_oauth_id(db: &mut dyn Executor, id: Uuid, oauth_id: &str) -> Result<Self> {
        Self::set(db, id, r#""oauthId" = $2"#, &[&oauth_id]).await
    }

    pub async fn set_admin(db: &mut dyn Executor, id: Uuid, is_admin: bool) -> Result<Self> {
        Self::set(db, id, r#""isAdmin" = $2"#, &[&is_admin]).await
    }

    /// the storage label and quota an oauth login synced, each when given.
    pub async fn set_oauth_claims(
        db: &mut dyn Executor,
        id: Uuid,
        storage_label: Option<&str>,
        quota_size_in_bytes: Option<Option<i64>>,
    ) -> Result<Self> {
        let mut assignments = Vec::new();
        let mut params: Vec<super::Param<'_>> = Vec::new();
        if let Some(label) = &storage_label {
            params.push(label);
            assignments.push(format!(r#""storageLabel" = ${}"#, params.len() + 1));
        }
        if let Some(quota) = &quota_size_in_bytes {
            params.push(quota);
            assignments.push(format!(r#""quotaSizeInBytes" = ${}"#, params.len() + 1));
        }
        assignments.push(r#""updatedAt" = now()"#.into());
        Self::set(db, id, &assignments.join(", "), &params).await
    }
}

/// the columns a new user is created with, the rest take their defaults.
pub struct NewUser<'a> {
    pub email: &'a str,
    pub name: &'a str,
    pub password: Option<&'a str>,
    pub is_admin: bool,
    pub oauth_id: &'a str,
    pub storage_label: Option<&'a str>,
    pub quota_size_in_bytes: Option<i64>,
    pub avatar_color: Option<&'a str>,
    pub pin_code: Option<&'a str>,
    pub should_change_password: bool,
    pub cluster_group_id: Uuid,
}

#[derive(Debug, Clone)]
pub struct Session {
    pub id: Uuid,
    pub token: Vec<u8>,
    pub user_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub device_type: String,
    pub device_os: String,
    pub app_version: Option<String>,
    pub is_pending_sync_reset: bool,
    pub pin_expires_at: Option<Timestamp>,
    pub expires_at: Option<Timestamp>,
    pub oauth_sid: Option<String>,
    pub oauth_bearer_token: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

const SESSION_COLUMNS: usize = 14;
const SESSION: &str = qualified!("session": "id", "token", "userId", "parentId", "deviceType", "deviceOS", "appVersion", "isPendingSyncReset", "pinExpiresAt", "expiresAt", "oauthSid", "oauthBearerToken", "createdAt", "updatedAt");

impl Session {
    fn from_row(row: &Row) -> Self {
        Self {
            id: row.get(0),
            token: row.get(1),
            user_id: row.get(2),
            parent_id: row.get(3),
            device_type: row.get(4),
            device_os: row.get(5),
            app_version: row.get(6),
            is_pending_sync_reset: row.get(7),
            pin_expires_at: row.get(8),
            expires_at: row.get(9),
            oauth_sid: row.get(10),
            oauth_bearer_token: row.get(11),
            created_at: row.get(12),
            updated_at: row.get(13),
        }
    }

    async fn many(db: &mut dyn Executor, filter: &str, params: &[super::Param<'_>]) -> Result<Vec<Self>> {
        let sql = format!(r#"select {SESSION} from "session" where {filter}"#);
        Ok(db.query_all(&sql, params).await?.iter().map(Self::from_row).collect())
    }

    pub async fn find(db: &mut dyn Executor, id: Uuid) -> Result<Option<Self>> {
        Ok(Self::many(db, r#""id" = $1"#, &[&id]).await?.into_iter().next())
    }

    /// `getByToken`: the sessions with `token`, each with its user, in one query.
    pub async fn by_token_with_user(db: &mut dyn Executor, token: &[u8]) -> Result<Vec<(Self, User)>> {
        let sql = format!(
            r#"select {}, {} from "session" inner join "user" on "user"."id" = "session"."userId"
            where "session"."token" = $1"#,
            SESSION, USER
        );
        let rows = db.query_all(&sql, &[&token]).await?;
        Ok(rows.iter().map(|row| (Self::from_row(row), User::from_row_at(row, SESSION_COLUMNS))).collect())
    }

    pub async fn by_user(db: &mut dyn Executor, user_id: Uuid) -> Result<Vec<Self>> {
        Self::many(db, r#""userId" = $1"#, &[&user_id]).await
    }

    pub async fn by_oauth_sid(db: &mut dyn Executor, sid: &str) -> Result<Vec<Self>> {
        Self::many(db, r#""oauthSid" = $1"#, &[&sid]).await
    }

    pub async fn create(db: &mut dyn Executor, new: &NewSession<'_>) -> Result<Self> {
        let sql = format!(
            r#"insert into "session" ("token", "userId", "parentId", "deviceType", "deviceOS", "appVersion",
                "expiresAt", "oauthSid", "oauthBearerToken")
            values ($1, $2, $3, $4, $5, $6, $7, $8, $9) returning {SESSION}"#
        );
        let row = db
            .query_opt(
                &sql,
                &[
                    &new.token,
                    &new.user_id,
                    &new.parent_id,
                    &new.device_type,
                    &new.device_os,
                    &new.app_version,
                    &new.expires_at,
                    &new.oauth_sid,
                    &new.oauth_bearer_token,
                ],
            )
            .await?;
        Ok(Self::from_row(&row.expect("an insert returns its row")))
    }

    pub async fn delete(db: &mut dyn Executor, id: Uuid) -> Result<()> {
        db.run(r#"delete from "session" where "id" = $1"#, &[&id]).await
    }

    /// the pin unlock of one session, `None` locks it again.
    pub async fn set_pin_expires_at(db: &mut dyn Executor, id: Uuid, at: Option<Timestamp>) -> Result<()> {
        db.run(r#"update "session" set "pinExpiresAt" = $2 where "id" = $1"#, &[&id, &at]).await
    }

    /// locks every session of `user_id`.
    pub async fn lock_all(db: &mut dyn Executor, user_id: Uuid) -> Result<()> {
        db.run(r#"update "session" set "pinExpiresAt" = null where "userId" = $1"#, &[&user_id]).await
    }

    pub async fn set_pending_sync_reset(db: &mut dyn Executor, id: Uuid, pending: bool) -> Result<Self> {
        let sql = format!(r#"update "session" set "isPendingSyncReset" = $2 where "id" = $1 returning {SESSION}"#);
        let row = db.query_opt(&sql, &[&id, &pending]).await?;
        Ok(Self::from_row(&row.expect("an updated session exists")))
    }

    /// the device a session was last seen on; the trigger refreshes `updatedAt`.
    pub async fn set_device(
        db: &mut dyn Executor,
        id: Uuid,
        app_version: Option<&str>,
        device_os: &str,
        device_type: &str,
    ) -> Result<()> {
        let sql = r#"update "session" set "appVersion" = $2, "deviceOS" = $3, "deviceType" = $4 where "id" = $1"#;
        db.run(sql, &[&id, &app_version, &device_os, &device_type]).await
    }

    pub async fn set_oauth(db: &mut dyn Executor, id: Uuid, sid: Option<&str>, bearer: Option<&str>) -> Result<()> {
        db.run(
            r#"update "session" set "oauthSid" = $2, "oauthBearerToken" = $3 where "id" = $1"#,
            &[&id, &sid, &bearer],
        )
        .await
    }
}

/// the columns a new session is created with, the rest take their defaults.
pub struct NewSession<'a> {
    pub token: &'a [u8],
    pub user_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub device_type: &'a str,
    pub device_os: &'a str,
    pub app_version: Option<&'a str>,
    pub expires_at: Option<Timestamp>,
    pub oauth_sid: Option<&'a str>,
    pub oauth_bearer_token: Option<&'a str>,
}

#[derive(Debug, Clone)]
pub struct ApiKey {
    pub id: Uuid,
    pub name: String,
    pub key: Vec<u8>,
    pub user_id: Uuid,
    pub permissions: Vec<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

const API_KEY: &str = qualified!("api_key": "id", "name", "key", "userId", "permissions", "createdAt", "updatedAt");

impl ApiKey {
    fn from_row(row: &Row) -> Self {
        Self {
            id: row.get(0),
            name: row.get(1),
            key: row.get(2),
            user_id: row.get(3),
            permissions: row.get(4),
            created_at: row.get(5),
            updated_at: row.get(6),
        }
    }

    async fn many(db: &mut dyn Executor, filter: &str, params: &[super::Param<'_>]) -> Result<Vec<Self>> {
        let sql = format!(r#"select {API_KEY} from "api_key" where {filter}"#);
        Ok(db.query_all(&sql, params).await?.iter().map(Self::from_row).collect())
    }

    pub async fn find(db: &mut dyn Executor, id: Uuid) -> Result<Option<Self>> {
        Ok(Self::many(db, r#""id" = $1"#, &[&id]).await?.into_iter().next())
    }

    /// `getKey`: the key hashed to `key` and its user, in one query.
    pub async fn find_by_key_with_user(db: &mut dyn Executor, key: &[u8]) -> Result<Option<(Self, User)>> {
        const API_KEY_COLUMNS: usize = 7;
        let sql = format!(
            r#"select {API_KEY}, {USER} from "api_key" inner join "user" on "user"."id" = "api_key"."userId"
            where "api_key"."key" = $1 limit 1"#
        );
        let row = db.query_opt(&sql, &[&key]).await?;
        Ok(row.map(|row| (Self::from_row(&row), User::from_row_at(&row, API_KEY_COLUMNS))))
    }

    pub async fn by_user(db: &mut dyn Executor, user_id: Uuid) -> Result<Vec<Self>> {
        Self::many(db, r#""userId" = $1"#, &[&user_id]).await
    }

    pub async fn create(
        db: &mut dyn Executor,
        user_id: Uuid,
        name: &str,
        key: &[u8],
        permissions: &[String],
    ) -> Result<Self> {
        let sql = format!(
            r#"insert into "api_key" ("userId", "name", "key", "permissions") values ($1, $2, $3, $4) returning {API_KEY}"#
        );
        let row = db.query_opt(&sql, &[&user_id, &name, &key, &permissions]).await?;
        Ok(Self::from_row(&row.expect("an insert returns its row")))
    }

    pub async fn rename(db: &mut dyn Executor, id: Uuid, name: &str, permissions: &[String]) -> Result<Self> {
        let sql =
            format!(r#"update "api_key" set "name" = $2, "permissions" = $3 where "id" = $1 returning {API_KEY}"#);
        let row = db.query_opt(&sql, &[&id, &name, &permissions]).await?;
        Ok(Self::from_row(&row.expect("an updated key exists")))
    }

    pub async fn set_key(db: &mut dyn Executor, id: Uuid, key: &[u8]) -> Result<Self> {
        let sql = format!(r#"update "api_key" set "key" = $2 where "id" = $1 returning {API_KEY}"#);
        let row = db.query_opt(&sql, &[&id, &key]).await?;
        Ok(Self::from_row(&row.expect("an updated key exists")))
    }

    pub async fn delete(db: &mut dyn Executor, id: Uuid) -> Result<()> {
        db.run(r#"delete from "api_key" where "id" = $1"#, &[&id]).await
    }
}

/// a `system_metadata` value.
pub async fn system_metadata(db: &mut dyn Executor, key: &str) -> Result<Option<serde_json::Value>> {
    Ok(db.query_opt(r#"select "value" from "system_metadata" where "key" = $1"#, &[&key]).await?.map(|row| row.get(0)))
}

/// a `user_metadata` value.
pub async fn user_metadata(db: &mut dyn Executor, user_id: Uuid, key: &str) -> Result<Option<serde_json::Value>> {
    let sql = r#"select "value" from "user_metadata" where "userId" = $1 and "key" = $2"#;
    Ok(db.query_opt(sql, &[&user_id, &key]).await?.map(|row| row.get(0)))
}

/// a new, unnamed `cluster_group`, every user belongs to one.
pub async fn create_cluster_group(db: &mut dyn Executor) -> Result<Uuid> {
    let row = db.query_opt(r#"insert into "cluster_group" default values returning "id""#, &[]).await?;
    Ok(row.expect("an insert returns its row").get(0))
}
