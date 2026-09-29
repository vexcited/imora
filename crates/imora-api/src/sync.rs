use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::Response,
    routing::{get, post},
};
use serde_json::Value;

use imora_core::{
    auth::{Auth, perm},
    error::ApiResult,
    http::{
        Body,
        validate::{Dto, Validator},
    },
    state::AppState,
};
use imora_sync as sync;

pub fn router() -> Router<AppState> {
    Router::new().route("/stream", post(stream)).route("/ack", get(get_acks).post(set_acks).delete(delete_acks))
}

/// `SyncStreamDto`.
struct SyncStream {
    types: Vec<String>,
    reset: Option<bool>,
}

impl Dto for SyncStream {
    fn validate(v: &mut Validator) -> Self {
        let types = v.enum_list("types", &sync::REQUEST_TYPES, false).unwrap_or_default();
        let reset = v.optional_bool("reset");
        Self { types, reset }
    }
}

/// `SyncAckSetDto`.
struct SyncAckSet {
    acks: Vec<String>,
}

impl Dto for SyncAckSet {
    fn validate(v: &mut Validator) -> Self {
        Self { acks: v.string_list_max("acks", 1000) }
    }
}

/// `SyncAckDeleteDto`.
struct SyncAckDelete {
    types: Option<Vec<String>>,
}

impl Dto for SyncAckDelete {
    fn validate(v: &mut Validator) -> Self {
        Self { types: v.enum_list("types", &sync::ENTITY_TYPES, true) }
    }
}

async fn stream(
    State(state): State<AppState>,
    auth: Auth<perm::SyncStream>,
    Body(dto): Body<SyncStream>,
) -> ApiResult<Response> {
    sync::stream(state, &auth, dto.types, dto.reset == Some(true)).await
}

async fn get_acks(State(state): State<AppState>, auth: Auth<perm::SyncCheckpointRead>) -> ApiResult<Json<Value>> {
    Ok(Json(sync::get_acks(&mut state.db(), &auth).await?))
}

async fn set_acks(
    State(state): State<AppState>,
    auth: Auth<perm::SyncCheckpointUpdate>,
    Body(dto): Body<SyncAckSet>,
) -> ApiResult<StatusCode> {
    sync::set_acks(&mut state.db(), &auth, &dto.acks).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_acks(
    State(state): State<AppState>,
    auth: Auth<perm::SyncCheckpointDelete>,
    Body(dto): Body<SyncAckDelete>,
) -> ApiResult<StatusCode> {
    sync::delete_acks(&mut state.db(), &auth, dto.types.as_deref()).await?;
    Ok(StatusCode::NO_CONTENT)
}
