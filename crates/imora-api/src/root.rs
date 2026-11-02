//! gallery's `AppController`, the two routes nest serves outside `/api`.

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::from_fn,
    response::{IntoResponse, Response},
    routing::get,
};
use serde_json::{Value, json};

use imora_core::{
    error::ApiResult,
    http::middleware::{self, etag, is_fresh},
    state::AppState,
    system_config,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/.well-known/imora", get(well_known).fallback(middleware::not_found))
        .route("/.well-known/webauthn", get(super::passkeys::well_known).fallback(middleware::not_found))
        .route("/custom.css", get(custom_css).fallback(middleware::not_found))
        .route_layer(from_fn(super::route_errors))
}

async fn well_known() -> Json<Value> {
    Json(json!({ "api": { "endpoint": "/api" } }))
}

/// the admin's custom css, read fresh on every request, sent with express' etag and 304.
async fn custom_css(State(state): State<AppState>, request: HeaderMap) -> ApiResult<Response> {
    let mut db = state.db();
    let config = system_config::load_value_cached(&mut db).await?;
    let css = config.pointer("/theme/customCss").and_then(Value::as_str).unwrap_or_default().to_owned();

    let tag = etag(css.as_bytes());
    let tag_value = HeaderValue::from_str(&tag).expect("ascii");
    if is_fresh(&request, &tag) {
        return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, tag_value)]).into_response());
    }
    let headers =
        [(header::CONTENT_TYPE, HeaderValue::from_static("text/css; charset=utf-8")), (header::ETAG, tag_value)];
    Ok((headers, css).into_response())
}
