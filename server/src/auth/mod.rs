pub mod cookies;
pub mod crypto;
pub mod oauth;
pub mod permissions;
pub mod user_agent;

use std::{collections::HashMap, marker::PhantomData};

use axum::{
    extract::FromRequestParts,
    http::{HeaderMap, request::Parts},
};
use axum_extra::extract::CookieJar;
use jiff::{SignedDuration, Timestamp};
use uuid::Uuid;

use crate::{
    db::{ApiKey, Session, User},
    error::{ApiError, ApiResult},
    state::AppState,
};

pub use user_agent::DeviceDetails;

pub mod header {
    pub const API_KEY: &str = "x-api-key";
    pub const USER_TOKEN: &str = "x-immich-user-token";
    pub const SESSION_TOKEN: &str = "x-immich-session-token";
    pub const SHARED_LINK_KEY: &str = "x-immich-share-key";
    pub const SHARED_LINK_SLUG: &str = "x-immich-share-slug";
}

pub mod query {
    pub const SHARED_LINK_KEY: &str = "key";
    pub const SHARED_LINK_SLUG: &str = "slug";
    pub const API_KEY: &str = "apiKey";
    pub const SESSION_KEY: &str = "sessionKey";
}

#[derive(Debug, Clone)]
pub struct AuthSession {
    pub id: Uuid,
    pub has_elevated_permission: bool,
}

#[derive(Debug, Clone)]
pub struct AuthApiKey {
    pub id: Uuid,
    pub permissions: Vec<String>,
}

/// a shared link used as credentials, gallery's `AuthSharedLink`.
#[derive(Debug, Clone)]
pub struct AuthSharedLink {
    pub id: Uuid,
    pub space_id: Option<Uuid>,
    pub show_exif: bool,
    pub allow_upload: bool,
    pub allow_download: bool,
    pub has_password: bool,
}

/// the authenticated principal of a request, for a shared link `user` is its creator.
#[derive(Debug, Clone)]
pub struct AuthContext {
    pub user: User,
    pub session: Option<AuthSession>,
    pub api_key: Option<AuthApiKey>,
    pub shared_link: Option<AuthSharedLink>,
}

impl AuthContext {
    /// whether the caller may see metadata, only shared links can hide it.
    pub fn shows_metadata(&self) -> bool {
        self.shared_link.as_ref().is_none_or(|link| link.show_exif)
    }
}

pub fn is_granted(requested: &[impl AsRef<str>], current: &[String]) -> bool {
    current.iter().any(|p| p == "all") || requested.iter().all(|r| current.iter().any(|p| p == r.as_ref()))
}

/// what a route requires from the caller, checked by the [`Auth`] extractor.
pub trait Requirement: Send + Sync + 'static {
    /// api keys must hold this permission, `None` means any api key is accepted.
    const PERMISSION: Option<&'static str>;
    const ADMIN: bool = false;
    /// whether a shared link may authenticate the route.
    const SHARED_LINK: bool = false;
}

/// `R` on a route that also accepts shared links, `@Authenticated({ sharedLink: true })`.
pub struct Shared<R>(PhantomData<R>);

impl<R: Requirement> Requirement for Shared<R> {
    const PERMISSION: Option<&'static str> = R::PERMISSION;
    const ADMIN: bool = R::ADMIN;
    const SHARED_LINK: bool = true;
}

macro_rules! requirements {
  ($($name:ident => $permission:expr $(, admin = $admin:expr)?;)*) => {
    $(
      pub struct $name;
      impl Requirement for $name {
        const PERMISSION: Option<&'static str> = $permission;
        $(const ADMIN: bool = $admin;)?
      }
    )*
  };
}

/// requirement markers used by routes, named after the permission they check.
pub mod perm {
    use super::Requirement;

