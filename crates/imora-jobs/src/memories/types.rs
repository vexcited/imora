//! gallery's `memory-type.metadata`: the memory types, which ones the admin makes available and
//! each user turns on, and the fewest photos a generated memory of a type may keep.

use std::collections::HashSet;

use serde_json::Value;

pub struct MemoryType {
    pub key: &'static str,
    /// whether a rule generates it, `on_this_day` is the only other kind.
    pub rule: bool,
    /// `minAssets`, below it overlap reservation deletes the memory.
    pub min_assets: usize,
}

const fn rule(key: &'static str, min_assets: usize) -> MemoryType {
    MemoryType { key, rule: true, min_assets }
}

/// `MEMORY_TYPE_METADATA`, in registry order. every type is on by default.
pub const MEMORY_TYPES: [MemoryType; 12] = [
    MemoryType { key: "on_this_day", rule: false, min_assets: 3 },
    rule("birthday", 3),
    rule("recent_trip", 2),
    rule("month_recap", 8),
    rule("favorites_throwback", 3),
    rule("on_this_day_place", 3),
    rule("season_recap", 10),
    rule("people_together", 4),
    rule("video_moments", 3),
    rule("trip_anniversary", 2),
    rule("themed", 5),
    rule("person_throwback", 4),
];

pub fn metadata(key: &str) -> Option<&'static MemoryType> {
    MEMORY_TYPES.iter().find(|meta| meta.key == key)
}

/// `getAdminAvailableMemoryTypeKeys`: an explicit `types[key]`, then the legacy `birthday` and
/// `recentTrips` switches, then the default.
pub fn available(memories: &Value) -> HashSet<&'static str> {
    MEMORY_TYPES
        .iter()
        .filter(|meta| {
            if let Some(explicit) = memories["types"].get(meta.key).filter(|v| !v.is_null()) {
                return js_truthy(explicit);
            }
            let legacy = match meta.key {
                "birthday" => &memories["birthday"],
                "recent_trip" => &memories["recentTrips"],
                _ => &Value::Null,
            };
            if !legacy.is_null() {
                return js_truthy(legacy);
            }
            true
        })
        .map(|meta| meta.key)
        .collect()
}

/// `isMemoryTypeEnabledForUser`: the user's `memories.types` override, else the default.
pub fn enabled_for_user(user_types: &Value, key: &str) -> bool {
    match user_types.get(key) {
        Some(value) if !value.is_null() => js_truthy(value),
        _ => metadata(key).is_some(),
    }
}

/// `getMemoryTypeKeyForMemory`: the type key of a stored memory.
pub fn key_for_memory<'a>(kind: &str, data: &'a Value) -> Option<&'a str> {
    match kind {
        "on_this_day" => Some("on_this_day"),
        "rule" => data["ruleId"].as_str(),
        _ => None,
    }
}

/// `getMemoryTypeFloor`, zero for an unknown key.
pub fn floor(key: Option<&str>) -> usize {
    key.and_then(metadata).map_or(0, |meta| meta.min_assets)
}

/// `isMemoryTypeVisible`: saved memories and unknown types always show.
pub fn visible(kind: &str, data: &Value, saved: bool, available: &HashSet<&str>, user_types: &Value) -> bool {
    if saved {
        return true;
    }
    let Some(key) = key_for_memory(kind, data).filter(|key| metadata(key).is_some()) else {
        return true;
    };
    available.contains(key) && enabled_for_user(user_types, key)
}

fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn explicit_types_win_over_the_legacy_switches() {
        let memories =
            json!({ "birthday": false, "recentTrips": false, "types": { "recent_trip": true, "themed": false } });
        let available = available(&memories);
        assert!(!available.contains("birthday"));
        assert!(available.contains("recent_trip"));
        assert!(!available.contains("themed"));
        assert!(available.contains("on_this_day"));
        assert_eq!(super::available(&json!({ "types": {} })).len(), 12);
    }

    #[test]
    fn users_override_the_defaults() {
        let types = json!({ "birthday": false });
        assert!(!enabled_for_user(&types, "birthday"));
        assert!(enabled_for_user(&types, "themed"));
        assert!(!enabled_for_user(&types, "unknown"));
    }

    #[test]
    fn floors_and_keys_follow_the_registry() {
        assert_eq!(floor(Some("month_recap")), 8);
        assert_eq!(floor(Some("gone")), 0);
        assert_eq!(floor(None), 0);
        assert_eq!(key_for_memory("rule", &json!({ "ruleId": "themed" })), Some("themed"));
        assert_eq!(key_for_memory("on_this_day", &json!({ "year": 2020 })), Some("on_this_day"));
        assert_eq!(key_for_memory("rule", &json!({ "ruleId": 3 })), None);
    }

    #[test]
    fn saved_and_unknown_memories_stay_visible() {
        let available: HashSet<&str> = ["on_this_day"].into();
        let off = json!({ "on_this_day": false });
        assert!(!visible("on_this_day", &json!({}), false, &available, &off));
        assert!(visible("on_this_day", &json!({}), true, &available, &off));
        assert!(visible("rule", &json!({ "ruleId": "gone" }), false, &available, &off));
        assert!(!visible("rule", &json!({ "ruleId": "themed" }), false, &available, &json!({})));
    }
}
