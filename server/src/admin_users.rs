//! `/admin/users` and the account routes of `/users/me`, gallery's `UserAdminService` and
//! `UserService.updateMe`.
//!
//! a user created with `notify` gets gallery's welcome email job. gallery also queues a job that
//! erases a user deleted with `force`, imora does not, a forced delete waits for the nightly clean up.

use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    auth::{AuthContext, crypto},
    db::{Session, User, raw::Sql},
    dto::{SessionResponse, UserAdminResponse},
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    people::unsupported,
    preferences::require_user,
    system_config::SystemConfig,
    users::{self, NewUser, sanitize_storage_label},
};

const AVATAR_COLORS: [&str; 10] =
    ["primary", "pink", "red", "yellow", "blue", "green", "purple", "orange", "gray", "amber"];
const VISIBILITIES: [&str; 4] = ["archive", "timeline", "hidden", "locked"];

/// `sanitizeFilename`: dots dropped, then the path characters.
fn sanitize_label(label: String) -> String {
    sanitize_storage_label(&label.replace('.', ""))
}

/// `UserAdminSearchDto`.
pub struct UserSearch {
    with_deleted: Option<bool>,
    id: Option<Uuid>,
}

impl Dto for UserSearch {
    fn validate(v: &mut Validator) -> Self {
        Self { with_deleted: v.optional_stringbool("withDeleted"), id: v.optional_uuid("id") }
    }
}

/// `UserAdminCreateDto`.
pub struct UserCreate {
    email: String,
    password: String,
    name: String,
    avatar_color: Option<Option<String>>,
    pin_code: Option<Option<String>>,
    storage_label: Option<Option<String>>,
    quota_size_in_bytes: Option<Option<i64>>,
    should_change_password: Option<bool>,
    is_admin: Option<bool>,
    notify: Option<bool>,
}

impl Dto for UserCreate {
    fn validate(v: &mut Validator) -> Self {
        let dto = Self {
            email: v.email("email"),
            password: v.string("password"),
            name: v.string("name"),
            avatar_color: v.optional_nullable_enum("avatarColor", &AVATAR_COLORS),
            pin_code: v.optional_nullable_pin_code("pinCode"),
            storage_label: v.optional_raw_nullable_string("storageLabel").map(|l| l.map(sanitize_label)),
            quota_size_in_bytes: v.optional_nullable_int_range("quotaSizeInBytes", 0, i64::MAX),
            should_change_password: v.optional_bool("shouldChangePassword"),
            is_admin: None,
            notify: None,
        };
        let notify = v.optional_bool("notify");
        Self { is_admin: v.optional_bool("isAdmin"), notify, ..dto }
    }
}

/// `UserAdminUpdateDto`.
pub struct UserUpdate {
    email: Option<String>,
    password: Option<String>,
    pin_code: Option<Option<String>>,
    name: Option<String>,
    avatar_color: Option<Option<String>>,
    storage_label: Option<Option<String>>,
    should_change_password: Option<bool>,
    quota_size_in_bytes: Option<Option<i64>>,
    is_admin: Option<bool>,
}

impl Dto for UserUpdate {
    fn validate(v: &mut Validator) -> Self {
        Self {
            email: v.optional_email("email"),
            password: v.optional_string("password"),
            pin_code: v.optional_nullable_pin_code("pinCode"),
            name: v.optional_string("name"),
            avatar_color: v.optional_nullable_enum("avatarColor", &AVATAR_COLORS),
            storage_label: v.optional_raw_nullable_string("storageLabel").map(|l| l.map(sanitize_label)),
            should_change_password: v.optional_bool("shouldChangePassword"),
            quota_size_in_bytes: v.optional_nullable_int_range("quotaSizeInBytes", 0, i64::MAX),
            is_admin: v.optional_bool("isAdmin"),
        }
    }
}

/// `UserUpdateMeDto`.
pub struct UpdateMe {
    email: Option<String>,
    password: Option<String>,
    name: Option<String>,
    avatar_color: Option<Option<String>>,
}

impl Dto for UpdateMe {
    fn validate(v: &mut Validator) -> Self {
        Self {
            email: v.optional_email("email"),
            password: v.optional_string("password"),
            name: v.optional_string("name"),
            avatar_color: v.optional_nullable_enum("avatarColor", &AVATAR_COLORS),
        }
    }
}

/// `UserAdminDeleteDto`.
pub struct UserDelete {
    force: Option<bool>,
}

impl Dto for UserDelete {
    fn validate(v: &mut Validator) -> Self {
        Self { force: v.optional_bool("force") }
    }
}

/// `AssetStatsDto`.
pub struct AssetStats {
    visibility: Option<String>,
    is_favorite: Option<bool>,
    is_trashed: Option<bool>,
}