    requirements! {
      All => Some("all");
      Any => None;
      // `@Authenticated({ admin: true })` without a permission, api keys need `all`.
      AdminAll => Some("all"), admin = true;
      AuthChangePassword => Some("auth.changePassword");
      PinCodeCreate => Some("pinCode.create");
      PinCodeUpdate => Some("pinCode.update");
      PinCodeDelete => Some("pinCode.delete");
      SessionCreate => Some("session.create");
      SessionRead => Some("session.read");
      SessionUpdate => Some("session.update");
      SessionDelete => Some("session.delete");
      SessionLock => Some("session.lock");
      ApiKeyCreate => Some("apiKey.create");
      ApiKeyRead => Some("apiKey.read");
      ApiKeyUpdate => Some("apiKey.update");
      ApiKeyDelete => Some("apiKey.delete");
      ApiKeyRotate => Some("apiKey.rotate");
      UserRead => Some("user.read");
      UserProfileImageRead => Some("userProfileImage.read");
      UserProfileImageUpdate => Some("userProfileImage.update");
      UserProfileImageDelete => Some("userProfileImage.delete");
      AssetUpload => Some("asset.upload");
      ServerAbout => Some("server.about");
      ServerStorage => Some("server.storage");
      ServerVersionCheck => Some("server.versionCheck");
      ServerStatistics => Some("server.statistics"), admin = true;
      AssetRead => Some("asset.read");
      AssetStatistics => Some("asset.statistics");
      AlbumRead => Some("album.read");
      AlbumCreate => Some("album.create");
      AlbumStatistics => Some("album.statistics");
      AlbumUpdate => Some("album.update");
      AlbumDelete => Some("album.delete");
      AlbumAssetCreate => Some("albumAsset.create");
      AlbumAssetDelete => Some("albumAsset.delete");
      AlbumUserCreate => Some("albumUser.create");
      AlbumUserUpdate => Some("albumUser.update");
      AlbumUserDelete => Some("albumUser.delete");
      ActivityRead => Some("activity.read");
      ActivityCreate => Some("activity.create");
      ActivityStatistics => Some("activity.statistics");
      ActivityDelete => Some("activity.delete");
      AssetView => Some("asset.view");
      AssetDownload => Some("asset.download");
      AssetUpdate => Some("asset.update");
      AssetDelete => Some("asset.delete");
      StackRead => Some("stack.read");
      MapRead => Some("map.read");
      DuplicateRead => Some("duplicate.read");
      AssetCopy => Some("asset.copy");
      AssetEditGet => Some("asset.edit.get");
      AssetEditCreate => Some("asset.edit.create");
      AssetEditDelete => Some("asset.edit.delete");
      // `runAssetJobs` asks for `job.create` from any user, unlike the admin queue routes.
      AssetJobCreate => Some("job.create");
      AssetFileRead => Some("assetFile.read");
      AssetFileDelete => Some("assetFile.delete");
      AssetFileDownload => Some("assetFile.download");
      DuplicateDelete => Some("duplicate.delete");
      MapSearch => Some("map.search");
      StackCreate => Some("stack.create");
      StackUpdate => Some("stack.update");
      StackDelete => Some("stack.delete");
      PersonRead => Some("person.read");
      PersonCreate => Some("person.create");
      PersonUpdate => Some("person.update");
      PersonDelete => Some("person.delete");
      PersonMerge => Some("person.merge");
      PersonReassign => Some("person.reassign");
      PersonStatistics => Some("person.statistics");
      FaceCreate => Some("face.create");
      FaceRead => Some("face.read");
      FaceUpdate => Some("face.update");
      FaceDelete => Some("face.delete");
      SharedLinkRead => Some("sharedLink.read");
      SharedLinkCreate => Some("sharedLink.create");
      SharedLinkUpdate => Some("sharedLink.update");
      SharedLinkDelete => Some("sharedLink.delete");
      UserUpdate => Some("user.update");
      UserPreferenceRead => Some("userPreference.read");
      UserPreferenceUpdate => Some("userPreference.update");
      AdminUserCreate => Some("adminUser.create"), admin = true;
      AdminUserRead => Some("adminUser.read"), admin = true;
      AdminUserUpdate => Some("adminUser.update"), admin = true;
      AdminUserDelete => Some("adminUser.delete"), admin = true;
      AdminSessionRead => Some("adminSession.read"), admin = true;
      Maintenance => Some("maintenance"), admin = true;
      SystemConfigRead => Some("systemConfig.read"), admin = true;
      SystemConfigUpdate => Some("systemConfig.update"), admin = true;
      AdminConfigRead => Some("adminConfig.read"), admin = true;
      AdminConfigUpdate => Some("adminConfig.update"), admin = true;
      UserConfigRead => Some("userConfig.read");
      SyncStream => Some("sync.stream");
      SystemMetadataRead => Some("systemMetadata.read"), admin = true;
      SystemMetadataUpdate => Some("systemMetadata.update"), admin = true;
      UserOnboardingRead => Some("userOnboarding.read");
      UserOnboardingUpdate => Some("userOnboarding.update");
      UserOnboardingDelete => Some("userOnboarding.delete");
      SyncCheckpointRead => Some("syncCheckpoint.read");
      SyncCheckpointUpdate => Some("syncCheckpoint.update");
      SyncCheckpointDelete => Some("syncCheckpoint.delete");
      AdminAuthUnlinkAll => Some("adminAuth.unlinkAll"), admin = true;
      JobRead => Some("job.read"), admin = true;
      JobCreate => Some("job.create"), admin = true;
      QueueRead => Some("queue.read"), admin = true;
      QueueUpdate => Some("queue.update"), admin = true;
      QueueJobRead => Some("queueJob.read"), admin = true;
      QueueJobDelete => Some("queueJob.delete"), admin = true;
      MemoryRead => Some("memory.read");
      MemoryCreate => Some("memory.create");
      MemoryStatistics => Some("memory.statistics");
      MemoryUpdate => Some("memory.update");
      MemoryDelete => Some("memory.delete");
      NotificationRead => Some("notification.read");
      NotificationUpdate => Some("notification.update");
      NotificationDelete => Some("notification.delete");
      MemoryAssetCreate => Some("memoryAsset.create");
      MemoryAssetDelete => Some("memoryAsset.delete");
    }
}

