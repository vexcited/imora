use axum::{
    Json, Router,
    extract::{OriginalUri, State},
    http::{HeaderMap, Method, StatusCode},
    response::Response,
    routing::{get, post},
};
use axum_extra::extract::CookieJar;
use serde::Serialize;
use serde_json::Value;
use std::fmt::Write;

use imora_assets::profile_image;
use imora_core::{
    auth::{
        Auth, LoginDetails,
        cookies::{self, SetCookies},
        oauth::{OAuthError, Profile},
    },
    db::{Session, User},
    dto::{LoginResponse, UserAdminResponse},
    error::{ApiError, ApiResult, ok},
    http::{Body, Dto, Validator},
    socket,
    state::AppState,
    system_config::{OAuthConfig, SystemConfig},
    users::{self, NewSession, NewUser},
};

const MOBILE_REDIRECT: &str = "app.imora:///oauth-callback";
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/mobile-redirect", get(mobile_redirect))
        .route("/authorize", post(authorize))
        .route("/callback", post(callback))
        .route("/link", post(link))
        .route("/unlink", post(unlink))
        .route("/backchannel-logout", post(backchannel_logout))
}

async fn oauth_config(db: &mut imora_core::db::Db) -> ApiResult<OAuthConfig> {
    let config = SystemConfig::load(db).await?;
    if !config.oauth.enabled {
        return Err(ApiError::bad_request("OAuth is not enabled"));
    }
    Ok(config.oauth)
}

/// `encodeurl`: percent-encodes characters that are not valid in a url, keeping
/// existing escapes.
pub fn encode_url(url: &str) -> String {
    let bytes = url.as_bytes();
    let mut output = String::with_capacity(url.len());
    for (index, c) in url.char_indices() {
        let allowed = matches!(c as u32, 0x21 | 0x23..=0x3b | 0x3d | 0x3f..=0x5f | 0x61..=0x7a | 0x7c | 0x7e);
        let escape = c == '%'
            && bytes.get(index + 1).is_some_and(u8::is_ascii_hexdigit)
            && bytes.get(index + 2).is_some_and(u8::is_ascii_hexdigit);
        if (allowed && c != '%') || escape {
            output.push(c);
        } else {
            let mut buffer = [0u8; 4];
            for byte in c.encode_utf8(&mut buffer).bytes() {
                let _ = write!(output, "%{byte:02X}");
            }
        }
    }
    output
}

/// `url.split('?', 2)[1]`: only the text between the first and second `?` is kept.
async fn mobile_redirect(OriginalUri(uri): OriginalUri, method: Method, headers: HeaderMap) -> Response {
    let query = uri.to_string().split('?').nth(1).unwrap_or_default().to_string();
    let location = format!("{MOBILE_REDIRECT}?{query}");
    super::assets::express_redirect(axum::http::StatusCode::TEMPORARY_REDIRECT, &headers, &method, &location)
}

/// discovery failures are http errors in gallery, everything else is unexpected.
fn oauth_error(error: OAuthError) -> ApiError {
    match error {
        OAuthError::Discovery(error) => {
            tracing::error!("error in oauth discovery: {error}");
            ApiError::server_error(format!("Error in OAuth discovery: {error}"))
        }
        error => ApiError::internal(format_args!("oauth login failed: {error}")),
    }
}

/// swaps a custom scheme `.../oauth-callback` uri for the configured mobile
/// redirect, for providers that only accept https redirects.
fn resolve_redirect_uri(config: &OAuthConfig, url: &str) -> String {
    if !config.mobile_override_enabled || config.mobile_redirect_uri.is_empty() {
        return url.to_string();
    }

    let Some((scheme, rest)) = url.split_once(':') else {
        return url.to_string();
    };

    let is_custom_scheme = !scheme.eq_ignore_ascii_case("http")
        && !scheme.eq_ignore_ascii_case("https")
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'));

    let path = rest.trim_start_matches('/');
    let slashes = rest.len() - path.len();
    let Some(tail) = path.strip_prefix("oauth-callback") else {
        return url.to_string();
    };

    if is_custom_scheme && (1..=3).contains(&slashes) && (tail.is_empty() || tail.starts_with(['?', '#'])) {
        format!("{}{tail}", config.mobile_redirect_uri)
    } else {
        url.to_string()
    }
}

struct AuthorizeRequest {
    redirect_uri: String,
    state: Option<String>,
    code_challenge: Option<String>,
}

impl Dto for AuthorizeRequest {
    fn validate(v: &mut Validator) -> Self {
        Self {
            redirect_uri: v.string("redirectUri"),
            state: v.optional_string("state"),
            code_challenge: v.optional_string("codeChallenge"),
        }
    }
}

#[derive(Serialize)]
struct AuthorizeResponse {
    url: String,
}

