//! user preferences, gallery's `getPreferences`, `mergePreferences` and `getPreferencesPartial`.

use std::sync::LazyLock;

use jiff::{civil::date, tz::TimeZone};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    db::raw::Sql,
    dto::iso,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    lodash,
    system_config::zod,
};

/// `UserPreferencesUpdateDto`, dumped from gallery by `dev/gallery-schema.mjs`.
static UPDATE_SCHEMA: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("preferences.json")).unwrap());

const MEMORY_TYPES: [&str; 12] = [
    "on_this_day",
    "birthday",
    "recent_trip",
    "month_recap",
    "favorites_throwback",
    "on_this_day_place",
    "season_recap",
    "people_together",
    "video_moments",
    "trip_anniversary",
    "themed",
    "person_throwback",
];

/// `getDefaultPreferences`. the buy button date is local midnight on the server, like `new Date(2022, 1, 12)`.
pub fn defaults() -> Value {
    let types: serde_json::Map<String, Value> = MEMORY_TYPES.iter().map(|key| ((*key).into(), true.into())).collect();
    let hide_buy_button = date(2022, 2, 12)
        .at(0, 0, 0, 0)
        .to_zoned(TimeZone::system())
        .map(|zoned| iso(zoned.timestamp()))
        .unwrap_or_default();
    json!({
        "albums": { "defaultAssetOrder": "desc" },
        "folders": { "enabled": false, "sidebarWeb": false },
        "memories": { "enabled": true, "duration": 5, "types": types, "sidebarWeb": true },
        "people": { "enabled": true, "sidebarWeb": false, "minimumFaces": 3 },
        "sharedLinks": { "enabled": true, "sidebarWeb": false },
        "ratings": { "enabled": false },
        "tags": { "enabled": false, "sidebarWeb": false },
        "emailNotifications": { "enabled": true, "albumInvite": true, "albumUpdate": true },
        "download": { "archiveSize": 4_294_967_296_u64, "includeEmbeddedVideos": false },
        "purchase": { "showSupportBadge": true, "hideBuyButtonUntil": hide_buy_button },
        "cast": { "gCastEnabled": false },
        "recentlyAdded": { "sidebarWeb": false },
    })
}

/// `UserPreferencesUpdateDto`, parsed like gallery's zod pipe.
pub struct PreferencesUpdate(Value);

impl Dto for PreferencesUpdate {
    fn validate(v: &mut Validator) -> Self {
        let input = v.input();
        let mut parser = zod::Parser::default();
        let parsed = parser.parse(&UPDATE_SCHEMA, Some(&input), &[]);
        v.extend_issues(parser.into_issues());
        Self(parsed.unwrap_or(Value::Null))
    }
}

async fn stored(db: &mut toasty::Db, user: Uuid) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let user = sql.param(user);
    sql.push(&format!(
        r#"select value::text from user_metadata where "userId" = {user}::uuid and key = 'preferences'"#
    ));
    Ok(sql.text(db).await?.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_else(|| json!({})))
}

/// `getPreferences`.
pub async fn get(db: &mut toasty::Db, user: Uuid) -> ApiResult<Value> {
    Ok(lodash::merge(&defaults(), &stored(db, user).await?))
}

/// `updateMyPreferences`: every field sent is written over the current preferences, and what
/// differs from the defaults is stored. the answer carries anything sent, stored or not.
pub async fn update(db: &mut toasty::Db, user: Uuid, dto: PreferencesUpdate) -> ApiResult<Value> {
    let mut preferences = get(db, user).await?;
    for path in lodash::keys_deep(&dto.0, false) {
        if let Some(value) = lodash::get(&dto.0, &path) {
            lodash::set(&mut preferences, &path, value.clone());
        }
    }
    let partial = lodash::difference(&preferences, &defaults(), false);
    let mut sql = Sql::default();
    let (user, value) = (sql.param(user), sql.param(&partial));
    sql.push(&format!(
        r#"insert into user_metadata ("userId", key, value) values ({user}::uuid, 'preferences', {value}::jsonb)
          on conflict ("userId", key) do update set key = 'preferences', value = {value}::jsonb returning key"#
    ));
    sql.text(db).await?;
    Ok(preferences)
}

/// the preferences of a user who must exist, `findOrFail(..., 'User')`.
pub async fn require_user(db: &mut toasty::Db, id: Uuid, with_deleted: bool) -> ApiResult<crate::db::User> {
    crate::db::User::filter_by_id(id)
        .first()
        .exec(db)
        .await?
        .filter(|user| with_deleted || user.deleted_at.is_none())
        .ok_or_else(|| ApiError::bad_request("User not found"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_follow_gallery_key_order() {
        let keys: Vec<String> = defaults().as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys[0], "albums");
        assert_eq!(keys.last().unwrap(), "recentlyAdded");
        assert_eq!(defaults()["memories"]["types"].as_object().unwrap().len(), 12);
    }
}