/// extractor for authenticated routes, `R` names the requirement to enforce.
pub struct Auth<R: Requirement = perm::All>(pub AuthContext, PhantomData<R>);

impl<R: Requirement> std::ops::Deref for Auth<R> {
    type Target = AuthContext;

    fn deref(&self) -> &AuthContext {
        &self.0
    }
}

impl<R: Requirement> FromRequestParts<AppState> for Auth<R> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let auth = authenticate(parts, state).await.map_err(ApiError::outside_route)?;

        if R::ADMIN && !auth.user.is_admin {
            tracing::warn!("denied access to admin only route: {}", parts.uri.path());
            return Err(ApiError::forbidden("Forbidden"));
        }

        if auth.shared_link.is_some() && !R::SHARED_LINK {
            tracing::warn!("denied access to non-shared route: {}", parts.uri.path());
            return Err(ApiError::forbidden("Forbidden"));
        }

        if let (Some(api_key), Some(permission)) = (&auth.api_key, R::PERMISSION) {
            if !is_granted(&[permission], &api_key.permissions) {
                return Err(ApiError::forbidden(format!("Missing required permission: {permission}")));
            }
        }

        Ok(Self(auth, PhantomData))
    }
}

/// request metadata recorded when a session is created.
pub struct LoginDetails {
    pub is_secure: bool,
    pub client_ip: String,
    pub device: DeviceDetails,
}

impl<S: Send + Sync> FromRequestParts<S> for LoginDetails {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let header = |name: &str| parts.headers.get(name).and_then(|v| v.to_str().ok());

        Ok(Self {
            is_secure: header("x-forwarded-proto").is_some_and(|proto| proto.eq_ignore_ascii_case("https")),
            client_ip: header("x-forwarded-for")
                .and_then(|ips| ips.split(',').next())
                .map(|ip| ip.trim().to_string())
                .unwrap_or_default(),
            device: user_agent::device_details(&parts.headers),
        })
    }
}

fn query_params(parts: &Parts) -> HashMap<String, String> {
    parts.uri.query().map(|q| url::form_urlencoded::parse(q.as_bytes()).into_owned().collect()).unwrap_or_default()
}

fn header_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok()).filter(|v| !v.is_empty())
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = header_value(headers, "authorization")?;
    let (kind, token) = value.split_once(' ')?;
    kind.eq_ignore_ascii_case("bearer").then_some(token)
}

async fn authenticate(parts: &Parts, state: &AppState) -> ApiResult<AuthContext> {
    authenticate_with(&parts.headers, &query_params(parts), state).await
}