async fn authorize(
    State(state): State<AppState>,
    details: LoginDetails,
    Body(body): Body<AuthorizeRequest>,
) -> ApiResult<(StatusCode, SetCookies, Json<AuthorizeResponse>)> {
    let mut db = state.db();
    let config = oauth_config(&mut db).await?;
    let redirect_uri = resolve_redirect_uri(&config, &body.redirect_uri);

    let client_state = body.state.as_deref().is_some_and(|s| !s.is_empty());
    let authorization =
        state.oauth.authorize(&config, &redirect_uri, body.state, body.code_challenge).await.map_err(oauth_error)?;

    // only what the server generated goes in a cookie, a client provided challenge leaves no verifier.
    let mut cookies = SetCookies::default();
    if !client_state {
        cookies = cookies.set(cookies::OAUTH_STATE, Some(&authorization.state), details.is_secure);
    }
    if let Some(verifier) = authorization.code_verifier.as_deref() {
        cookies = cookies.set(cookies::OAUTH_CODE_VERIFIER, Some(verifier), details.is_secure);
    }

    Ok((StatusCode::CREATED, cookies, Json(AuthorizeResponse { url: authorization.url })))
}

struct CallbackRequest {
    url: String,
    state: Option<String>,
    code_verifier: Option<String>,
}

impl Dto for CallbackRequest {
    fn validate(v: &mut Validator) -> Self {
        Self {
            url: v.string_min("url", 1),
            state: v.optional_string("state"),
            code_verifier: v.optional_string("codeVerifier"),
        }
    }
}

/// runs the code exchange shared by login and account linking.
async fn exchange(
    state: &AppState,
    config: &OAuthConfig,
    jar: &CookieJar,
    body: &CallbackRequest,
    for_login: bool,
) -> ApiResult<Profile> {
    let cookie = |name| jar.get(name).map(|c| c.value().to_string());

    let expected_state = body.state.clone().or_else(|| cookie(cookies::OAUTH_STATE)).unwrap_or_default();
    if expected_state.is_empty() {
        return Err(ApiError::bad_request("OAuth state is missing"));
    }

    let code_verifier = body.code_verifier.clone().or_else(|| cookie(cookies::OAUTH_CODE_VERIFIER)).unwrap_or_default();
    if code_verifier.is_empty() {
        return Err(ApiError::bad_request("OAuth code verifier is missing"));
    }

    // gallery only swaps mobile redirects when logging in, not when linking.
    let url = if for_login { resolve_redirect_uri(config, &body.url) } else { body.url.clone() };
    state.oauth.callback(config, &url, &expected_state, &code_verifier).await.map_err(oauth_error)
}

fn role_claim(profile: &Profile, claim: &str) -> Option<bool> {
    let has_role = |role: &str| match profile.claim(claim) {
        Some(Value::Array(roles)) => roles.iter().any(|r| r.as_str() == Some(role)),
        Some(Value::String(value)) => value == role,
        _ => false,
    };

    if has_role("admin") {
        Some(true)
    } else if has_role("user") {
        Some(false)
    } else {
        None
    }
}

fn display_name(profile: &Profile, email: &str) -> String {
    let non_empty = |key| profile.claim_str(key).filter(|v| !v.is_empty());
    let full_name = format!(
        "{} {}",
        profile.claim_str("given_name").unwrap_or_default(),
        profile.claim_str("family_name").unwrap_or_default()
    );

    non_empty("name")
        .map(str::to_string)
        .or_else(|| Some(full_name.trim().to_string()).filter(|n| !n.is_empty()))
        .or_else(|| non_empty("preferred_username").map(str::to_string))
        .unwrap_or_else(|| email.to_string())
}

/// the storage label and quota claims, `parseOAuthClaims`. a registration falls back on the
/// defaults, a login only syncs what the provider sent: an absent field stays as it is.
#[derive(Default)]
struct Claims {
    storage_label: Option<Option<String>>,
    quota_size_in_bytes: Option<Option<i64>>,
}

/// `Number(value)` on a json claim.
fn js_number(value: &Value) -> f64 {
    match value {
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::Object(_) => f64::NAN,
        value => imora_js::parse_number(&imora_js::to_string(value)),
    }
}

