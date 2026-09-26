use axum::{Json, Router, extract::State, routing::get};
use serde_json::Value;

use crate::{
    auth::{Auth, perm},
    error::ApiResult,
    http::Query,
    people::list::{self, SearchPeople},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/person", get(search_person))
}

async fn search_person(
    State(state): State<AppState>,
    auth: Auth<perm::PersonRead>,
    Query(dto): Query<SearchPeople>,
) -> ApiResult<Json<Value>> {
    Ok(Json(list::search(&mut state.db(), &auth, dto).await?))
}