impl Dto for AssetStats {
    fn validate(v: &mut Validator) -> Self {
        Self {
            visibility: v.optional_enum("visibility", &VISIBILITIES),
            is_favorite: v.optional_stringbool("isFavorite"),
            is_trashed: v.optional_stringbool("isTrashed"),
        }
    }
}

/// `mapUserAdmin` of a user read fresh from the database.
pub async fn admin_json(db: &mut toasty::Db, id: Uuid) -> ApiResult<Value> {
    let user = User::filter_by_id(id).first().exec(db).await?.ok_or_else(|| ApiError::internal("user vanished"))?;
    let license = users::license(db, id).await?;
    Ok(serde_json::to_value(UserAdminResponse::new(&user, license))?)
}

/// `getByEmail`, among users that are not deleted.
async fn email_taken_by_other(db: &mut toasty::Db, email: &str, id: Uuid) -> ApiResult<bool> {
    Ok(users::find_by_email(db, email).await?.is_some_and(|user| user.id != id))
}

pub async fn search(db: &mut toasty::Db, dto: UserSearch) -> ApiResult<Value> {
    let mut list: Vec<User> = User::all()
        .exec(db)
        .await?
        .into_iter()
        .filter(|user| dto.with_deleted == Some(true) || user.deleted_at.is_none())
        .filter(|user| dto.id.is_none_or(|id| user.id == id))
        .collect();
    list.sort_by_key(|user| std::cmp::Reverse(user.created_at));
    let mut out = Vec::with_capacity(list.len());
    for user in list {
        let license = users::license(db, user.id).await?;
        out.push(serde_json::to_value(UserAdminResponse::new(&user, license))?);
    }
    Ok(out.into())
}

pub async fn create(state: &crate::state::AppState, dto: UserCreate) -> ApiResult<Value> {
    let db = &mut state.db();
    let config = SystemConfig::load(db).await?;
    let (notify, password) = (dto.notify == Some(true), dto.password.clone());
    if !config.oauth.enabled && dto.password.is_empty() {
        return Err(ApiError::bad_request("password is required"));
    }
    let user = users::create(
        db,
        NewUser {
            email: dto.email,
            name: dto.name,
            password: Some(dto.password),
            is_admin: dto.is_admin.unwrap_or(false),
            oauth_id: String::new(),
            storage_label: dto.storage_label.flatten(),
            quota_size_in_bytes: dto.quota_size_in_bytes.flatten(),
            avatar_color: dto.avatar_color.flatten(),
            pin_code: dto.pin_code.flatten(),
            should_change_password: dto.should_change_password,
        },
    )
    .await?;
    // `UserSignup`: the welcome email, with the password the admin typed.
    if notify {
        let data = serde_json::json!({ "id": user.id, "password": password });
        let job = crate::jobs::JobItem::new("NotifyUserSignup", data);
        state.jobs.queue(job).await.map_err(ApiError::internal)?;
    }
    admin_json(db, user.id).await
}

pub async fn get(db: &mut toasty::Db, id: Uuid) -> ApiResult<Value> {
    require_user(db, id, true).await?;
    admin_json(db, id).await
}

/// `syncUsage` for one user: the sum of their originals, unless the fork counts files on disk.
async fn sync_usage(db: &mut toasty::Db, id: Uuid) -> ApiResult<()> {
    let config = crate::system_config::load_value(db).await?;
    if config["storageUsage"]["includeDerivatives"] == true {
        return Err(unsupported("storage usage counting generated files"));
    }
    let mut sql = Sql::default();
    let id = sql.param(id);
    sql.push(&format!(
        r#"update "user" set "quotaUsageInBytes" = (select coalesce(sum("asset_exif"."fileSizeInByte"), 0) as "usage"
            from "asset" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id"
            where "asset"."libraryId" is null and "asset"."ownerId" = "user"."id"), "updatedAt" = now()
          where "user"."deletedAt" is null and "user"."id" = {id}::uuid returning "id""#
    ));
    sql.uuids_column(db).await?;
    Ok(())
}