fn parse_claims(profile: &Profile, config: &OAuthConfig, use_defaults: bool) -> Claims {
    let mut claims = Claims::default();
    let label = profile.claim_str(&config.storage_label_claim);
    if use_defaults {
        claims.storage_label = Some(label.filter(|l| !l.is_empty()).map(str::to_string));
    } else if config.storage_label_claim != "preferred_username"
        && let Some(label) = label
    {
        // the default claim is only read on registration, syncing it on login is opt in.
        claims.storage_label = Some(Some(users::sanitize_storage_label(label)).filter(|l| !l.is_empty()));
    }

    let quota = profile
        .claim(&config.storage_quota_claim)
        .map(js_number)
        .filter(|q| q.is_finite() && (*q == -1.0 || *q >= 0.0));
    let gib = |q: f64| if q == -1.0 { None } else { Some((q * GIB) as i64) };
    if let Some(quota) = quota {
        claims.quota_size_in_bytes = Some(gib(quota));
    } else if use_defaults {
        claims.quota_size_in_bytes = Some(config.default_storage_quota.and_then(gib));
    }
    claims
}

/// `syncOAuthClaims`: the storage label, unless another user has it, and the quota of an existing
/// user follow the provider on every login.
async fn sync_claims(
    db: &mut imora_core::db::Db,
    user: User,
    profile: &Profile,
    config: &OAuthConfig,
) -> ApiResult<User> {
    let claims = parse_claims(profile, config, false);
    let mut label = None;
    if let Some(Some(claimed)) = claims.storage_label
        && user.storage_label.as_deref() != Some(claimed.as_str())
    {
        match users::find_by_storage_label(db, &claimed).await? {
            Some(other) if other != user.id => {
                tracing::warn!("Unable to sync OAuth storage label for user {}: label already in use", user.id);
            }
            _ => label = Some(claimed),
        }
    }
    let quota = claims.quota_size_in_bytes.filter(|quota| *quota != user.quota_size_in_bytes);
    if label.is_none() && quota.is_none() {
        return Ok(user);
    }
    if quota.is_some_and(|quota| quota.is_some_and(|q| q != 0)) {
        imora_admin::admin_users::sync_usage(db, user.id).await?;
    }
    Ok(User::set_oauth_claims(db, user.id, label.as_deref(), quota).await?)
}

async fn callback(
    State(state): State<AppState>,
    details: LoginDetails,
    jar: CookieJar,
    Body(body): Body<CallbackRequest>,
) -> ApiResult<(StatusCode, SetCookies, Json<LoginResponse>)> {
    let mut db = state.db();
    let config = oauth_config(&mut db).await?;
    let profile = exchange(&state, &config, &jar, &body, true).await?;

    let sub = profile.sub().to_string();
    let email = profile.claim_str("email").map(users::normalize_email).filter(|e| !e.is_empty());
    tracing::debug!("logging in with oauth: {sub}");

    let mut user = users::find_by_oauth_id(&mut db, &sub).await?;

    if let (None, Some(email)) = (&user, &email)
        && let Some(existing) = users::find_by_email(&mut db, email).await?
    {
        if !existing.oauth_id.is_empty() {
            tracing::debug!("oauth login conflict: email already linked to a different account");
            return Err(ApiError::bad_request("OAuth authentication failed"));
        }
        user = Some(User::set_oauth_id(&mut db, existing.id, &sub).await?);
    }

    let is_admin = role_claim(&profile, &config.role_claim);
    if let (Some(existing), Some(is_admin)) = (&mut user, is_admin)
        && existing.is_admin != is_admin
    {
        *existing = User::set_admin(&mut db, existing.id, is_admin).await?;
    }

    let mut user = match user {
        Some(user) => sync_claims(&mut db, user, &profile, &config).await?,
        None => {
            if !config.auto_register {
                tracing::warn!("unable to register {sub}, the user does not exist and auto registering is disabled");
                return Err(ApiError::bad_request("OAuth authentication failed"));
            }

            let Some(email) = email else {
                return Err(ApiError::bad_request("OAuth profile does not have an email address"));
            };

            tracing::info!("registering new user: {sub}/{email}");
            let claims = parse_claims(&profile, &config, true);
            users::create(
                &mut db,
                NewUser {
                    name: display_name(&profile, &email),
                    storage_label: claims.storage_label.flatten(),
                    quota_size_in_bytes: claims.quota_size_in_bytes.flatten(),
                    email,
                    password: None,
                    is_admin: is_admin.unwrap_or(false),
                    oauth_id: sub,
                    avatar_color: None,
                    pin_code: None,
                    should_change_password: None,
                },
            )
            .await?
        }
    };

    if let Some(picture) = profile.claim_str("picture").filter(|_| user.profile_image_path.is_empty()) {
        if let Err(error) = profile_image::sync_from_url(&state, &mut user, picture).await {
            tracing::warn!("Unable to sync oauth profile picture: {error}");
        }
        // gallery answers with the user as it was loaded, before the picture was stored.
        user.profile_image_path = String::new();
    }

    let session = NewSession { device: &details.device, oauth_sid: profile.sid, oauth_bearer_token: profile.id_token };
    let response = users::login(&mut db, &user, session).await?;

    let cookies = SetCookies::default().clear(&[cookies::OAUTH_STATE, cookies::OAUTH_CODE_VERIFIER]).login(
        &response.access_token,
        cookies::AUTH_TYPE_OAUTH,
        details.is_secure,
    );

    Ok((StatusCode::CREATED, cookies, Json(response)))
}

