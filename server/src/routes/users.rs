use axum::{
    Json, Router,
    extract::{Request, State},
    response::Response,
    routing::get,
};

use crate::{
    auth::{Auth, perm},
    db::User,
    dto::UserAdminResponse,
    error::{ApiError, ApiResult, ok},
    http::Id,
    media::{SendFile, send_file},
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
    let options = SendFile { content_type: None, cache_control: "public, max-age=0", file_name: None };
    send_file(&path, request, options).await
}
