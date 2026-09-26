//! gallery's album notifications. gallery queues jobs that write an in app
//! notification and send an email, imora writes the notification itself and
//! does not send email yet.

use std::{collections::HashMap, sync::Mutex, time::Duration};

use tokio::task::AbortHandle;
use uuid::Uuid;

use crate::{db::raw::Sql, error::ApiResult};

/// `NotificationService.albumUpdateEmailDelayMs`.
const ALBUM_UPDATE_DELAY: Duration = Duration::from_secs(300);

#[derive(Default)]
pub struct Notifier {
    pending: Mutex<HashMap<String, AbortHandle>>,
}

#[derive(Clone, Copy)]
enum Kind {
    Invite,
    Update,
}

/// `sendAlbumLocalNotification`, skipped like the job when the album or recipient is gone. gallery
/// stores `JSON.stringify(...)` in the jsonb column, so the data is a json string.
async fn send(db: &mut toasty::Db, kind: Kind, album_id: Uuid, recipient: Uuid, sender: Option<&str>) -> ApiResult<()> {
    let mut sql = Sql::default();
    let (album, user) = (sql.param(album_id), sql.param(recipient));
    let (kind_name, level, title) = match kind {
        Kind::Invite => ("AlbumInvite", "success", "Shared Album Invitation"),
        Kind::Update => ("AlbumUpdate", "info", "Shared Album Update"),
    };
    let (kind_name, level, title) = (sql.param(kind_name), sql.param(level), sql.param(title));
    let sender = sql.param(sender.unwrap_or_default());
    let description = match kind {
        Kind::Invite => format!(r#"{sender} || ' shared an album (' || album."albumName" || ') with you'"#),
        Kind::Update => r#"'New media has been added to the album (' || album."albumName" || ')'"#.to_string(),
    };
    sql.push(&format!(
        r#"insert into notification ("userId", type, level, title, description, data)
        select "user".id, {kind_name}, {level}, {title}, {description}, to_jsonb('{{"albumId":"' || album.id || '"}}')
        from album, "user"
        where album.id = {album}::uuid and album."deletedAt" is null and "user".id = {user}::uuid and "user"."deletedAt" is null
        returning id"#
    ));
    if sql.uuids_column(db).await?.is_empty() {
        tracing::debug!("skipped the album notification, the album or the recipient is gone");
    }
    Ok(())
}

impl Notifier {
    /// `AlbumInvite`: the invited user is told right away.
    pub async fn album_invite(&self, db: &mut toasty::Db, album_id: Uuid, recipient: Uuid, sender: &str) {
        if let Err(error) = send(db, Kind::Invite, album_id, recipient, Some(sender)).await {
            tracing::error!("unable to send the album invite notification: {}", error.message);
        }
    }

    /// `AlbumUpdate`: one notification per album and recipient, sent once additions stop for five minutes.
    pub fn album_update(&self, db: &toasty::Db, album_id: Uuid, recipients: &[Uuid]) {
        let mut pending = self.pending.lock().unwrap();
        for &recipient in recipients {
            let key = format!("{album_id}/{recipient}");
            if let Some(previous) = pending.remove(&key) {
                previous.abort();
            }
            let mut db = db.clone();
            let task = tokio::spawn(async move {
                tokio::time::sleep(ALBUM_UPDATE_DELAY).await;
                if let Err(error) = send(&mut db, Kind::Update, album_id, recipient, None).await {
                    tracing::error!("unable to send the album update notification: {}", error.message);
                }
            });
            pending.insert(key, task.abort_handle());
        }
        pending.retain(|_, handle| !handle.is_finished());
    }
}