/// gallery's socket handshake, `authenticate` with the headers only and the default `all`
/// permission, on a route that is neither admin only nor open to shared links.
pub async fn authenticate_socket(headers: &HeaderMap, state: &AppState) -> ApiResult<AuthContext> {
    let auth = authenticate_with(headers, &HashMap::new(), state).await?;
    if auth.shared_link.is_some() {
        tracing::warn!("denied access to non-shared route: /api/socket.io");
        return Err(ApiError::forbidden("Forbidden"));
    }
    if let Some(api_key) = &auth.api_key {
        if !is_granted(&["all"], &api_key.permissions) {
            return Err(ApiError::forbidden("Missing required permission: all"));
        }
    }
    Ok(auth)
}

async fn authenticate_with(
    headers: &HeaderMap,
    query: &HashMap<String, String>,
    state: &AppState,
) -> ApiResult<AuthContext> {
    let query_value = |key: &str| query.get(key).map(String::as_str).filter(|v| !v.is_empty());
    let cookies = CookieJar::from_headers(headers);

    if let Some(key) = header_value(headers, header::SHARED_LINK_KEY).or_else(|| query_value(query::SHARED_LINK_KEY)) {
        return shared_link(state, SharedLinkLookup::Key(decode_share_key(key)), "Invalid share key").await;
    }

    if let Some(slug) = header_value(headers, header::SHARED_LINK_SLUG).or_else(|| query_value(query::SHARED_LINK_SLUG))
    {
        return shared_link(state, SharedLinkLookup::Slug(slug.to_string()), "Invalid share slug").await;
    }

    let session_token = header_value(headers, header::USER_TOKEN)
        .or_else(|| header_value(headers, header::SESSION_TOKEN))
        .or_else(|| query_value(query::SESSION_KEY))
        .or_else(|| bearer_token(headers))
        .map(str::to_string)
        .or_else(|| cookies.get(cookies::ACCESS_TOKEN).map(|c| c.value().to_string()))
        .filter(|t| !t.is_empty());

    if let Some(token) = session_token {
        return validate_session(state, &token, headers).await;
    }

    let api_key = header_value(headers, header::API_KEY).or_else(|| query_value(query::API_KEY));
    if let Some(key) = api_key {
        return validate_api_key(state, key).await;
    }

    Err(ApiError::unauthorized("Authentication required"))
}

/// `validateSharedLinkKey` or `validateSharedLinkSlug` outside of the api, for the web pages of links.
pub async fn shared_link_auth(state: &AppState, key: Option<&str>, slug: Option<&str>) -> ApiResult<AuthContext> {
    match (key, slug) {
        (Some(key), _) => shared_link(state, SharedLinkLookup::Key(decode_share_key(key)), "Invalid share key").await,
        (None, Some(slug)) => shared_link(state, SharedLinkLookup::Slug(slug.to_string()), "Invalid share slug").await,
        _ => Err(ApiError::unauthorized("Authentication required")),
    }
}

enum SharedLinkLookup {
    Key(Vec<u8>),
    Slug(String),
}

/// share keys are 100 hex characters or base64url, decoded as leniently as node does.
fn decode_share_key(key: &str) -> Vec<u8> {
    if key.len() == 100 {
        return key
            .as_bytes()
            .chunks(2)
            .map_while(|pair| std::str::from_utf8(pair).ok().and_then(|p| u8::from_str_radix(p, 16).ok()))
            .collect();
    }

    let mut bytes = Vec::new();
    let (mut buffer, mut bits) = (0u32, 0u32);
    for c in key.chars().take_while(|c| *c != '=') {
        let value = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '+' | '-' => 62,
            '/' | '_' => 63,
            _ => continue,
        };
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    bytes
}

