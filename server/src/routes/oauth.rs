use axum::{
    Form, Json, Router,
    extract::{OriginalUri, State},
    http::StatusCode,
    response::Redirect,
    routing::{get, post},
};
use axum_extra::extract::CookieJar;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    auth::{Auth, LoginDetails, cookies, oauth::Profile},
    db::{Session, User},
    dto::{LoginResponse, UserAdminResponse},
    error::{ApiError, ApiResult, Body, ok},
    state::AppState,
    system_config::{OAuthConfig, SystemConfig},
    users::{self, NewSession, NewUser},
};

const MOBILE_REDIRECT: &str = "app.immich:///oauth-callback";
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

async fn oauth_config(db: &mut toasty::Db) -> ApiResult<OAuthConfig> {
    let config = SystemConfig::load(db).await?;
    if !config.oauth.enabled {
        return Err(ApiError::bad_request("OAuth is not enabled"));
    }
    Ok(config.oauth)
}

async fn mobile_redirect(OriginalUri(uri): OriginalUri) -> Redirect {
    Redirect::temporary(&format!("{MOBILE_REDIRECT}?{}", uri.query().unwrap_or_default()))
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuthorizeRequest {
    redirect_uri: String,
    state: Option<String>,
    code_challenge: Option<String>,
}

#[derive(Serialize)]
struct AuthorizeResponse {
    url: String,
}

async fn authorize(
    State(state): State<AppState>,
    details: LoginDetails,
    jar: CookieJar,
    Body(body): Body<AuthorizeRequest>,
) -> ApiResult<(StatusCode, CookieJar, Json<AuthorizeResponse>)> {
    let mut db = state.db();
    let config = oauth_config(&mut db).await?;
    let redirect_uri = resolve_redirect_uri(&config, &body.redirect_uri);

    let authorization = state
        .oauth
        .authorize(&config, &redirect_uri, body.state, body.code_challenge)
        .await
        .map_err(|error| ApiError::internal(format_args!("error in oauth discovery: {error}")))?;

    let jar = cookies::set(jar, cookies::OAUTH_STATE, authorization.state, details.is_secure);
    let jar = match authorization.code_verifier {
        Some(verifier) => cookies::set(jar, cookies::OAUTH_CODE_VERIFIER, verifier, details.is_secure),
        None => jar,
    };

    Ok((StatusCode::CREATED, jar, Json(AuthorizeResponse { url: authorization.url })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CallbackRequest {
    url: String,
    state: Option<String>,
    code_verifier: Option<String>,
}

/// runs the code exchange shared by login and account linking.
async fn exchange(
    state: &AppState,
    config: &OAuthConfig,
    jar: &CookieJar,
    body: &CallbackRequest,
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

    let url = resolve_redirect_uri(config, &body.url);
    state.oauth.callback(config, &url, &expected_state, &code_verifier).await.map_err(|error| {
        tracing::error!("oauth login failed: {error}");
        ApiError::bad_request("OAuth login failed")
    })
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

fn storage_quota(profile: &Profile, config: &OAuthConfig) -> Option<i64> {
    let claimed = match profile.claim(&config.storage_quota_claim) {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        _ => None,
    };

    claimed.filter(|q| *q >= 0.0).or(config.default_storage_quota).map(|gib| (gib * GIB) as i64)
}

async fn callback(
    State(state): State<AppState>,
    details: LoginDetails,
    jar: CookieJar,
    Body(body): Body<CallbackRequest>,
) -> ApiResult<(StatusCode, CookieJar, Json<LoginResponse>)> {
    let mut db = state.db();
    let config = oauth_config(&mut db).await?;
    let profile = exchange(&state, &config, &jar, &body).await?;

    let sub = profile.sub().to_string();
    let email = profile.claim_str("email").map(users::normalize_email).filter(|e| !e.is_empty());
    tracing::debug!("logging in with oauth: {sub}");

    let mut user = users::find_by_oauth_id(&mut db, &sub).await?;

    if let (None, Some(email)) = (&user, &email) {
        if let Some(mut existing) = users::find_by_email(&mut db, email).await? {
            if !existing.oauth_id.is_empty() {
                tracing::debug!("oauth login conflict: email already linked to a different account");
                return Err(ApiError::bad_request("OAuth authentication failed"));
            }
            toasty::update!(existing { oauth_id: &sub }).exec(&mut db).await?;
            user = Some(existing);
        }
    }

    let is_admin = role_claim(&profile, &config.role_claim);
    if let (Some(existing), Some(is_admin)) = (&mut user, is_admin) {
        if existing.is_admin != is_admin {
            toasty::update!(existing { is_admin }).exec(&mut db).await?;
        }
    }

    let user = match user {
        Some(user) => user,
        None => {
            if !config.auto_register {
                tracing::warn!("unable to register {sub}, the user does not exist and auto registering is disabled");
                return Err(ApiError::bad_request("OAuth authentication failed"));
            }

            let Some(email) = email else {
                return Err(ApiError::bad_request("OAuth profile does not have an email address"));
            };

            tracing::info!("registering new user: {sub}/{email}");
            users::create(
                &mut db,
                NewUser {
                    name: display_name(&profile, &email),
                    storage_label: profile.claim_str(&config.storage_label_claim).map(str::to_string),
                    quota_size_in_bytes: storage_quota(&profile, &config),
                    email,
                    password: None,
                    is_admin: is_admin.unwrap_or(false),
                    oauth_id: sub,
                },
            )
            .await?
        }
    };

    // todo: sync the provider profile picture once profile images are supported.

    let session = NewSession { device: &details.device, oauth_sid: profile.sid, oauth_bearer_token: profile.id_token };
    let response = users::login(&mut db, &user, session).await?;

    let jar = cookies::clear(jar, &[cookies::OAUTH_STATE, cookies::OAUTH_CODE_VERIFIER]);
    let jar = cookies::login(jar, &response.access_token, cookies::AUTH_TYPE_OAUTH, details.is_secure);

    Ok((StatusCode::CREATED, jar, Json(response)))
}

async fn link(
    State(state): State<AppState>,
    auth: Auth,
    jar: CookieJar,
    Body(body): Body<CallbackRequest>,
) -> ApiResult<Json<UserAdminResponse>> {
    let mut db = state.db();
    let config = oauth_config(&mut db).await?;
    let profile = exchange(&state, &config, &jar, &body).await?;
    let sub = profile.sub().to_string();

    if let Some(duplicate) = users::find_by_oauth_id(&mut db, &sub).await? {
        if duplicate.id != auth.user.id {
            tracing::warn!("oauth link failed: sub is already linked to another user ({})", duplicate.email);
            return Err(ApiError::bad_request("This OAuth account has already been linked to another user."));
        }
    }

    if let Some(session) = &auth.session {
        if profile.sid.is_some() || profile.id_token.is_some() {
            toasty::update!(Session::filter_by_id(session.id) {
              oauth_sid: profile.sid,
              oauth_bearer_token: profile.id_token,
            })
            .exec(&mut db)
            .await?;
        }
    }

    let mut user = User::get_by_id(&mut db, auth.user.id).await?;
    toasty::update!(user { oauth_id: sub }).exec(&mut db).await?;

    let license = users::license(&mut db, user.id).await?;
    ok(UserAdminResponse::new(&user, license))
}

async fn unlink(State(state): State<AppState>, auth: Auth) -> ApiResult<Json<UserAdminResponse>> {
    let mut db = state.db();

    if let Some(session) = &auth.session {
        toasty::update!(Session::filter_by_id(session.id) {
          oauth_sid: Option::<String>::None,
          oauth_bearer_token: Option::<String>::None,
        })
        .exec(&mut db)
        .await?;
    }

    let mut user = User::get_by_id(&mut db, auth.user.id).await?;
    toasty::update!(user { oauth_id: "" }).exec(&mut db).await?;

    let license = users::license(&mut db, user.id).await?;
    ok(UserAdminResponse::new(&user, license))
}

#[derive(Deserialize)]
struct BackchannelLogout {
    logout_token: String,
}

async fn backchannel_logout(
    State(state): State<AppState>,
    Form(body): Form<BackchannelLogout>,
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
            let sessions = Session::filter_by_oauth_sid(Some(sid.clone())).exec(&mut db).await?;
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
            Some(user) => Session::filter_by_user_id(user.id).exec(&mut db).await?,
            None => Vec::new(),
        },
    };

    for session in sessions {
        tracing::info!("backchannel logout deleted session {}", session.id);
        session.delete().exec(&mut db).await?;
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
            resolve_redirect_uri(&config, "app.immich:///oauth-callback?code=1&state=2"),
            "https://photos.example.com/api/oauth/mobile-redirect?code=1&state=2"
        );
        assert_eq!(
            resolve_redirect_uri(&config, "https://photos.example.com/auth/login"),
            "https://photos.example.com/auth/login"
        );
    }
}
