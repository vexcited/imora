use jiff::Timestamp;
use tokio_postgres::Row;
use uuid::Uuid;

use crate::db::{DbError, Executor, ExecutorExt};

pub const REGISTRATION: &str = "PasskeyRegistration";
pub const AUTHENTICATION: &str = "PasskeyAuthentication";

/// the columns immich selects for a passkey, `columns.passkey`, then the key material.
const COLUMNS: &str = r#""id", "name", "userId", "credentialId", "transports", "createdAt", "updatedAt", "usedAt", "publicKey", "counter""#;

#[derive(Debug, Clone)]
pub struct Passkey {
    pub id: Uuid,
    pub name: Option<String>,
    pub user_id: Uuid,
    pub credential_id: String,
    pub transports: Vec<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub used_at: Option<Timestamp>,
    pub public_key: Vec<u8>,
    pub counter: i64,
}

impl Passkey {
    fn from_row(row: &Row) -> Self {
        Self {
            id: row.get(0),
            name: row.get(1),
            user_id: row.get(2),
            credential_id: row.get(3),
            transports: row.get(4),
            created_at: row.get(5),
            updated_at: row.get(6),
            used_at: row.get(7),
            public_key: row.get(8),
            counter: row.get(9),
        }
    }

    /// `search`: the passkeys of a user, newest first.
    pub async fn search(db: &mut dyn Executor, user_id: Uuid, id: Option<Uuid>) -> Result<Vec<Self>, DbError> {
        let sql = format!(
            r#"select {COLUMNS} from "passkey" where "userId" = $1 and ($2::uuid is null or "id" = $2) order by "createdAt" desc"#
        );
        Ok(db.query_all(&sql, &[&user_id, &id]).await?.iter().map(Self::from_row).collect())
    }

    pub async fn find(db: &mut dyn Executor, id: Uuid) -> Result<Option<Self>, DbError> {
        let sql = format!(r#"select {COLUMNS} from "passkey" where "id" = $1"#);
        Ok(db.query_opt(&sql, &[&id]).await?.as_ref().map(Self::from_row))
    }

    pub async fn by_credential_id(db: &mut dyn Executor, credential_id: &str) -> Result<Option<Self>, DbError> {
        let sql = format!(r#"select {COLUMNS} from "passkey" where "credentialId" = $1"#);
        Ok(db.query_opt(&sql, &[&credential_id]).await?.as_ref().map(Self::from_row))
    }

    pub async fn create(db: &mut dyn Executor, new: &NewPasskey<'_>) -> Result<Self, DbError> {
        let sql = format!(
            r#"insert into "passkey" ("userId", "name", "credentialId", "publicKey", "counter", "transports", "backedUp", "deviceType")
            values ($1, $2, $3, $4, $5, $6, $7, $8) returning {COLUMNS}"#
        );
        let row = db
            .query_opt(
                &sql,
                &[
                    &new.user_id,
                    &new.name,
                    &new.credential_id,
                    &new.public_key,
                    &new.counter,
                    &new.transports,
                    &new.backed_up,
                    &new.device_type,
                ],
            )
            .await?;
        Ok(Self::from_row(&row.expect("an insert returns its row")))
    }

    pub async fn rename(db: &mut dyn Executor, id: Uuid, name: Option<&str>) -> Result<Self, DbError> {
        let sql = format!(r#"update "passkey" set "name" = $2 where "id" = $1 returning {COLUMNS}"#);
        let row = db.query_opt(&sql, &[&id, &name]).await?;
        row.as_ref().map(Self::from_row).ok_or(DbError::NotFound("passkey"))
    }

    /// after a login: the new signature counter, and when it was used.
    pub async fn used(db: &mut dyn Executor, id: Uuid, counter: i64) -> Result<(), DbError> {
        db.run(r#"update "passkey" set "counter" = $2, "usedAt" = now() where "id" = $1"#, &[&id, &counter]).await
    }

    pub async fn delete(db: &mut dyn Executor, id: Uuid) -> Result<(), DbError> {
        db.run(r#"delete from "passkey" where "id" = $1"#, &[&id]).await
    }
}

pub struct NewPasskey<'a> {
    pub user_id: Uuid,
    pub name: &'a str,
    pub credential_id: &'a str,
    pub public_key: &'a [u8],
    pub counter: i64,
    pub transports: &'a [String],
    pub backed_up: bool,
    pub device_type: &'a str,
}

/// a ceremony's challenge lives 5 minutes, like immich's `CHALLENGE_TTL`.
pub async fn create_challenge(
    db: &mut dyn Executor,
    kind: &str,
    challenge: &str,
    user_id: Option<Uuid>,
) -> Result<(), DbError> {
    db.run(
        r#"insert into "auth_challenge" ("type", "challenge", "userId", "expiresAt") values ($1, $2, $3, now() + interval '5 minutes')"#,
        &[&kind, &challenge, &user_id],
    )
    .await
}

/// `consume`: deletes a live challenge of that type, answering whether there was one and its user.
pub async fn consume_challenge(
    db: &mut dyn Executor,
    kind: &str,
    challenge: &str,
) -> Result<Option<Option<Uuid>>, DbError> {
    let row = db
        .query_opt(
            r#"delete from "auth_challenge" where "challenge" = $1 and "type" = $2 and "expiresAt" > now() returning "id", "userId""#,
            &[&challenge, &kind],
        )
        .await?;
    Ok(row.map(|row| row.get(1)))
}

/// `deleteExpired`, the `AuthChallengeCleanup` job.
pub async fn delete_expired_challenges(db: &mut dyn Executor) -> Result<usize, DbError> {
    let rows = db.query_all(r#"delete from "auth_challenge" where "expiresAt" <= now() returning "id""#, &[]).await?;
    Ok(rows.len())
}

/// `PasskeyAccess.checkOwnerAccess`.
pub async fn owned(db: &mut dyn Executor, user_id: Uuid, id: Uuid) -> Result<bool, DbError> {
    let row = db.query_opt(r#"select 1 from "passkey" where "id" = $1 and "userId" = $2"#, &[&id, &user_id]).await?;
    Ok(row.is_some())
}