/// `getByKey` and `getBySlug`, then `isValidSharedLink`.
async fn shared_link(state: &AppState, lookup: SharedLinkLookup, invalid: &str) -> ApiResult<AuthContext> {
    use toasty::stmt::Value;

    let mut db = state.db();
    let filter = match &lookup {
        SharedLinkLookup::Key(_) => "s.key = $1",
        SharedLinkLookup::Slug(_) => "s.slug = $1",
    };
    let sql = format!(
        r#"select s.id, s."userId", s."albumId", s."spaceId", s."expiresAt" is null or s."expiresAt" > now(),
          s."showExif", s."allowUpload", s."allowDownload", s.password is not null
        from shared_link s left join album a on a.id = s."albumId"
        where a."deletedAt" is null and (s.type = 'INDIVIDUAL' or a.id is not null) and {filter} limit 1"#
    );
    let query = toasty::sql::query(sql);
    let query = match lookup {
        SharedLinkLookup::Key(key) => query.bind(key),
        SharedLinkLookup::Slug(slug) => query.bind(slug),
    };

    let Some(Value::Record(row)) = query.exec(&mut db).await?.into_iter().next() else {
        return Err(ApiError::unauthorized(invalid));
    };
    let uuid = |value: &Value| match value {
        Value::Uuid(id) => Some(*id),
        _ => None,
    };
    let flag = |value: &Value| matches!(value, Value::Bool(true));
    let (Some(id), Some(user_id)) = (uuid(&row[0]), uuid(&row[1])) else {
        return Err(ApiError::unauthorized(invalid));
    };
    let link = AuthSharedLink {
        id,
        space_id: uuid(&row[3]),
        show_exif: flag(&row[5]),
        allow_upload: flag(&row[6]),
        allow_download: flag(&row[7]),
        has_password: flag(&row[8]),
    };

    let user = User::filter_by_id(user_id).first().exec(&mut db).await?;
    match user {
        Some(user) if flag(&row[4]) => Ok(AuthContext { user, session: None, api_key: None, shared_link: Some(link) }),
        _ => Err(ApiError::unauthorized(invalid)),
    }
}

async fn active_user(db: &mut toasty::Db, id: Uuid) -> ApiResult<Option<User>> {
    Ok(User::filter_by_id(id).first().exec(db).await?.filter(|user| user.deleted_at.is_none()))
}

async fn validate_session(state: &AppState, token: &str, headers: &HeaderMap) -> ApiResult<AuthContext> {
    let mut db = state.db.clone();
    let now = Timestamp::now();

    let session = Session::filter_by_token(crypto::sha256(token))
        .exec(&mut db)
        .await?
        .into_iter()
        .find(|session| session.expires_at.is_none_or(|expires_at| expires_at > now));

    let Some(mut session) = session else {
        return Err(ApiError::unauthorized("Invalid user token"));
    };

    let Some(user) = active_user(&mut db, session.user_id).await? else {
        return Err(ApiError::unauthorized("Invalid user token"));
    };

    let device = user_agent::device_details(headers);
    let stale = now.duration_since(session.updated_at) > SignedDuration::from_hours(1);
    if stale || device.app_version != session.app_version {
        // the database trigger refreshes `updatedAt` on every update.
        toasty::update!(session {
            app_version: device.app_version,
            device_os: device.device_os,
            device_type: device.device_type,
        })
        .exec(&mut db)
        .await?;
    }

    let mut has_elevated_permission = false;
    if let Some(pin_expires_at) = session.pin_expires_at {
        has_elevated_permission = pin_expires_at > now;

        let extended = now + SignedDuration::from_mins(5);
        if has_elevated_permission && extended > pin_expires_at {
            toasty::update!(session { pin_expires_at: Some(extended) }).exec(&mut db).await?;
        }
    }

    Ok(AuthContext {
        user,
        session: Some(AuthSession { id: session.id, has_elevated_permission }),
        api_key: None,
        shared_link: None,
    })
}

async fn validate_api_key(state: &AppState, key: &str) -> ApiResult<AuthContext> {
    let mut db = state.db.clone();

    let api_key = ApiKey::filter_by_key(crypto::sha256(key)).first().exec(&mut db).await?;
    let Some(api_key) = api_key else {
        return Err(ApiError::unauthorized("Invalid API key"));
    };

    let Some(user) = active_user(&mut db, api_key.user_id).await? else {
        return Err(ApiError::unauthorized("Invalid API key"));
    };

    Ok(AuthContext {
        user,
        session: None,
        api_key: Some(AuthApiKey { id: api_key.id, permissions: api_key.permissions }),
        shared_link: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants_permissions() {
        assert!(is_granted(&["asset.read"], &["all".to_string()]));
        assert!(is_granted(&["asset.read"], &["asset.read".to_string(), "asset.update".to_string()]));
        assert!(!is_granted(&["asset.read", "asset.delete"], &["asset.read".to_string()]));
    }
}
