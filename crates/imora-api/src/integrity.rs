//! gallery's `IntegrityAdminController`, `/admin/integrity`.

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde_json::Value;

use imora_admin::integrity::{self, GetReport, ReportId, ReportType};
use imora_core::{
    auth::{Auth, perm},
    error::ApiResult,
    http::{
        Params, Query,
        files::{PRIVATE_WITHOUT_CACHE, SendFile, send_file},
    },
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/summary", get(summary))
        .route("/report", get(report))
        .route("/report/{id}/file", get(file))
        .route("/report/{id}", axum::routing::delete(delete))
        .route("/report/{type}/csv", get(csv))
}

async fn summary(State(state): State<AppState>, _: Auth<perm::Maintenance>) -> ApiResult<Json<Value>> {
    Ok(Json(integrity::summary(&state).await?))
}

async fn report(
    State(state): State<AppState>,
    _: Auth<perm::Maintenance>,
    Query(query): Query<GetReport>,
) -> ApiResult<Json<Value>> {
    Ok(Json(integrity::report(&state, query).await?))
}

/// `getIntegrityReportFile`, gallery's `sendFile` turning a missing report into a 404.
async fn file(
    State(state): State<AppState>,
    _: Auth<perm::Maintenance>,
    Params(params): Params<ReportId>,
    request: Request,
) -> ApiResult<Response> {
    let report = integrity::get(&state, params.id).await.map_err(|e| e.in_send_file())?;
    let path = report["path"].as_str().unwrap_or_default().to_string();
    let name = path.rsplit('/').next().unwrap_or_default().to_string();
    let options = SendFile {
        content_type: Some("application/octet-stream"),
        cache_control: PRIVATE_WITHOUT_CACHE,
        file_name: Some(&name),
        disposition: "inline",
    };
    send_file(std::path::Path::new(&path), request, options).await
}

async fn delete(
    State(state): State<AppState>,
    auth: Auth<perm::Maintenance>,
    Params(params): Params<ReportId>,
) -> ApiResult<()> {
    integrity::delete(&state, auth.user.id, params.id).await
}

/// `getIntegrityReportCsv`: express `res.header` adds the charset, the name carries the time.
async fn csv(
    State(state): State<AppState>,
    _: Auth<perm::Maintenance>,
    Params(params): Params<ReportType>,
) -> ApiResult<Response> {
    let body = integrity::csv(&state, &params.kind).await?;
    let name = format!("{}-{}.csv", jiff::Timestamp::now().as_millisecond(), params.kind);
    let disposition = format!("attachment; filename=\"{}\"", crate::encode_url(&name));
    let headers = [
        (header::CONTENT_TYPE, HeaderValue::from_static("text/csv; charset=utf-8")),
        (header::CACHE_CONTROL, HeaderValue::from_static(PRIVATE_WITHOUT_CACHE)),
        (header::CONTENT_DISPOSITION, HeaderValue::from_str(&disposition).expect("ascii")),
    ];
    Ok((headers, body).into_response())
}
