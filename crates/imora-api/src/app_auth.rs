use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
use serde::Serialize;

use imora_core::{
    auth::{
        Auth, LoginDetails,
        app::{self, AppCode},
        cookies::{self, SetCookies},
        perm,
    },
    db::User,
    dto::LoginResponse,
    error::{ApiError, ApiResult},
    http::{Body, Dto, Validator},
    state::AppState,
    users::{self, NewSession},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/code", post(create_code)).route("/token", post(exchange_code))
}

struct CodeRequest {
    code_challenge: String,
    redirect_uri: String,
}

impl Dto for CodeRequest {
    fn validate(v: &mut Validator) -> Self {
        Self { code_challenge: v.string("codeChallenge"), redirect_uri: v.string("redirectUri") }
    }
}

#[derive(Serialize)]
struct CodeResponse {
    code: String,
}

/// a one time code for the signed in web session, which the app trades for its own session.
async fn create_code(
    State(state): State<AppState>,
    auth: Auth<perm::Any>,
    Body(body): Body<CodeRequest>,
) -> ApiResult<(StatusCode, Json<CodeResponse>)> {
    if auth.session.is_none() {
        return Err(ApiError::bad_request("This endpoint can only be used with a session token"));
    }
    if !app::is_challenge(&body.code_challenge) {
        return Err(ApiError::bad_request("codeChallenge must be a S256 code challenge"));
    }
    if !app::is_app_redirect(&body.redirect_uri) {
        return Err(ApiError::bad_request(format!("redirectUri must use the {} scheme", app::SCHEME)));
    }

    let record =
        AppCode { user_id: auth.user.id, code_challenge: body.code_challenge, redirect_uri: body.redirect_uri };
    let mut redis = state.jobs.connection().await.map_err(ApiError::internal)?;
    let code = app::issue(&mut redis, &record).await.map_err(ApiError::internal)?;
    Ok((StatusCode::CREATED, Json(CodeResponse { code })))
}

struct TokenRequest {
    code: String,
    code_verifier: String,
    redirect_uri: String,
}

impl Dto for TokenRequest {
    fn validate(v: &mut Validator) -> Self {
        Self { code: v.string("code"), code_verifier: v.string("codeVerifier"), redirect_uri: v.string("redirectUri") }
    }
}

/// trades a code for a new session, created like a password login.
async fn exchange_code(
    State(state): State<AppState>,
    details: LoginDetails,
    Body(body): Body<TokenRequest>,
) -> ApiResult<(StatusCode, SetCookies, Json<LoginResponse>)> {
    let failed = |error: app::RedeemError| {
        tracing::warn!("failed app login attempt from ip address {}: {}", details.client_ip, error.message());
        ApiError::bad_request(error.message())
    };

    // a code is spent by any attempt, so a wrong verifier cannot be retried.
    let mut redis = state.jobs.connection().await.map_err(ApiError::internal)?;
    let record = app::take(&mut redis, &body.code).await.map_err(ApiError::internal)?;
    let user_id = app::redeem(record, &body.code_verifier, &body.redirect_uri).map_err(failed)?;

    let mut db = state.db();
    let Some(user) = User::find(&mut db, user_id).await?.filter(|user| user.deleted_at.is_none()) else {
        return Err(failed(app::RedeemError::InvalidCode));
    };

    let session = NewSession { device: &details.device, oauth_sid: None, oauth_bearer_token: None };
    let response = users::login(&mut db, &user, session).await?;
    let cookies = SetCookies::default().login(&response.access_token, cookies::AUTH_TYPE_APP, details.is_secure);
    Ok((StatusCode::CREATED, cookies, Json(response)))
}
