use axum::{Json, Router, extract::State, routing::get};

use crate::{
    auth::{Auth, perm},
    dto::UserAdminResponse,
    error::{ApiResult, ok},
    state::AppState,
    users,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/me", get(me))
}

async fn me(State(state): State<AppState>, auth: Auth<perm::UserRead>) -> ApiResult<Json<UserAdminResponse>> {
    let mut db = state.db();
    let license = users::license(&mut db, auth.user.id).await?;
    ok(UserAdminResponse::new(&auth.user, license))
}
