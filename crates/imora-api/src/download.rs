use axum::{
    Json, Router,
    body::Body as HttpBody,
    extract::State,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use futures_util::stream;
use serde_json::Value;

use imora_assets::download::{self, DownloadArchive, DownloadInfo};
use imora_core::{
    auth::{Auth, Shared, perm},
    error::{ApiError, ApiResult},
    http::Body,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/info", post(info)).route("/archive", post(archive))
}

async fn info(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetDownload>>,
    Body(dto): Body<DownloadInfo>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(download::info(&state, &auth, dto).await?)))
}

/// a nest `StreamableFile`: octet stream, chunked, with the disposition when named.
async fn archive(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetDownload>>,
    Body(dto): Body<DownloadArchive>,
) -> ApiResult<Response> {
    let archive = download::archive(&state, &auth, dto).await?;
    let body = stream::unfold(archive.body, |mut rx| async move { rx.recv().await.map(|chunk| (chunk, rx)) });
    let mut response = HttpBody::from_stream(body).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
    if let Some(disposition) = archive.disposition {
        headers.insert(header::CONTENT_DISPOSITION, HeaderValue::from_str(&disposition).map_err(ApiError::internal)?);
    }
    Ok(response)
}
