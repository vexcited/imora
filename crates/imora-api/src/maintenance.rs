//! gallery's `MaintenanceController` while the server runs normally, and `MaintenanceWorkerController`,
//! the whole api of the maintenance server.

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    middleware::from_fn,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use axum_extra::extract::CookieJar;
use serde_json::{Value, json};

use imora_core::{
    auth::{
        Auth, LoginDetails,
        cookies::{MAINTENANCE_TOKEN, SetCookies},
        perm,
    },
    error::{ApiError, ApiResult},
    http::{Body, middleware},
    maintenance::{self, Login, SetMode},
    state::AppState,
};

/// `/admin/maintenance` outside maintenance mode.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", post(set_mode))
        .route("/status", get(status))
        .route("/detect-install", get(detect_install))
        .route("/login", post(login))
}

/// `getMaintenanceStatus`: nothing is running.
async fn status() -> Json<Value> {
    Json(json!({ "active": false, "action": "end" }))
}

async fn detect_install(State(state): State<AppState>, _: Auth<perm::Maintenance>) -> ApiResult<Json<Value>> {
    Ok(Json(maintenance::detect_install(&state).await?))
}

/// `maintenanceLogin`: only the maintenance server logs in.
async fn login(Body(_): Body<Login>) -> ApiResult<Json<Value>> {
    Err(ApiError::bad_request("Not in maintenance mode"))
}

/// `setMaintenanceMode`: ending is a no-op, anything else starts maintenance mode and hands the
/// admin its token as a cookie.
async fn set_mode(
    State(state): State<AppState>,
    auth: Auth<perm::Maintenance>,
    details: LoginDetails,
    Body(dto): Body<SetMode>,
) -> ApiResult<Response> {
    if dto.action == "end" {
        return Ok(StatusCode::CREATED.into_response());
    }
    let token = maintenance::start(&state, &dto, &auth.user.name).await?;
    let cookies = SetCookies::default().set(MAINTENANCE_TOKEN, Some(&token), details.is_secure);
    Ok((StatusCode::CREATED, cookies, ()).into_response())
}

fn worker(state: &AppState) -> &std::sync::Arc<maintenance::Worker> {
    state.maintenance.as_ref().expect("maintenance server")
}

fn cookie(headers: &HeaderMap) -> Option<String> {
    CookieJar::from_headers(headers).get(MAINTENANCE_TOKEN).map(|cookie| cookie.value().to_string())
}

/// the api of the maintenance server, every other path a 404.
pub fn maintenance_api() -> Router<AppState> {
    Router::new()
        .route("/server/config", get(|| async { Json(json!({ "maintenanceMode": true })) }))
        .route("/server/ping", get(|| async { Json(json!({ "res": "pong" })) }))
        .route("/server/version", get(super::server::version))
        .route("/server/imora", get(super::server::imora))
        .route("/admin/maintenance/status", get(worker_status))
        .route("/admin/maintenance/detect-install", get(worker_detect_install))
        .route("/admin/maintenance/login", post(worker_login))
        .route("/admin/maintenance", post(worker_set_mode))
        .route_layer(from_fn(super::route_errors))
        .method_not_allowed_fallback(middleware::not_found)
        .fallback(middleware::not_found)
}

async fn worker_status(State(state): State<AppState>, headers: HeaderMap) -> Json<Value> {
    Json(worker(&state).status(cookie(&headers).as_deref()))
}

async fn worker_detect_install(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(maintenance::detect_install(&state).await?))
}

/// `maintenanceLogin`: the token from the body or the cookie, written back as the cookie.
async fn worker_login(
    State(state): State<AppState>,
    headers: HeaderMap,
    details: LoginDetails,
    Body(dto): Body<Login>,
) -> ApiResult<Response> {
    let token = dto.token.or_else(|| cookie(&headers));
    let auth = worker(&state).login(token.as_deref())?;
    let cookies = SetCookies::default().set(MAINTENANCE_TOKEN, token.as_deref(), details.is_secure);
    Ok((StatusCode::CREATED, cookies, Json(auth)).into_response())
}

/// `setMaintenanceMode`: the cookie is checked before the body, the action runs after the answer.
async fn worker_set_mode(State(state): State<AppState>, request: axum::extract::Request) -> ApiResult<Response> {
    use axum::extract::FromRequest;

    worker(&state).login(cookie(request.headers()).as_deref())?;
    let Body(dto) = Body::<SetMode>::from_request(request, &state).await?;
    let worker = worker(&state).clone();
    tokio::spawn(worker.set_action(state.clone(), dto.to_json()));
    Ok(StatusCode::CREATED.into_response())
}
