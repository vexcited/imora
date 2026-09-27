use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use axum_extra::extract::CookieJar;
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;

use crate::{
    auth::{
        Auth, AuthContext, LoginDetails,
        cookies::{self, SetCookies},
        crypto, perm,
    },
    db::{Session, User},
    dto::{LoginResponse, UserAdminResponse, iso},
    error::{ApiError, ApiResult, ok},
    http::{Body, Dto, Payload, Validator},
    socket,
    state::AppState,
    system_config::SystemConfig,
    users::{self, NewSession, NewUser},
};

const LOGIN_URL: &str = "/auth/login?autoLaunch=0";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/login", post(login))
        .route("/admin-sign-up", post(admin_sign_up))
        .route("/validateToken", post(validate_token))
        .route("/change-password", post(change_password))
        .route("/logout", post(logout))
        .route("/status", get(status))
        .route("/pin-code", post(setup_pin_code).put(change_pin_code).delete(reset_pin_code))
        .route("/session/unlock", post(unlock_session))
        .route("/session/lock", post(lock_session))
}

struct LoginCredentials {
    email: String,
    password: String,
}

impl Dto for LoginCredentials {
    fn validate(v: &mut Validator) -> Self {
        Self { email: v.email("email"), password: v.string("password") }
    }
}

async fn login(
    State(state): State<AppState>,
    details: LoginDetails,
    Body(body): Body<LoginCredentials>,
) -> ApiResult<(StatusCode, SetCookies, Json<LoginResponse>)> {
    let mut db = state.db();
    let config = SystemConfig::load(&mut db).await?;
    if !config.password_login.enabled {
        return Err(ApiError::unauthorized("Password login has been disabled"));
    }

    let user = users::find_by_email(&mut db, &body.email).await?;
    let authenticated = crypto::verify_login(&body.password, user.as_ref().and_then(|u| u.password.as_deref()));
    let Some(user) = user.filter(|_| authenticated) else {
        tracing::warn!("failed login attempt for user {} from ip address {}", body.email, details.client_ip);
        return Err(ApiError::unauthorized("Incorrect email or password"));
    };

    let session = NewSession { device: &details.device, oauth_sid: None, oauth_bearer_token: None };
    let response = users::login(&mut db, &user, session).await?;
    let cookies = SetCookies::default().login(&response.access_token, cookies::AUTH_TYPE_PASSWORD, details.is_secure);

    Ok((StatusCode::CREATED, cookies, Json(response)))
}

struct SignUp {
    email: String,
    password: String,
    name: String,
}

impl Dto for SignUp {
    fn validate(v: &mut Validator) -> Self {
        Self { email: v.email("email"), password: v.string("password"), name: v.string("name") }
    }
}

