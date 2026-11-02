use axum::{
    Router,
    extract::State,
    http::StatusCode,
    routing::{delete, get, post},
};
use serde_json::Value;

use imora_assets::cleanup::{
    self, CalendarQuery, Commit, CountParam, DecisionDelete, InSpaces, MonthDayParam, QueueParam, QueueQuery,
    RewindYearParam,
};
use imora_core::{
    auth::{Auth, perm},
    error::ApiResult,
    http::{Body, JsJson, Params, Query},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/queues/{queue}/count", get(count))
        .route("/trash", get(trash))
        .route("/calendar", get(calendar))
        .route("/rewind/{monthDay}", get(rewind_years))
        .route("/rewind/{monthDay}/{year}", get(rewind_assets))
        .route("/queues/{queue}", get(page))
        .route("/commit", post(commit))
        .route("/decisions", delete(delete_decisions))
        .route("/in-spaces", post(in_spaces))
}

async fn count(
    State(state): State<AppState>,
    auth: Auth<perm::CleanupRead>,
    Params(param): Params<CountParam>,
    Query(query): Query<QueueQuery>,
) -> ApiResult<JsJson<Value>> {
    Ok(JsJson(cleanup::count(&mut state.db(), &auth, param, query).await?))
}

async fn trash(State(state): State<AppState>, auth: Auth<perm::CleanupRead>) -> ApiResult<JsJson<Value>> {
    Ok(JsJson(cleanup::trash(&mut state.db(), &auth).await?))
}

async fn calendar(
    State(state): State<AppState>,
    auth: Auth<perm::CleanupRead>,
    Query(query): Query<CalendarQuery>,
) -> ApiResult<JsJson<Value>> {
    Ok(JsJson(cleanup::calendar(&mut state.db(), &auth, query).await?))
}

async fn rewind_years(
    State(state): State<AppState>,
    auth: Auth<perm::CleanupRead>,
    Params(param): Params<MonthDayParam>,
) -> ApiResult<JsJson<Value>> {
    Ok(JsJson(cleanup::rewind_years(&mut state.db(), &auth, param).await?))
}

async fn rewind_assets(
    State(state): State<AppState>,
    auth: Auth<perm::CleanupRead>,
    Params(param): Params<RewindYearParam>,
) -> ApiResult<JsJson<Value>> {
    Ok(JsJson(cleanup::rewind_assets(&mut state.db(), &auth, param).await?))
}

async fn page(
    State(state): State<AppState>,
    auth: Auth<perm::CleanupRead>,
    Params(param): Params<QueueParam>,
    Query(query): Query<QueueQuery>,
) -> ApiResult<JsJson<Value>> {
    Ok(JsJson(cleanup::page(&mut state.db(), &auth, param, query).await?))
}

async fn commit(
    State(state): State<AppState>,
    auth: Auth<perm::CleanupUpdate>,
    Body(dto): Body<Commit>,
) -> ApiResult<JsJson<Value>> {
    Ok(JsJson(cleanup::commit(&state, &auth, dto).await?))
}

async fn delete_decisions(
    State(state): State<AppState>,
    auth: Auth<perm::CleanupUpdate>,
    Body(dto): Body<DecisionDelete>,
) -> ApiResult<StatusCode> {
    cleanup::delete_decisions(&mut state.db(), &auth, dto).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn in_spaces(
    State(state): State<AppState>,
    auth: Auth<perm::CleanupRead>,
    Body(dto): Body<InSpaces>,
) -> ApiResult<JsJson<Value>> {
    Ok(JsJson(cleanup::in_spaces(&mut state.db(), &auth, dto).await?))
}
