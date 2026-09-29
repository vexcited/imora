//! gallery's `/system-metadata`: the admin onboarding flag and two read-only states.

use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use serde_json::{Value, json};

use imora_core::{
    auth::{Auth, perm},
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{
        Body,
        validate::{Dto, Validator},
    },
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/admin-onboarding", get(get_admin_onboarding).post(update_admin_onboarding))
        .route("/reverse-geocoding-state", get(reverse_geocoding_state))
        .route("/version-check-state", get(version_check_state))
}

/// `OnboardingDto` and `AdminOnboardingUpdateDto`.
pub struct Onboarding {
    pub is_onboarded: bool,
}

impl Dto for Onboarding {
    fn validate(v: &mut Validator) -> Self {
        Self { is_onboarded: v.bool("isOnboarded") }
    }
}

/// `systemMetadataRepository.get`.
async fn stored(state: &AppState, key: &str) -> ApiResult<Option<Value>> {
    let mut sql = Sql::default();
    let key = sql.param(key);
    sql.push(&format!(r#"select "value"::text from "system_metadata" where "key" = {key}"#));
    sql.text(&mut state.db()).await?.map(|text| serde_json::from_str(&text).map_err(ApiError::internal)).transpose()
}

/// `{ ...defaults, ...value }`: stored keys replace the defaults in place, new ones follow.
fn with_defaults(mut defaults: Value, value: Option<Value>) -> Value {
    if let (Some(target), Some(Value::Object(stored))) = (defaults.as_object_mut(), value) {
        for (key, item) in stored {
            target.insert(key, item);
        }
    }
    defaults
}

async fn get_admin_onboarding(
    State(state): State<AppState>,
    _: Auth<perm::SystemMetadataRead>,
) -> ApiResult<Json<Value>> {
    Ok(Json(with_defaults(json!({ "isOnboarded": false }), stored(&state, "admin-onboarding").await?)))
}

async fn update_admin_onboarding(
    State(state): State<AppState>,
    _: Auth<perm::SystemMetadataUpdate>,
    Body(dto): Body<Onboarding>,
) -> ApiResult<StatusCode> {
    let mut sql = Sql::default();
    let value = sql.param(json!({ "isOnboarded": dto.is_onboarded }));
    sql.push(&format!(
        r#"insert into "system_metadata" ("key", "value") values ('admin-onboarding', {value}::jsonb) on conflict ("key") do update set "value" = {value}::jsonb"#
    ));
    sql.execute(&mut state.db()).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn reverse_geocoding_state(
    State(state): State<AppState>,
    _: Auth<perm::SystemMetadataRead>,
) -> ApiResult<Json<Value>> {
    let defaults = json!({ "lastUpdate": null, "lastImportFileName": null });
    Ok(Json(with_defaults(defaults, stored(&state, "reverse-geocoding-state").await?)))
}

async fn version_check_state(
    State(state): State<AppState>,
    _: Auth<perm::SystemMetadataRead>,
) -> ApiResult<Json<Value>> {
    version_check(&state).await
}

/// `getVersionCheckState`, also behind `GET /server/version-check`.
pub(super) async fn version_check(state: &AppState) -> ApiResult<Json<Value>> {
    let defaults = json!({ "checkedAt": null, "releaseVersion": null });
    Ok(Json(with_defaults(defaults, stored(state, "version-check-state").await?)))
}