async fn admin_sign_up(
    State(state): State<AppState>,
    payload: Payload,
) -> ApiResult<(StatusCode, Json<UserAdminResponse>)> {
    let mut db = state.db();
    // like gallery's setup guard, this runs before the body is validated.
    let has_admin = users::has_admin(&mut db).await.map_err(ApiError::outside_route)?;
    if !state.config.allow_setup || has_admin {
        return Err(ApiError::bad_request("Admin setup is not available"));
    }
    let body: SignUp = payload.parse()?;

    let user = users::create(
        &mut db,
        NewUser {
            email: body.email,
            name: body.name,
            password: Some(body.password),
            is_admin: true,
            oauth_id: String::new(),
            storage_label: Some("admin".into()),
            quota_size_in_bytes: None,
            avatar_color: None,
            pin_code: None,
            should_change_password: None,
        },
    )
    .await?;

    Ok((StatusCode::CREATED, Json(UserAdminResponse::new(&user, None))))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ValidateTokenResponse {
    auth_status: bool,
}

async fn validate_token(_: Auth<perm::Any>) -> ApiResult<Json<ValidateTokenResponse>> {
    ok(ValidateTokenResponse { auth_status: true })
}

struct ChangePassword {
    password: String,
    new_password: String,
    invalidate_sessions: Option<bool>,
}

impl Dto for ChangePassword {
    fn validate(v: &mut Validator) -> Self {
        Self {
            password: v.string("password"),
            new_password: v.string_min("newPassword", 8),
            invalidate_sessions: v.optional_bool("invalidateSessions"),
        }
    }
}

async fn change_password(
    State(state): State<AppState>,
    auth: Auth<perm::AuthChangePassword>,
    Body(body): Body<ChangePassword>,
) -> ApiResult<Json<UserAdminResponse>> {
    let mut db = state.db();
    let mut user = User::get_by_id(&mut db, auth.user.id).await?;
    if !crypto::verify_secret(&body.password, user.password.as_deref()) {
        return Err(ApiError::bad_request("Wrong password"));
    }

    let hashed = crypto::hash_secret(&body.new_password).map_err(ApiError::internal)?;
    toasty::update!(user { password: Some(hashed), should_change_password: false }).exec(&mut db).await?;

    // immich always drops the other sessions here, whatever `invalidateSessions` says.
    let _ = body.invalidate_sessions;
    invalidate_other_sessions(&mut db, &auth).await?;

    let license = users::license(&mut db, user.id).await?;
    ok(UserAdminResponse::new(&user, license))
}

async fn invalidate_other_sessions(db: &mut toasty::Db, auth: &AuthContext) -> ApiResult<()> {
    let current = auth.session.as_ref().map(|s| s.id);
    for session in Session::filter_by_user_id(auth.user.id).exec(db).await? {
        if Some(session.id) != current {
            session.delete().exec(db).await?;
        }
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LogoutResponse {
    successful: bool,
    redirect_uri: String,
}

async fn logout(
    State(state): State<AppState>,
    auth: Auth,
    jar: CookieJar,
) -> ApiResult<(SetCookies, Json<LogoutResponse>)> {
    let mut db = state.db();
    let is_oauth = jar.get(cookies::AUTH_TYPE).is_some_and(|c| c.value() == cookies::AUTH_TYPE_OAUTH);

    let mut id_token = None;
    if let Some(current) = &auth.session {
        if let Some(session) = Session::filter_by_id(current.id).first().exec(&mut db).await? {
            id_token = session.oauth_bearer_token.clone();
            session.delete().exec(&mut db).await?;
        }
        socket::events::session_delete(&state, current.id);
    }

    let redirect_uri = if is_oauth { oauth_logout_url(&state, &mut db, id_token).await? } else { LOGIN_URL.into() };

    let cookies = SetCookies::default().clear(&[cookies::ACCESS_TOKEN, cookies::AUTH_TYPE, cookies::IS_AUTHENTICATED]);
    Ok((cookies, Json(LogoutResponse { successful: true, redirect_uri })))
}

async fn oauth_logout_url(state: &AppState, db: &mut toasty::Db, id_token: Option<String>) -> ApiResult<String> {
    let config = SystemConfig::load(db).await?;
    if !config.oauth.enabled {
        return Ok(LOGIN_URL.into());
    }

    let endpoint = match config.oauth.end_session_endpoint.as_str() {
        "" => state.oauth.end_session_endpoint(&config.oauth).await.map_err(|error| {
            tracing::error!("error in oauth discovery: {error}");
            ApiError::server_error(format!("Error in OAuth discovery: {error}"))
        })?,
        endpoint => Some(endpoint.to_string()),
    };

    let Some(endpoint) = endpoint else {
        return Ok(LOGIN_URL.into());
    };

    // `new URL()` throws on an invalid endpoint, an unexpected error in gallery.
    let mut url = url::Url::parse(&endpoint).map_err(ApiError::internal)?;
    if let Some(id_token) = id_token {
        url.query_pairs_mut().append_pair("id_token_hint", &id_token);
    }

    Ok(url.into())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthStatus {
    pin_code: bool,
    password: bool,
    is_elevated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    expires_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pin_expires_at: Option<String>,
}

async fn status(State(state): State<AppState>, auth: Auth) -> ApiResult<Json<AuthStatus>> {
    let mut db = state.db();
    let session = match &auth.session {
        Some(current) => Session::filter_by_id(current.id).first().exec(&mut db).await?,
        None => None,
    };

    ok(AuthStatus {
        pin_code: auth.user.pin_code.is_some(),
        password: auth.user.password.is_some(),
        is_elevated: auth.session.as_ref().is_some_and(|s| s.has_elevated_permission),
        expires_at: session.as_ref().and_then(|s| s.expires_at).map(iso),
        pin_expires_at: session.as_ref().and_then(|s| s.pin_expires_at).map(iso),
    })
}

struct PinCodeSetup {
    pin_code: String,
}

impl Dto for PinCodeSetup {
    fn validate(v: &mut Validator) -> Self {
        Self { pin_code: v.pin_code("pinCode") }
    }
}

async fn setup_pin_code(
    State(state): State<AppState>,
    auth: Auth<perm::PinCodeCreate>,
    Body(body): Body<PinCodeSetup>,
) -> ApiResult<StatusCode> {
    let mut db = state.db();
    let mut user = User::get_by_id(&mut db, auth.user.id).await?;
    if user.pin_code.is_some() {
        return Err(ApiError::bad_request("User already has a PIN code"));
    }

    let hashed = crypto::hash_secret(&body.pin_code).map_err(ApiError::internal)?;
    toasty::update!(user { pin_code: Some(hashed) }).exec(&mut db).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `PinCodeResetDto`, also used to unlock sessions.
struct PinCodeProof {
    pin_code: Option<String>,
    password: Option<String>,
}

impl Dto for PinCodeProof {
    fn validate(v: &mut Validator) -> Self {
        Self { pin_code: v.optional_pin_code("pinCode"), password: v.optional_string("password") }
    }
}

struct PinCodeChange {
    proof: PinCodeProof,
    new_pin_code: String,
}

impl Dto for PinCodeChange {
    fn validate(v: &mut Validator) -> Self {
        let proof = PinCodeProof::validate(v);
        Self { proof, new_pin_code: v.pin_code("newPinCode") }
    }
}

fn verify_pin_proof(user: &User, proof: &PinCodeProof) -> ApiResult<()> {
    if user.pin_code.is_none() {
        return Err(ApiError::bad_request("User does not have a PIN code"));
    }

    match (&proof.password, &proof.pin_code) {
        (Some(password), _) if !password.is_empty() => {
            if !crypto::verify_secret(password, user.password.as_deref()) {
                return Err(ApiError::bad_request("Wrong password"));
            }
        }
        (_, Some(pin_code)) if !pin_code.is_empty() => {
            if !crypto::verify_secret(pin_code, user.pin_code.as_deref()) {
                return Err(ApiError::bad_request("Wrong PIN code"));
            }
        }
        _ => return Err(ApiError::bad_request("Either password or pinCode is required")),
    }

    Ok(())
}

async fn change_pin_code(
    State(state): State<AppState>,
    auth: Auth<perm::PinCodeUpdate>,
    Body(body): Body<PinCodeChange>,
) -> ApiResult<StatusCode> {
    let mut db = state.db();
    let mut user = User::get_by_id(&mut db, auth.user.id).await?;
    verify_pin_proof(&user, &body.proof)?;

    let hashed = crypto::hash_secret(&body.new_pin_code).map_err(ApiError::internal)?;
    toasty::update!(user { pin_code: Some(hashed) }).exec(&mut db).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn reset_pin_code(
    State(state): State<AppState>,
    auth: Auth<perm::PinCodeDelete>,
    Body(body): Body<PinCodeProof>,
) -> ApiResult<StatusCode> {
    let mut db = state.db();
    let mut user = User::get_by_id(&mut db, auth.user.id).await?;
    verify_pin_proof(&user, &body)?;

    toasty::update!(user { pin_code: Option::<String>::None }).exec(&mut db).await?;
    toasty::update!(Session::filter_by_user_id(auth.user.id) { pin_expires_at: Option::<Timestamp>::None })
        .exec(&mut db)
        .await?;

    Ok(StatusCode::NO_CONTENT)
}

fn require_session(auth: &AuthContext) -> ApiResult<uuid::Uuid> {
    auth.session
        .as_ref()
        .map(|s| s.id)
        .ok_or_else(|| ApiError::bad_request("This endpoint can only be used with a session token"))
}

async fn unlock_session(
    State(state): State<AppState>,
    auth: Auth,
    Body(body): Body<PinCodeProof>,
) -> ApiResult<StatusCode> {
    let session_id = require_session(&auth)?;

    let mut db = state.db();
    let user = User::get_by_id(&mut db, auth.user.id).await?;
    verify_pin_proof(&user, &PinCodeProof { pin_code: body.pin_code, password: None })?;

    let expires = Timestamp::now() + SignedDuration::from_mins(15);
    toasty::update!(Session::filter_by_id(session_id) { pin_expires_at: Some(expires) }).exec(&mut db).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn lock_session(State(state): State<AppState>, auth: Auth) -> ApiResult<StatusCode> {
    let session_id = require_session(&auth)?;

    let mut db = state.db();
    toasty::update!(Session::filter_by_id(session_id) { pin_expires_at: Option::<Timestamp>::None })
        .exec(&mut db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
