use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde_json::Value;

use imora_core::{
    auth::{Auth, Shared, perm},
    error::ApiResult,
    http::RawJson,
    http::{Body, Query},
    state::AppState,
};
use imora_library::search::{
    self,
    dto::{
        FilterSuggestions, LargeAssetSearch, MetadataSearch, RandomSearch, SearchOptions, SearchPlaces,
        SearchSuggestions, SmartFacets, SmartSearch, StatisticsSearch, TagSuggestions,
    },
    facets, options, suggestions,
};
use imora_people::list::{self, SearchPeople};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/metadata", post(metadata))
        .route("/statistics", post(statistics))
        .route("/random", post(random))
        .route("/large-assets", post(large_assets))
        .route("/smart", post(smart))
        .route("/smart/facets", post(smart_facets))
        .route("/options", post(search_options))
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
) -> ApiResult<RawJson> {
    search::metadata(&mut state.db(), &auth, dto.0).await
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
) -> ApiResult<RawJson> {
    search::random(&mut state.db(), &auth, dto.0).await
}

async fn large_assets(
    State(state): State<AppState>,
    auth: Auth<perm::AssetRead>,
    Query(dto): Query<LargeAssetSearch>,
) -> ApiResult<RawJson> {
    search::large_assets(&mut state.db(), &auth, dto.0).await
}

async fn smart(
    State(state): State<AppState>,
    auth: Auth<perm::AssetRead>,
    Body(dto): Body<SmartSearch>,
) -> ApiResult<RawJson> {
    search::smart(&state, &mut state.db(), &auth, dto.0).await
}

async fn smart_facets(
    State(state): State<AppState>,
    auth: Auth<perm::AssetRead>,
    Body(dto): Body<SmartFacets>,
) -> ApiResult<Json<Value>> {
    Ok(Json(facets::smart_facets(&state, &mut state.db(), &auth, dto.0).await?))
}

async fn search_options(
    State(state): State<AppState>,
    auth: Auth<perm::AssetRead>,
    Body(dto): Body<SearchOptions>,
) -> ApiResult<Json<Value>> {
    Ok(Json(options::search_options(&state, &auth, dto).await?))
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