async fn link(
    State(state): State<AppState>,
    auth: Auth,
    jar: CookieJar,
    Body(body): Body<CallbackRequest>,
) -> ApiResult<Json<UserAdminResponse>> {
    let mut db = state.db();
    // unlike login, linking does not check that oauth is enabled.
    let config = SystemConfig::load(&mut db).await?.oauth;
    let profile = exchange(&state, &config, &jar, &body, false).await?;
    let sub = profile.sub().to_string();

    if let Some(duplicate) = users::find_by_oauth_id(&mut db, &sub).await?
        && duplicate.id != auth.user.id
    {
        tracing::warn!("oauth link failed: sub is already linked to another user ({})", duplicate.email);
        return Err(ApiError::bad_request("This OAuth account has already been linked to another user."));
    }

    if let Some(session) = &auth.session
        && (profile.sid.is_some() || profile.id_token.is_some())
    {
        Session::set_oauth(&mut db, session.id, profile.sid.as_deref(), profile.id_token.as_deref()).await?;
    }

    let user = User::set_oauth_id(&mut db, auth.user.id, &sub).await?;

    let license = users::license(&mut db, user.id).await?;
    ok(UserAdminResponse::new(&user, license))
}

async fn unlink(State(state): State<AppState>, auth: Auth) -> ApiResult<Json<UserAdminResponse>> {
    let mut db = state.db();

    if let Some(session) = &auth.session {
        Session::set_oauth(&mut db, session.id, None, None).await?;
    }

    let user = User::set_oauth_id(&mut db, auth.user.id, "").await?;

    let license = users::license(&mut db, user.id).await?;
    ok(UserAdminResponse::new(&user, license))
}

struct BackchannelLogout {
    logout_token: String,
}

impl Dto for BackchannelLogout {
    fn validate(v: &mut Validator) -> Self {
        Self { logout_token: v.string("logout_token") }
    }
}

async fn backchannel_logout(
    State(state): State<AppState>,
    Body(body): Body<BackchannelLogout>,
) -> ApiResult<StatusCode> {
    let mut db = state.db();
    let config = SystemConfig::load(&mut db).await?;
    if !config.oauth.enabled {
        return Err(ApiError::bad_request("Received backchannel logout request but OAuth is not enabled"));
    }

    let claims = state.oauth.verify_logout_token(&config.oauth, &body.logout_token).await.map_err(|error| {
        tracing::error!("error in backchannel logout: {error}");
        ApiError::bad_request("Error backchannel logout: token validation failed")
    })?;

    let sessions = match (&claims.sid, &claims.sub) {
        (None, None) => {
            return Err(ApiError::bad_request("Invalid logout token: it must contain either a sub or a sid claim"));
        }
        (Some(sid), sub) => {
            let sessions = Session::by_oauth_sid(&mut db, sid).await?;
            match sub {
                // both claims must point at the same account.
                Some(sub) => {
                    let user_ids: Vec<_> =
                        users::find_by_oauth_id(&mut db, sub).await?.map(|u| u.id).into_iter().collect();
                    sessions.into_iter().filter(|s| user_ids.contains(&s.user_id)).collect()
                }
                None => sessions,
            }
        }
        (None, Some(sub)) => match users::find_by_oauth_id(&mut db, sub).await? {
            Some(user) => Session::by_user(&mut db, user.id).await?,
            None => Vec::new(),
        },
    };

    let mut deleted = Vec::new();
    for session in sessions {
        tracing::info!("backchannel logout deleted session {}", session.id);
        deleted.push(session.id);
        Session::delete(&mut db, session.id).await?;
    }
    for id in deleted {
        socket::events::session_delete(&state, id);
    }

    Ok(StatusCode::OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(mobile_redirect_uri: &str) -> OAuthConfig {
        let mut config = SystemConfig::from_overrides(None).unwrap().oauth;
        config.mobile_override_enabled = true;
        config.mobile_redirect_uri = mobile_redirect_uri.into();
        config
    }

    #[test]
    fn overrides_mobile_redirects() {
        let config = config("https://photos.example.com/api/oauth/mobile-redirect");
        assert_eq!(
            resolve_redirect_uri(&config, "app.imora:///oauth-callback?code=1&state=2"),
            "https://photos.example.com/api/oauth/mobile-redirect?code=1&state=2"
        );
        assert_eq!(
            resolve_redirect_uri(&config, "https://photos.example.com/auth/login"),
            "https://photos.example.com/auth/login"
        );
    }
}