pub async fn update(db: &mut toasty::Db, auth: &AuthContext, id: Uuid, dto: UserUpdate) -> ApiResult<Value> {
    let user = require_user(db, id, false).await?;
    if dto.is_admin.is_some_and(|admin| admin != auth.user.is_admin) && auth.user.id == id {
        return Err(ApiError::bad_request("Admin status can only be changed by another admin"));
    }
    if let Some(Some(quota)) = dto.quota_size_in_bytes
        && quota != 0
        && user.quota_size_in_bytes != Some(quota)
    {
        sync_usage(db, id).await?;
    }
    if let Some(email) = dto.email.as_deref().filter(|e| !e.is_empty())
        && email_taken_by_other(db, email, id).await?
    {
        return Err(ApiError::bad_request("Email is not available"));
    }
    if let Some(Some(label)) = dto.storage_label.as_ref().filter(|l| l.as_deref().is_some_and(|l| !l.is_empty())) {
        let taken = User::filter(User::fields().storage_label().eq(label.clone()))
            .exec(db)
            .await?
            .into_iter()
            .any(|other| other.deleted_at.is_none() && other.id != id);
        if taken {
            return Err(ApiError::bad_request("Storage label already in use by another account"));
        }
    }

    let mut sql = Sql::default();
    let mut sets = Vec::new();
    let mut text = |sql: &mut Sql, column: &str, value: Option<Option<String>>| {
        if let Some(value) = value {
            sets.push(match value {
                Some(value) => format!(r#""{column}" = {}"#, sql.param(value)),
                None => format!(r#""{column}" = null"#),
            });
        }
    };
    text(&mut sql, "email", dto.email.map(Some));
    let password = match dto.password {
        Some(p) if !p.is_empty() => Some(crypto::hash_secret(&p).map_err(ApiError::internal)?),
        other => other,
    };
    text(&mut sql, "password", password.map(Some));
    let pin_code = match dto.pin_code {
        Some(Some(p)) if !p.is_empty() => Some(Some(crypto::hash_secret(&p).map_err(ApiError::internal)?)),
        other => other,
    };
    text(&mut sql, "pinCode", pin_code);
    text(&mut sql, "name", dto.name.map(Some));
    text(&mut sql, "avatarColor", dto.avatar_color);
    text(&mut sql, "storageLabel", dto.storage_label.map(|l| l.filter(|l| !l.is_empty())));
    if let Some(value) = dto.should_change_password {
        sets.push(format!(r#""shouldChangePassword" = {value}"#));
    }
    if let Some(quota) = dto.quota_size_in_bytes {
        sets.push(match quota {
            Some(quota) => format!(r#""quotaSizeInBytes" = {quota}"#),
            None => r#""quotaSizeInBytes" = null"#.into(),
        });
    }
    if let Some(value) = dto.is_admin {
        sets.push(format!(r#""isAdmin" = {value}"#));
    }
    sets.push(r#""updatedAt" = now()"#.into());
    let id_param = sql.param(id);
    sql.push(&format!(
        r#"update "user" set {} where "user"."id" = {id_param}::uuid and "user"."deletedAt" is null returning "id""#,
        sets.join(", ")
    ));
    sql.uuids_column(db).await?;
    admin_json(db, id).await
}

/// the albums a user owns that sit in a shared space, which gallery tidies up on delete and restore.
async fn owns_space_albums(db: &mut toasty::Db, id: Uuid) -> ApiResult<bool> {
    let mut sql = Sql::default();
    let id = sql.param(id);
    sql.push(&format!(
        r#"select "album_user"."albumId" from "album_user" inner join "shared_space_album"
            on "shared_space_album"."albumId" = "album_user"."albumId"
          where "album_user"."userId" = {id}::uuid and "album_user"."role" = 'owner' limit 1"#
    ));
    Ok(!sql.uuids_column(db).await?.is_empty())
}

async fn set_owned_albums_deleted(db: &mut toasty::Db, id: Uuid, deleted: bool) -> ApiResult<()> {
    let mut sql = Sql::default();
    let id = sql.param(id);
    let value = if deleted { "date_trunc('milliseconds', now())" } else { "null" };
    sql.push(&format!(
        r#"update "album" set "deletedAt" = {value} where exists (select from "album_user"
            where "album_user"."albumId" = "album"."id" and "album_user"."role" = 'owner'
              and "album_user"."userId" = {id}::uuid) returning "id""#
    ));
    sql.uuids_column(db).await?;
    Ok(())
}

pub async fn delete(db: &mut toasty::Db, auth: &AuthContext, id: Uuid, dto: UserDelete) -> ApiResult<Value> {
    require_user(db, id, false).await?;
    if auth.user.id == id {
        return Err(ApiError::forbidden("Cannot delete your own account"));
    }
    if owns_space_albums(db, id).await? {
        return Err(unsupported("deleting a user with albums in shared spaces"));
    }
    set_owned_albums_deleted(db, id, true).await?;
    let status = if dto.force == Some(true) { "removing" } else { "deleted" };
    let mut sql = Sql::default();
    let (id_param, status) = (sql.param(id), sql.param(status));
    sql.push(&format!(
        r#"update "user" set "status" = {status}, "deletedAt" = date_trunc('milliseconds', now())
          where "user"."id" = {id_param}::uuid and "user"."deletedAt" is null returning "id""#
    ));
    sql.uuids_column(db).await?;
    admin_json(db, id).await
}

pub async fn restore(db: &mut toasty::Db, id: Uuid) -> ApiResult<Value> {
    require_user(db, id, true).await?;
    if owns_space_albums(db, id).await? {
        return Err(unsupported("restoring a user with albums in shared spaces"));
    }
    set_owned_albums_deleted(db, id, false).await?;
    let mut sql = Sql::default();
    let id_param = sql.param(id);
    sql.push(&format!(
        r#"update "user" set "status" = 'active', "deletedAt" = null where "user"."id" = {id_param}::uuid returning "id""#
    ));
    sql.uuids_column(db).await?;
    admin_json(db, id).await
}

/// `getByUserId`: the sessions that have not expired, most recently used first.
pub async fn sessions(db: &mut toasty::Db, id: Uuid) -> ApiResult<Value> {
    let Some(user) = User::filter_by_id(id).first().exec(db).await? else { return Ok(json!([])) };
    if user.deleted_at.is_some() {
        return Ok(json!([]));
    }
    let now = jiff::Timestamp::now();
    let mut list: Vec<Session> = Session::filter_by_user_id(id)
        .exec(db)
        .await?
        .into_iter()
        .filter(|session| session.expires_at.is_none_or(|expires| expires > now))
        .collect();
    list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.created_at.cmp(&a.created_at)));
    Ok(serde_json::to_value(list.iter().map(|session| SessionResponse::new(session, None)).collect::<Vec<_>>())?)
}

/// `AssetService.getStatistics`: locked assets need an unlocked session.
pub async fn own_statistics(db: &mut toasty::Db, auth: &AuthContext, dto: AssetStats) -> ApiResult<Value> {
    if dto.visibility.as_deref() == Some("locked") && !auth.session.as_ref().is_some_and(|s| s.has_elevated_permission)
    {
        return Err(ApiError::unauthorized("Elevated permission is required"));
    }
    statistics(db, auth.user.id, dto).await
}

/// `getStatistics` and `mapStats`: images, videos and everything, archived and timeline by default.
pub async fn statistics(db: &mut toasty::Db, owner: Uuid, dto: AssetStats) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let owner = sql.param(owner);
    let mut wheres = vec![format!(r#""ownerId" = {owner}::uuid"#)];
    match &dto.visibility {
        None => wheres.push(r#""asset"."visibility" in ('archive', 'timeline')"#.into()),
        Some(visibility) => {
            wheres.push(format!(r#""asset"."visibility" = {}::asset_visibility_enum"#, sql.param(visibility)))
        }
    }
    if let Some(favorite) = dto.is_favorite {
        wheres.push(format!(r#""isFavorite" = {favorite}"#));
    }
    if dto.is_trashed == Some(true) {
        wheres.push(r#""asset"."status" != 'deleted'"#.into());
    }
    wheres.push(format!(r#""deletedAt" {} null"#, if dto.is_trashed == Some(true) { "is not" } else { "is" }));
    sql.push(&format!(
        r#"select json_build_object(
            'images', count(*) filter (where "type" = 'IMAGE'),
            'videos', count(*) filter (where "type" = 'VIDEO'),
            'total', count(*))::text
          from "asset" where {}"#,
        wheres.join(" and ")
    ));
    let text = sql.text(db).await?.unwrap_or_default();
    Ok(serde_json::from_str(&text)?)
}

/// `updateMe`: the caller's email, name, colour and, deprecated, password.
pub async fn update_me(db: &mut toasty::Db, auth: &AuthContext, dto: UpdateMe) -> ApiResult<Value> {
    let id = auth.user.id;
    if let Some(email) = dto.email.as_deref().filter(|e| !e.is_empty())
        && email_taken_by_other(db, email, id).await?
    {
        return Err(ApiError::bad_request("Email is not available"));
    }
    let mut sql = Sql::default();
    let mut sets = Vec::new();
    if let Some(email) = dto.email {
        sets.push(format!(r#""email" = {}"#, sql.param(email)));
    }
    if let Some(name) = dto.name {
        sets.push(format!(r#""name" = {}"#, sql.param(name)));
    }
    match dto.avatar_color {
        Some(Some(color)) => sets.push(format!(r#""avatarColor" = {}"#, sql.param(color))),
        Some(None) => sets.push(r#""avatarColor" = null"#.into()),
        None => {}
    }
    if let Some(password) = dto.password.filter(|p| !p.is_empty()) {
        let hashed = crypto::hash_secret(&password).map_err(ApiError::internal)?;
        sets.push(format!(r#""password" = {}"#, sql.param(hashed)));
        sets.push(r#""shouldChangePassword" = false"#.into());
    }
    let id_param = sql.param(id);
    if sets.is_empty() {
        // kysely refuses an update without values, gallery answers with its error.
        return Err(ApiError::internal("update without values"));
    }
    sql.push(&format!(
        r#"update "user" set {} where "user"."id" = {id_param}::uuid and "user"."deletedAt" is null returning "id""#,
        sets.join(", ")
    ));
    sql.uuids_column(db).await?;
    admin_json(db, id).await
}
