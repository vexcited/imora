use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde_json::Value;

use crate::{
    auth::{Auth, Shared, perm},
    error::ApiResult,
    http::{Body, Query},
    people::list::{self, SearchPeople},
    search::{
        self,
        dto::{
            FilterSuggestions, LargeAssetSearch, MetadataSearch, RandomSearch, SearchPlaces, SearchSuggestions,
            SmartFacets, SmartSearch, StatisticsSearch, TagSuggestions,
        },
        facets, suggestions,
    },
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/metadata", post(metadata))
        .route("/statistics", post(statistics))
        .route("/random", post(random))
        .route("/large-assets", post(large_assets))
        .route("/smart", post(smart))
        .route("/smart/facets", post(smart_facets))
        .route("/explore", get(explore))
        .route("/person", get(search_person))
        .route("/places", get(places))
        .route("/cities", get(cities))
        .route("/suggestions", get(search_suggestions))
        .route("/suggestions/tags", get(tag_suggestions))
        .route("/suggestions/filters", get(filter_suggestions))
}

async fn metadata(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetRead>>,
    Body(dto): Body<MetadataSearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(search::metadata(&mut state.db(), &auth, dto.0).await?))
}

async fn statistics(
    State(state): State<AppState>,
    auth: Auth<perm::AssetStatistics>,
    Body(dto): Body<StatisticsSearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(search::statistics(&mut state.db(), &auth, dto.0).await?))
}

async fn random(
    State(state): State<AppState>,
    auth: Auth<perm::AssetRead>,
    Body(dto): Body<RandomSearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(search::random(&mut state.db(), &auth, dto.0).await?))
}

async fn large_assets(
    State(state): State<AppState>,
    auth: Auth<perm::AssetRead>,
    Query(dto): Query<LargeAssetSearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(search::large_assets(&mut state.db(), &auth, dto.0).await?))
}

async fn smart(
    State(state): State<AppState>,
    auth: Auth<perm::AssetRead>,
    Body(dto): Body<SmartSearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(search::smart(&state, &mut state.db(), &auth, dto.0).await?))
}

async fn smart_facets(
    State(state): State<AppState>,
    auth: Auth<perm::AssetRead>,
    Body(dto): Body<SmartFacets>,
) -> ApiResult<Json<Value>> {
    Ok(Json(facets::smart_facets(&state, &mut state.db(), &auth, dto.0).await?))
}

async fn explore(State(state): State<AppState>, auth: Auth<perm::AssetRead>) -> ApiResult<Json<Value>> {
    Ok(Json(search::explore(&mut state.db(), &auth).await?))
}

async fn search_person(
    State(state): State<AppState>,
    auth: Auth<perm::PersonRead>,
    Query(dto): Query<SearchPeople>,
) -> ApiResult<Json<Value>> {
    Ok(Json(list::search(&mut state.db(), &auth, dto).await?))
}

async fn places(
    State(state): State<AppState>,
    _: Auth<perm::AssetRead>,
    Query(dto): Query<SearchPlaces>,
) -> ApiResult<Json<Value>> {
    Ok(Json(search::places(&mut state.db(), &dto.name).await?))
}

async fn cities(State(state): State<AppState>, auth: Auth<perm::AssetRead>) -> ApiResult<Json<Value>> {
    Ok(Json(search::cities(&mut state.db(), &auth).await?))
}

async fn search_suggestions(
    State(state): State<AppState>,
    auth: Auth<perm::AssetRead>,
    Query(dto): Query<SearchSuggestions>,
) -> ApiResult<Json<Value>> {
    Ok(Json(suggestions::search_suggestions(&mut state.db(), &auth, dto.0).await?))
}

async fn tag_suggestions(
    State(state): State<AppState>,
    auth: Auth<perm::AssetRead>,
    Query(dto): Query<TagSuggestions>,
) -> ApiResult<Json<Value>> {
    Ok(Json(suggestions::tag_suggestions(&mut state.db(), &auth, dto.0).await?))
}

async fn filter_suggestions(
    State(state): State<AppState>,
    auth: Auth<perm::AssetRead>,
    Query(dto): Query<FilterSuggestions>,
) -> ApiResult<Json<Value>> {
    Ok(Json(suggestions::filter_suggestions(&mut state.db(), &auth, dto.0).await?))
}
