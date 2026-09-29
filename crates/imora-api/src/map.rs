use axum::{Json, Router, extract::State, routing::get};
use serde_json::Value;

use imora_core::{
    auth::{Auth, perm},
    error::ApiResult,
    http::Query,
    state::AppState,
};
use imora_library::map::{self, FilteredMarkers, MapMarkers, ReverseGeocode};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/map/markers", get(markers))
        .route("/map/reverse-geocode", get(reverse_geocode))
        .route("/gallery/map/markers", get(filtered))
}

async fn markers(
    State(state): State<AppState>,
    auth: Auth<perm::MapRead>,
    Query(query): Query<MapMarkers>,
) -> ApiResult<Json<Value>> {
    Ok(Json(map::markers(&mut state.db(), &auth, query).await?))
}

async fn reverse_geocode(
    State(state): State<AppState>,
    _auth: Auth<perm::MapSearch>,
    Query(query): Query<ReverseGeocode>,
) -> ApiResult<Json<Value>> {
    Ok(Json(map::reverse(&mut state.db(), query).await?))
}

async fn filtered(
    State(state): State<AppState>,
    auth: Auth<perm::All>,
    Query(query): Query<FilteredMarkers>,
) -> ApiResult<Json<Value>> {
    Ok(Json(map::filtered(&mut state.db(), &auth, query).await?))
}
