//! gallery's `NotificationService` and `NotificationAdminService`: the in app notifications, their
//! album invite and update jobs, and the emails.
//!
//! with jobs on, album invites and updates queue gallery's `NotifyAlbumInvite` and
//! `NotifyAlbumUpdate` like gallery does. with jobs off, imora writes the in app notification itself,
//! the update one after gallery's five minute quiet period kept in memory, and sends no email.

use std::{collections::HashMap, sync::Mutex, time::Duration};

use serde_json::{Map, Value, json};
use tokio::task::AbortHandle;
use uuid::Uuid;

use crate::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::Sql,
    emails::{self, Template},
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    jobs::JobItem,
    smtp, socket,
    state::AppState,
    system_config,
};

pub const LEVELS: [&str; 4] = ["success", "error", "warning", "info"];
pub const TYPES: [&str; 7] =
    ["JobFailed", "BackupFailed", "SystemMessage", "AlbumInvite", "AlbumUpdate", "ClusterGroupRequest", "Custom"];

/// `NotificationService.albumUpdateEmailDelayMs`.
pub const ALBUM_UPDATE_DELAY: Duration = Duration::from_secs(300);

/// `columns.notification`, dates the way javascript prints them.
const COLUMNS: &str = r#"id::text, to_char("createdAt" at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"'),
  level::text, type::text, title, description, data::text,
  to_char("readAt" at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"')"#;

/// `mapNotification`: missing description, data and read date are left out.
fn map(row: Vec<Option<String>>) -> Value {
    let mut out = Map::new();
    for (index, key) in
        ["id", "createdAt", "level", "type", "title", "description", "data", "readAt"].iter().enumerate()
    {
        let Some(value) = row.get(index).cloned().flatten() else { continue };
        let value =
            if *key == "data" { serde_json::from_str(&value).unwrap_or(Value::Null) } else { Value::from(value) };
        out.insert((*key).into(), value);
    }
    Value::Object(out)
}

async fn rows(db: &mut toasty::Db, sql: Sql) -> ApiResult<Vec<Value>> {
    Ok(sql.text_rows(db).await?.into_iter().map(map).collect())
}

// dtos.

/// `NotificationSearchDto`.
pub struct NotificationSearch {
    id: Option<Uuid>,
    level: Option<String>,
    kind: Option<String>,
    unread: Option<bool>,
}

impl Dto for NotificationSearch {
    fn validate(v: &mut Validator) -> Self {
        Self {
            id: v.optional_uuid("id"),
            level: v.optional_enum("level", &LEVELS),
            kind: v.optional_enum("type", &TYPES),
            unread: v.optional_stringbool("unread"),
        }
    }
}

/// `NotificationUpdateDto`, the outer option is presence.
pub struct NotificationUpdate {
    read_at: Option<Option<String>>,
}

impl Dto for NotificationUpdate {
    fn validate(v: &mut Validator) -> Self {
        Self { read_at: v.optional_nullable_iso_datetime("readAt") }
    }
}

/// `NotificationUpdateAllDto`.
pub struct NotificationUpdateAll {
    ids: Vec<Uuid>,
    read_at: Option<Option<String>>,
}

impl Dto for NotificationUpdateAll {
    fn validate(v: &mut Validator) -> Self {
        let ids = v.uuid_list("ids", false).unwrap_or_default();
        v.refine_min_items("ids", 1);
        Self { ids, read_at: v.optional_nullable_iso_datetime("readAt") }
    }
}

/// `NotificationDeleteAllDto`.
pub struct NotificationDeleteAll {
    ids: Vec<Uuid>,
}

impl Dto for NotificationDeleteAll {
    fn validate(v: &mut Validator) -> Self {
        let ids = v.uuid_list("ids", false).unwrap_or_default();
        v.refine_min_items("ids", 1);
        Self { ids }
    }
}

/// `NotificationCreateDto`, its `readAt` is checked but not stored, like gallery.
pub struct NotificationCreate {
    level: Option<String>,
    kind: Option<String>,
    title: String,
    description: Option<Option<String>>,
    data: Option<Map<String, Value>>,
    user_id: Uuid,
}

impl Dto for NotificationCreate {
    fn validate(v: &mut Validator) -> Self {
        let level = v.optional_enum("level", &LEVELS);
        let kind = v.optional_enum("type", &TYPES);
        let title = v.string("title");
        let description = v.optional_raw_nullable_string("description");
        let data = v.raw("data").is_some().then(|| v.record("data"));
        v.optional_nullable_iso_datetime("readAt");
        Self { level, kind, title, description, data, user_id: v.uuid("userId") }
    }
}

/// `TemplateDto`.
pub struct TemplateBody {
    template: String,
}

impl Dto for TemplateBody {
    fn validate(v: &mut Validator) -> Self {
        Self { template: v.string("template") }
    }
}

/// `SystemConfigSmtpDto`, parsed with the config schema's `notifications.smtp` node.
pub struct SmtpBody(Value);

impl Dto for SmtpBody {
    fn validate(v: &mut Validator) -> Self {
        let input = v.input();
        let node = &system_config::schema()["shape"]["notifications"]["shape"]["smtp"];
        let mut parser = system_config::zod::Parser::default();
        let parsed = parser.parse(node, Some(&input), &[]);
        v.extend_issues(parser.into_issues());
        Self(parsed.unwrap_or(Value::Null))
    }
}

// the user routes.

/// `search`: the user's notifications that are not deleted, newest first.
pub async fn search(db: &mut toasty::Db, auth: &AuthContext, dto: NotificationSearch) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let mut filters = vec![format!(r#""userId" = {}::uuid"#, sql.param(auth.user.id))];
    if let Some(id) = dto.id {
        filters.push(format!(r#""id" = {}::uuid"#, sql.param(id)));
    }
    if let Some(level) = &dto.level {
        filters.push(format!(r#""level"::text = {}"#, sql.param(level)));
    }
    if let Some(kind) = &dto.kind {
        filters.push(format!(r#""type"::text = {}"#, sql.param(kind)));
    }
    if dto.unread == Some(true) {
        filters.push(r#""readAt" is null"#.into());
    }
    sql.push(&format!(
        r#"select {COLUMNS} from "notification" where ({}) and "deletedAt" is null order by "createdAt" desc"#,
        filters.join(" and ")
    ));
    Ok(Value::Array(rows(db, sql).await?))
}

/// `get`: gallery's query only finds deleted notifications, so live ones answer not found.
pub async fn get(db: &mut toasty::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Value> {
    access::require(db, auth, Permission::NotificationRead, &[id]).await?;
    let mut sql = Sql::default();
    let id = sql.param(id);
    sql.push(&format!(r#"select {COLUMNS} from "notification" where "id" = {id}::uuid and "deletedAt" is not null"#));
    rows(db, sql).await?.into_iter().next().ok_or_else(|| ApiError::bad_request("Notification not found"))
}

/// kysely leaves `undefined` out of a `set`, which is empty without a read date and fails.
fn read_at(value: &Option<Option<String>>, sql: &mut Sql) -> ApiResult<String> {
    match value {
        None => Err(ApiError::internal("update with no values")),
        Some(None) => Ok("null".into()),
        Some(Some(date)) => Ok(format!("{}::timestamptz", sql.param(date))),
    }
}

/// `update`, a deleted notification is not found by the returning update.
pub async fn update(db: &mut toasty::Db, auth: &AuthContext, id: Uuid, dto: NotificationUpdate) -> ApiResult<Value> {
    access::require(db, auth, Permission::NotificationUpdate, &[id]).await?;
    let mut sql = Sql::default();
    let read = read_at(&dto.read_at, &mut sql)?;
    let id = sql.param(id);
    sql.push(&format!(
        r#"update "notification" set "readAt" = {read} where "deletedAt" is null and "id" = {id}::uuid returning {COLUMNS}"#
    ));
    rows(db, sql).await?.into_iter().next().ok_or_else(|| ApiError::internal("no result"))
}

/// `updateAll`.
pub async fn update_all(db: &mut toasty::Db, auth: &AuthContext, dto: NotificationUpdateAll) -> ApiResult<()> {
    access::require(db, auth, Permission::NotificationUpdate, &dto.ids).await?;
    let mut sql = Sql::default();
    let read = read_at(&dto.read_at, &mut sql)?;
    let ids = sql.uuids(&dto.ids);
    sql.push(&format!(r#"update "notification" set "readAt" = {read} where "id" = any({ids})"#));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(())
}

async fn soft_delete(db: &mut toasty::Db, ids: &[Uuid]) -> ApiResult<()> {
    let mut sql = Sql::default();
    let (now, ids) = (sql.param(crate::dto::iso(jiff::Timestamp::now())), sql.uuids(ids));
    sql.push(&format!(r#"update "notification" set "deletedAt" = {now}::timestamptz where "id" = any({ids})"#));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(())
}

/// `delete`.
pub async fn delete(db: &mut toasty::Db, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    access::require(db, auth, Permission::NotificationDelete, &[id]).await?;
    soft_delete(db, &[id]).await
}

/// `deleteAll`.
pub async fn delete_all(db: &mut toasty::Db, auth: &AuthContext, dto: NotificationDeleteAll) -> ApiResult<()> {
    access::require(db, auth, Permission::NotificationDelete, &dto.ids).await?;
    soft_delete(db, &dto.ids).await
}

/// `notificationRepository.create`, answered like `mapNotification`.
async fn insert(
    db: &mut toasty::Db,
    user: Uuid,
    kind: &str,
    level: &str,
    title: &str,
    description: Option<&str>,
    data: Option<&Value>,
) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let (user, kind, level, title) = (sql.param(user), sql.param(kind), sql.param(level), sql.param(title));
    let description = description.map(|d| sql.param(d)).unwrap_or_else(|| "null".into());
    let data = data.map(|d| format!("{}::jsonb", sql.param(d))).unwrap_or_else(|| "null".into());
    sql.push(&format!(
        r#"insert into "notification" ("userId", "type", "level", "title", "description", "data")
          values ({user}::uuid, {kind}, {level}, {title}, {description}, {data}) returning {COLUMNS}"#
    ));
    rows(db, sql).await?.into_iter().next().ok_or_else(|| ApiError::internal("no result"))
}

// the admin routes.

/// `NotificationAdminService.create`, with gallery's custom info defaults.
pub async fn create(db: &mut toasty::Db, dto: NotificationCreate) -> ApiResult<Value> {
    let data = dto.data.map(Value::Object);
    insert(
        db,
        dto.user_id,
        dto.kind.as_deref().unwrap_or("Custom"),
        dto.level.as_deref().unwrap_or("info"),
        &dto.title,
        dto.description.flatten().as_deref(),
        data.as_ref(),
    )
    .await
}

/// `getExternalDomain`.
fn base_url(config: &Value) -> String {
    match config["server"]["externalDomain"].as_str() {
        Some(domain) if !domain.is_empty() => domain.to_string(),
        _ => "https://my.immich.app".into(),
    }
}

/// `sendTestEmail`: checks the smtp settings sent, then mails the admin gallery's test email.
pub async fn send_test_email(state: &AppState, auth: &AuthContext, dto: SmtpBody) -> ApiResult<Value> {
    let db = &mut state.db();
    let user = crate::preferences::require_user(db, auth.user.id, false)
        .await
        .map_err(|_| ApiError::internal("User not found"))?;
    let smtp = dto.0;
    if let Err(error) = smtp::verify(&smtp["transport"]).await {
        tracing::debug!("smtp check failed: {error}");
        return Err(ApiError::bad_request("Failed to verify SMTP configuration"));
    }
    let config = system_config::load_value(db).await?;
    let email = emails::render(
        &Template::Test,
        &[("baseUrl", Some(&base_url(&config))), ("displayName", Some(&user.name))],
        "",
    );
    let message_id = smtp::send(
        &smtp["transport"],
        smtp::Mail {
            from: smtp["from"].as_str().unwrap_or_default(),
            to: &user.email,
            subject: "Test email from Noodle Gallery",
            html: &email.html,
            text: &email.text,
            images: &[],
        },
    )
    .await
    .map_err(ApiError::internal)?;
    Ok(json!({ "messageId": message_id }))
}

/// `getTemplate`: sample data, the stored custom template when none is sent. like gallery, the album
/// update preview falls back to the album invite template.
pub async fn template(db: &mut toasty::Db, name: &str, dto: TemplateBody) -> ApiResult<Value> {
    let config = system_config::load_value(db).await?;
    let base = base_url(&config);
    let stored = |key: &str| config["templates"]["email"][key].as_str().unwrap_or_default().to_string();
    let custom = |key: &str| if dto.template.is_empty() { stored(key) } else { dto.template.clone() };
    let html = match Template::from_name(name) {
        Some(Template::Welcome) => {
            emails::render(
                &Template::Welcome,
                &[
                    ("baseUrl", Some(&base)),
                    ("displayName", Some("John Doe")),
                    ("username", Some("john@doe.com")),
                    ("password", Some("thisIsAPassword123")),
                ],
                &custom("welcomeTemplate"),
            )
            .html
        }
        Some(Template::AlbumUpdate) => {
            emails::render(
                &Template::AlbumUpdate,
                &[
                    ("baseUrl", Some(&base)),
                    ("albumId", Some("1")),
                    ("albumName", Some("Favorite Photos")),
                    ("recipientName", Some("Jane Doe")),
                    ("cid", None),
                ],
                &custom("albumInviteTemplate"),
            )
            .html
        }
        Some(Template::AlbumInvite) => {
            emails::render(
                &Template::AlbumInvite,
                &[
                    ("baseUrl", Some(&base)),
                    ("albumId", Some("1")),
                    ("albumName", Some("John Doe's Favorites")),
                    ("senderName", Some("John Doe")),
                    ("recipientName", Some("Jane Doe")),
                    ("cid", None),
                ],
                &custom("albumInviteTemplate"),
            )
            .html
        }
        _ => String::new(),
    };
    Ok(json!({ "name": name, "html": html }))
}

// the jobs.

/// `sendAlbumLocalNotification`, stored as `JSON.stringify(...)` in the jsonb column like gallery.
async fn album_local(state: &AppState, album: &Value, user: Uuid, invite: bool, sender: Option<&str>) -> ApiResult<()> {
    let name = album["albumName"].as_str().unwrap_or_default();
    let description = if invite {
        format!("{} shared an album ({name}) with you", sender.unwrap_or("undefined"))
    } else {
        format!("New media has been added to the album ({name})")
    };
    let data = Value::String(json!({ "albumId": album["id"] }).to_string());
    let item = insert(
        &mut state.db(),
        user,
        if invite { "AlbumInvite" } else { "AlbumUpdate" },
        if invite { "success" } else { "info" },
        if invite { "Shared Album Invitation" } else { "Shared Album Update" },
        Some(&description),
        Some(&data),
    )
    .await?;
    socket::events::notification(state, user, item);
    Ok(())
}

async fn album(state: &AppState, id: &str) -> ApiResult<Option<Value>> {
    let mut sql = Sql::default();
    let id = sql.param(id);
    sql.push(&format!(
        r#"select json_build_object('id', id, 'albumName', "albumName", 'albumThumbnailAssetId', "albumThumbnailAssetId")::text
          from album where id = {id}::uuid and "deletedAt" is null"#
    ));
    Ok(sql.text(&mut state.db()).await?.and_then(|text| serde_json::from_str(&text).ok()))
}

async fn recipient(state: &AppState, id: &str) -> Option<crate::db::User> {
    let id = Uuid::parse_str(id).ok()?;
    crate::preferences::require_user(&mut state.db(), id, false).await.ok()
}

/// `getAlbumThumbnailAttachment`: the thumbnail file of the album's cover, when there is exactly one.
async fn thumbnail(state: &AppState, album: &Value) -> ApiResult<Option<smtp::InlineImage>> {
    let Some(asset) = album["albumThumbnailAssetId"].as_str() else { return Ok(None) };
    let mut sql = Sql::default();
    let asset = sql.param(asset);
    sql.push(&format!(
        r#"select "path" from "asset_file" where "assetId" = {asset}::uuid and "type" = 'thumbnail' order by "isEdited" desc limit 1"#
    ));
    let Some(path) = sql.text(&mut state.db()).await? else { return Ok(None) };
    if !path.starts_with('/') {
        tracing::warn!("album thumbnail {path} is in object storage, imora does not attach it");
        return Ok(None);
    }
    let extension =
        std::path::Path::new(&path).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    Ok(Some(smtp::InlineImage { filename: format!("album-thumbnail{extension}"), cid: "album-thumbnail".into(), path }))
}

async fn email_enabled(state: &AppState, user: Uuid, key: &str) -> ApiResult<bool> {
    let preferences = crate::preferences::get(&mut state.db(), user).await?;
    let email = &preferences["emailNotifications"];
    Ok(email["enabled"] == true && email[key] == true)
}

fn image_data(image: &Option<smtp::InlineImage>) -> Option<Value> {
    image.as_ref().map(|i| json!([{ "filename": i.filename, "cid": i.cid, "path": i.path }]))
}

fn send_mail(to: &str, subject: String, email: emails::Rendered, image: &Option<smtp::InlineImage>) -> JobItem {
    let mut data = json!({ "to": to, "subject": subject, "html": email.html, "text": email.text });
    if let Some(images) = image_data(image) {
        data["imageAttachments"] = images;
    }
    JobItem::new("SendMail", data)
}

use crate::jobs::worker::JobStatus;

/// `NotifyAlbumInvite`: the in app notification, then the email when the recipient wants it.
pub async fn notify_album_invite(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let text = |key: &str| data[key].as_str().unwrap_or_default().to_string();
    let Some(album) = album(&state, &text("id")).await.map_err(|e| anyhow::anyhow!("{e:?}"))? else {
        return Ok(JobStatus::Skipped);
    };
    let Some(user) = recipient(&state, &text("recipientId")).await else { return Ok(JobStatus::Skipped) };
    let sender = data["senderName"].as_str();
    album_local(&state, &album, user.id, true, sender).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    if !email_enabled(&state, user.id, "albumInvite").await.map_err(|e| anyhow::anyhow!("{e:?}"))? {
        return Ok(JobStatus::Skipped);
    }
    let image = thumbnail(&state, &album).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let config = system_config::load_value(&mut state.db()).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let name = album["albumName"].as_str().unwrap_or_default();
    let email = emails::render(
        &Template::AlbumInvite,
        &[
            ("baseUrl", Some(&base_url(&config))),
            ("albumId", album["id"].as_str()),
            ("albumName", Some(name)),
            ("senderName", sender),
            ("recipientName", Some(&user.name)),
            ("cid", image.as_ref().map(|i| i.cid.as_str())),
        ],
        config["templates"]["email"]["albumInviteTemplate"].as_str().unwrap_or_default(),
    );
    let job = send_mail(&user.email, format!("You have been added to a shared album - {name}"), email, &image);
    state.jobs.queue(job).await?;
    Ok(JobStatus::Success)
}

/// `NotifyAlbumUpdate`: the in app notification, then the email when the recipient wants it.
pub async fn notify_album_update(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let text = |key: &str| data[key].as_str().unwrap_or_default().to_string();
    let Some(album) = album(&state, &text("id")).await.map_err(|e| anyhow::anyhow!("{e:?}"))? else {
        return Ok(JobStatus::Skipped);
    };
    let Some(user) = recipient(&state, &text("recipientId")).await else { return Ok(JobStatus::Skipped) };
    album_local(&state, &album, user.id, false, None).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let image = thumbnail(&state, &album).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let config = system_config::load_value(&mut state.db()).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    if !email_enabled(&state, user.id, "albumUpdate").await.map_err(|e| anyhow::anyhow!("{e:?}"))? {
        return Ok(JobStatus::Skipped);
    }
    let name = album["albumName"].as_str().unwrap_or_default();
    let email = emails::render(
        &Template::AlbumUpdate,
        &[
            ("baseUrl", Some(&base_url(&config))),
            ("albumId", album["id"].as_str()),
            ("albumName", Some(name)),
            ("recipientName", Some(&user.name)),
            ("cid", image.as_ref().map(|i| i.cid.as_str())),
        ],
        config["templates"]["email"]["albumUpdateTemplate"].as_str().unwrap_or_default(),
    );
    let job = send_mail(&user.email, format!("New media has been added to an album - {name}"), email, &image);
    state.jobs.queue(job).await?;
    Ok(JobStatus::Success)
}

/// `NotifyUserSignup`: the welcome email, with the password the admin set when there is one.
pub async fn notify_user_signup(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let Some(user) = recipient(&state, data["id"].as_str().unwrap_or_default()).await else {
        return Ok(JobStatus::Skipped);
    };
    let config = system_config::load_value(&mut state.db()).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let email = emails::render(
        &Template::Welcome,
        &[
            ("baseUrl", Some(&base_url(&config))),
            ("displayName", Some(&user.name)),
            ("username", Some(&user.email)),
            ("password", data["password"].as_str()),
        ],
        config["templates"]["email"]["welcomeTemplate"].as_str().unwrap_or_default(),
    );
    state.jobs.queue(send_mail(&user.email, "Welcome to Noodle Gallery".into(), email, &None)).await?;
    Ok(JobStatus::Success)
}

/// `SendMail`, skipped while email is off.
pub async fn send_mail_job(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = system_config::load_value(&mut state.db()).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let smtp = &config["notifications"]["smtp"];
    if smtp["enabled"] != true {
        return Ok(JobStatus::Skipped);
    }
    let images: Vec<smtp::InlineImage> = data["imageAttachments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|i| smtp::InlineImage {
            filename: i["filename"].as_str().unwrap_or_default().into(),
            cid: i["cid"].as_str().unwrap_or_default().into(),
            path: i["path"].as_str().unwrap_or_default().into(),
        })
        .collect();
    let text = |key: &str| data[key].as_str().unwrap_or_default();
    let id = smtp::send(
        &smtp["transport"],
        smtp::Mail {
            from: smtp["from"].as_str().unwrap_or_default(),
            to: text("to"),
            subject: text("subject"),
            html: text("html"),
            text: text("text"),
            images: &images,
        },
    )
    .await
    .map_err(|e| anyhow::anyhow!(e))?;
    tracing::info!("Sent mail with id: {id}");
    Ok(JobStatus::Success)
}

/// `NotificationsCleanup`, gallery's query as written: its `"readAt" = null` never matches.
pub async fn cleanup(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    let now = jiff::Timestamp::now();
    let ago = |days: i64| crate::dto::iso(now - jiff::SignedDuration::from_hours(days * 24));
    let mut sql = Sql::default();
    let (deleted, read, read_created, unread_created) =
        (sql.param(ago(3)), sql.param(ago(2)), sql.param(ago(15)), sql.param(ago(30)));
    sql.push(&format!(
        r#"delete from "notification" where (("deletedAt" is not null and "deletedAt" < {deleted}::timestamptz)
          or ("readAt" > {read}::timestamptz and "createdAt" < {read_created}::timestamptz)
          or ("readAt" = null and "createdAt" < {unread_created}::timestamptz))"#
    ));
    sql.try_execute(&mut state.db()).await.map_err(|e| anyhow::anyhow!(e))?;
    Ok(JobStatus::Success)
}

// the events.

#[derive(Default)]
pub struct Notifier {
    pending: Mutex<HashMap<String, AbortHandle>>,
}

impl Notifier {
    /// `AlbumInvite`.
    pub async fn album_invite(&self, state: &AppState, album_id: Uuid, recipient: Uuid, sender: &str) {
        let result = if state.jobs.enabled() {
            let data = json!({ "id": album_id, "recipientId": recipient, "senderName": sender });
            state.jobs.queue(JobItem::new("NotifyAlbumInvite", data)).await.map_err(|e| e.to_string())
        } else {
            match (album(state, &album_id.to_string()).await, self::recipient(state, &recipient.to_string()).await) {
                (Ok(Some(album)), Some(_)) => {
                    album_local(state, &album, recipient, true, Some(sender)).await.map_err(|e| e.message)
                }
                (Err(error), _) => Err(error.message),
                _ => Ok(()),
            }
        };
        if let Err(error) = result {
            tracing::error!("unable to send the album invite notification: {error}");
        }
    }

    /// `AlbumUpdate`: one per album and recipient, sent once additions stop for five minutes.
    pub fn album_update(&self, state: &AppState, album_id: Uuid, recipients: &[Uuid]) {
        if state.jobs.enabled() {
            let (state, recipients) = (state.clone(), recipients.to_vec());
            tokio::spawn(async move {
                for recipient in recipients {
                    // gallery drops the pending job and queues a new one, which restarts the delay.
                    if let Ok(queue) = state.jobs.queue_handle("notifications").await {
                        let _ = queue.remove(&format!("{album_id}/{recipient}")).await;
                    }
                    let data = json!({ "id": album_id, "recipientId": recipient, "delay": ALBUM_UPDATE_DELAY.as_millis() as u64 });
                    if let Err(error) = state.jobs.queue(JobItem::new("NotifyAlbumUpdate", data)).await {
                        tracing::error!("unable to queue the album update notification: {error}");
                    }
                }
            });
            return;
        }
        let mut pending = self.pending.lock().unwrap();
        for &recipient in recipients {
            let key = format!("{album_id}/{recipient}");
            if let Some(previous) = pending.remove(&key) {
                previous.abort();
            }
            let state = state.clone();
            let task = tokio::spawn(async move {
                tokio::time::sleep(ALBUM_UPDATE_DELAY).await;
                let user = self::recipient(&state, &recipient.to_string()).await;
                let result = match album(&state, &album_id.to_string()).await {
                    Ok(Some(album)) if user.is_some() => album_local(&state, &album, recipient, false, None).await,
                    other => other.map(|_| ()),
                };
                if let Err(error) = result {
                    tracing::error!("unable to send the album update notification: {}", error.message);
                }
            });
            pending.insert(key, task.abort_handle());
        }
        pending.retain(|_, handle| !handle.is_finished());
    }
}
