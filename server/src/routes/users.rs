use std::time::UNIX_EPOCH;

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use tower::ServiceExt;
use tower_http::services::ServeFile;

use crate::{
    auth::{Auth, perm},
    db::User,
    dto::UserAdminResponse,
    error::{ApiError, ApiResult, ok},
    http::Id,
    profile_image,
    state::AppState,
    users,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/me", get(me)).route("/{id}/profile-image", get(profile_image))
}

async fn me(State(state): State<AppState>, auth: Auth<perm::UserRead>) -> ApiResult<Json<UserAdminResponse>> {
    let mut db = state.db();
    let license = users::license(&mut db, auth.user.id).await?;
    ok(UserAdminResponse::new(&auth.user, license))
}

async fn profile_image(
    State(state): State<AppState>,
    _: Auth<perm::UserProfileImageRead>,
    Id(id): Id,
    request: Request,
) -> ApiResult<Response> {
    let mut db = state.db();
    let user = User::filter_by_id(id)
        .first()
        .exec(&mut db)
        .await?
        .filter(|user| user.deleted_at.is_none() && !user.profile_image_path.is_empty())
        .ok_or_else(ApiError::not_found)?;

    let path = profile_image::resolve(&state.config.media_location, &user.profile_image_path);
    let Ok(metadata) = tokio::fs::metadata(&path).await else {
        tracing::warn!("profile image of user {} is missing on disk", user.id);
        return Err(ApiError::not_found());
    };

    // express `sendFile` uses a weak etag made of the size and modification time.
    let modified = metadata.modified().ok().and_then(|m| m.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();
    // node rounds the modification time to the nearest millisecond.
    let etag = format!("W/\"{:x}-{:x}\"", metadata.len(), (modified.as_nanos() + 500_000) / 1_000_000);

    let if_none_match = request.headers().get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok());
    let fresh = if_none_match.is_some_and(|tags| {
        tags.split(',')
            .any(|tag| tag.trim() == "*" || tag.trim().trim_start_matches("W/") == etag.trim_start_matches("W/"))
    });

    let mut response = if fresh {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        ServeFile::new(&path).oneshot(request).await.map_err(ApiError::internal)?.map(axum::body::Body::new)
    };

    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=0"));
    headers.insert(header::ETAG, HeaderValue::from_str(&etag).map_err(ApiError::internal)?);
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    Ok(response)
}
