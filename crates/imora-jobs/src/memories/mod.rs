//! gallery's `MemoryService.onMemoriesCreate` and `onMemoriesCleanup`, the `MemoryGenerate` and
//! `MemoryCleanup` jobs. the plain "N years ago" memories are made a few days ahead, the rule
//! memories day by day up to today, then every day's memories are made to share no photo.

mod curation;
mod day;
mod queries;
mod reservation;
mod rules;
mod trip;
mod types;

use std::collections::{HashMap, HashSet};

use jiff::civil::Date;
use serde_json::{Map, Value, json};

use super::{db, worker::JobStatus};
use imora_core::state::AppState;
use queries::{NewMemory, OverlapRow, User};
use reservation::Reservable;
use rules::Candidate;

/// `DatabaseLock.MemoryCreation`.
const LOCK: i64 = 777;
/// how many days around today get their plain memories.
const DAYS: i64 = 3;
/// `RULE_DAILY_LIMIT`: rule memories visible on one day.
const RULE_DAILY_LIMIT: i64 = 6;
/// claim order bands, type always outranks score.
const RANK_UNMANAGED: f64 = 2_000_000.0;
const RANK_RULE: f64 = 1_000_000.0;
const RANK_ON_THIS_DAY: f64 = 0.0;

/// what the admin and each user turned on.
struct Enabled {
    available: HashSet<&'static str>,
    /// per user, their `memories.types`.
    user_types: HashMap<String, Value>,
}

impl Enabled {
    fn types(&self, owner: &str) -> &Value {
        self.user_types.get(owner).unwrap_or(&Value::Null)
    }

    fn rule_keys(&self, owner: &str) -> Vec<&'static str> {
        types::MEMORY_TYPES
            .iter()
            .filter(|meta| meta.rule && self.available.contains(meta.key))
            .filter(|meta| types::enabled_for_user(self.types(owner), meta.key))
            .map(|meta| meta.key)
            .collect()
    }

    fn visible(&self, owner: &str, row: &OverlapRow) -> bool {
        types::visible(&row.kind, &row.data, row.saved, &self.available, self.types(owner))
    }
}

/// `MemoryGenerate`.
pub async fn generate(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    let users = queries::users(&state).await?;
    let config = db::config(&state).await?;
    let enabled = Enabled {
        available: types::available(&config["memories"]),
        user_types: users.iter().map(|user| (user.id.clone(), user.types.clone())).collect(),
    };
    db::with_lock(&state, LOCK, run(&state, &config, &users, &enabled)).await?;
    Ok(JobStatus::None)
}

/// a `MemoriesState` date, `None` when luxon would find it invalid.
fn state_day(state: &Map<String, Value>, key: &str) -> Option<Option<jiff::Timestamp>> {
    match state.get(key) {
        Some(Value::String(text)) if !text.is_empty() => Some(day::parse_iso(text)),
        _ => None,
    }
}

async fn run(state: &AppState, config: &Value, users: &[User], enabled: &Enabled) -> anyhow::Result<()> {
    let mut next = match queries::state_get(state).await? {
        Some(Value::Object(stored)) => stored,
        _ => Map::new(),
    };
    let today = day::today();
    let start = day::plus_days(today, -DAYS);
    let last_on_this_day = state_day(&next, "lastOnThisDayDate").unwrap_or(Some(day::start(start)));

    let on_this_day_users: Vec<&User> = if enabled.available.contains("on_this_day") {
        users.iter().filter(|user| types::enabled_for_user(enabled.types(&user.id), "on_this_day")).collect()
    } else {
        Vec::new()
    };
    for offset in 0..=DAYS * 2 {
        let target = day::plus_days(start, offset);
        if last_on_this_day.is_some_and(|last| last >= day::start(target)) {
            continue;
        }
        tracing::info!("Creating memories for {}", day::iso(target));
        let mut failure = None;
        for owner in &on_this_day_users {
            if let Err(error) = create_on_this_day(state, &owner.id, target).await {
                failure.get_or_insert(error);
            }
        }
        if let Some(error) = failure {
            tracing::error!("Failed to create memories for {}: {error}", day::iso(target));
        }
        // saved even after an error, so the day is not made twice.
        next.insert("lastOnThisDayDate".into(), day::iso(target).into());
        queries::state_set(state, &Value::Object(next.clone())).await?;
    }

    // an invalid cursor makes luxon's loop run no day at all. one read back from the state is in
    // luxon's system zone, which prints its offset.
    let stored_rule_day = state_day(&next, "lastRuleDate");
    let first_rule_day = match stored_rule_day {
        Some(last) => last.map(|last| day::plus_days(day::utc_day(last), 1)),
        None => Some(today),
    };
    let rule_iso = if stored_rule_day.is_some() { day::iso_local } else { day::iso };
    let mut target = first_rule_day.unwrap_or(day::plus_days(today, 1));
    while target <= today {
        tracing::info!("Creating rule memories for {}", rule_iso(target));
        let mut failure = None;
        for owner in users {
            if let Err(error) =
                create_rule_memories(state, config, &owner.id, target, &enabled.rule_keys(&owner.id)).await
            {
                failure.get_or_insert(error);
            }
        }
        match failure {
            None => {
                next.insert("lastRuleDate".into(), rule_iso(target).into());
                queries::state_set(state, &Value::Object(next.clone())).await?;
            }
            Some(error) => tracing::error!("Failed to create rule memories for {}: {error}", rule_iso(target)),
        }
        target = day::plus_days(target, 1);
    }

    let owners: Vec<&str> = users.iter().map(|user| user.id.as_str()).collect();
    if let Err(error) = backfill_overlap(state, &owners, today, &mut next, enabled).await {
        tracing::error!("Failed to backfill memory overlap: {error}");
    }

    let reconcile_to = day::plus_days(today, DAYS);
    for owner in &owners {
        if let Err(error) = reconcile_overlap(state, owner, today, reconcile_to, enabled).await {
            tracing::error!("Failed to reconcile memory overlap for {owner}: {error}");
        }
    }
    Ok(())
}

/// `createOnThisDayMemories`: a memory per past year with photos taken on this day.
async fn create_on_this_day(state: &AppState, owner: &str, target: Date) -> anyhow::Result<()> {
    let (year, month, day_of_month) = (i64::from(target.year()), i64::from(target.month()), i64::from(target.day()));
    for (memory_year, asset_ids) in queries::by_day_of_year(state, owner, year, month, day_of_month).await? {
        let memory = NewMemory {
            owner,
            kind: "on_this_day",
            data: json!({ "year": memory_year }),
            memory_at: day::iso(day::set_year(target, memory_year as i16)),
            show_at: day::iso(target),
            hide_at: imora_js::iso(day::end(target)),
        };
        queries::create(state, memory, &asset_ids).await?;
    }
    Ok(())
}

/// `createRuleMemories`: the best candidates of the enabled rules, up to the daily limit.
async fn create_rule_memories(
    state: &AppState,
    config: &Value,
    owner: &str,
    target: Date,
    rule_keys: &[&'static str],
) -> anyhow::Result<()> {
    let existing = queries::rule_memories_visible(state, owner, day::start(target)).await?;
    let remaining = (RULE_DAILY_LIMIT - existing).max(0);
    if remaining == 0 {
        return Ok(());
    }

    let show_at = day::start(target);
    let mut candidates = evaluate_rules(state, config, owner, target, rule_keys).await;
    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.score));

    let mut seen_dedupe_keys: HashSet<String> = HashSet::new();
    // a multi day rule takes at most one slot per trigger day.
    let mut inserted_multi_day: HashSet<&str> = HashSet::new();
    let mut inserted = 0;
    for candidate in candidates {
        if inserted >= remaining {
            break;
        }
        if !seen_dedupe_keys.insert(candidate.dedupe_key.clone()) {
            continue;
        }
        let multi_day = candidate.visible_for_days > 1;
        // birthdays are not recaps: two people born on the same day each get their card.
        if multi_day && candidate.rule_id != "birthday" && inserted_multi_day.contains(candidate.rule_id) {
            continue;
        }
        if queries::has_rule_memory(state, owner, candidate.rule_id, &candidate.dedupe_key).await? {
            continue;
        }

        let hide_at = day::end(day::plus_days(target, candidate.visible_for_days.max(1) - 1));
        let memory = NewMemory {
            owner,
            kind: "rule",
            data: rule_data(&candidate),
            memory_at: imora_js::iso(candidate.memory_at),
            show_at: imora_js::iso(show_at),
            hide_at: imora_js::iso(hide_at),
        };
        queries::create(state, memory, &candidate.asset_ids).await?;
        // the card stands in for those years' plain memories of the day.
        for year in &candidate.supersedes_on_this_day_years {
            queries::delete_on_this_day(state, owner, *year, show_at).await?;
        }
        if multi_day {
            inserted_multi_day.insert(candidate.rule_id);
        }
        inserted += 1;
    }
    Ok(())
}

/// `RuleMemoryData`.
fn rule_data(candidate: &Candidate) -> Value {
    let mut data = json!({
        "ruleId": candidate.rule_id,
        "dedupeKey": candidate.dedupe_key,
        "score": candidate.score,
    });
    if !candidate.context.is_null() {
        data["context"] = candidate.context.clone();
    }
    data
}

/// `evaluateRuleCandidates`: a failing rule is logged and skipped.
async fn evaluate_rules(
    state: &AppState,
    config: &Value,
    owner: &str,
    target: Date,
    rule_keys: &[&'static str],
) -> Vec<Candidate> {
    let context = rules::Context { state, owner, target, config };
    let mut candidates = Vec::new();
    for key in rule_keys {
        match rules::evaluate(key, &context).await {
            Ok(found) => candidates.extend(found),
            Err(error) => {
                tracing::error!("Failed to evaluate memory rule {key} for {owner} on {}: {error}", day::iso(target))
            }
        }
    }
    candidates
}

/// `backfillMemoryOverlap`: the overlap of every day since the oldest memory is reconciled once,
/// resumable through `overlapBackfilledAt`.
async fn backfill_overlap(
    state: &AppState,
    owners: &[&str],
    today: Date,
    next: &mut Map<String, Value>,
    enabled: &Enabled,
) -> anyhow::Result<()> {
    let backfilled = state_day(next, "overlapBackfilledAt");
    if let Some(done) = backfilled
        && done.is_some_and(|done| day::utc_day(done) >= today)
    {
        return Ok(());
    }

    let Some(oldest) = queries::oldest_memory_date(state).await? else {
        next.insert("overlapBackfilledAt".into(), day::iso(today).into());
        return queries::state_set(state, &Value::Object(next.clone())).await;
    };

    let start = match backfilled {
        Some(Some(done)) => day::plus_days(day::utc_day(done), 1),
        // luxon's invalid date never reaches today.
        Some(None) => return Ok(()),
        None => day::utc_day(oldest),
    };
    let mut target = start;
    while target <= today {
        for owner in owners {
            if let Err(error) = reconcile_overlap(state, owner, target, target, enabled).await {
                tracing::error!("Failed to backfill memory overlap for {owner} on {}: {error}", day::iso(target));
            }
        }
        next.insert("overlapBackfilledAt".into(), day::iso(target).into());
        queries::state_set(state, &Value::Object(next.clone())).await?;
        target = day::plus_days(target, 1);
    }
    Ok(())
}

/// `isVisibleOn`.
fn is_visible_on(row: &OverlapRow, target: Date) -> bool {
    row.show_at.is_none_or(|show| show <= day::end(target)) && row.hide_at.is_none_or(|hide| hide >= day::start(target))
}

/// `toReservable`: only a memory this job generated may be stripped or deleted, any other one
/// still claims its photos.
fn to_reservable(row: &OverlapRow, stripped: &HashMap<String, HashSet<String>>) -> Reservable {
    let key = types::key_for_memory(&row.kind, &row.data);
    let known = key.and_then(types::metadata).is_some();
    let managed = !row.saved && row.show_at.is_some() && row.hide_at.is_some() && known;
    let already = stripped.get(&row.id);
    let asset_ids = row.assets.iter().filter(|id| already.is_none_or(|set| !set.contains(*id))).cloned().collect();
    let score = row.data["score"].as_f64().filter(|score| score.is_finite()).unwrap_or(0.0);
    let priority = match (managed, row.kind.as_str()) {
        (false, _) => RANK_UNMANAGED,
        (true, "rule") => RANK_RULE + score,
        (true, _) => RANK_ON_THIS_DAY,
    };
    Reservable { id: row.id.clone(), asset_ids, managed, floor: types::floor(key), priority }
}

/// `reconcileMemoryOverlap`: on every day of the window no photo shows in two of the owner's
/// memories, and a generated memory left under its floor is deleted.
async fn reconcile_overlap(
    state: &AppState,
    owner: &str,
    from: Date,
    to: Date,
    enabled: &Enabled,
) -> anyhow::Result<()> {
    let rows: Vec<OverlapRow> = queries::overlap_rows(state, owner, day::start(from), day::end(to))
        .await?
        .into_iter()
        .filter(|row| enabled.visible(owner, row))
        .collect();
    if rows.is_empty() {
        return Ok(());
    }

    let mut stripped: HashMap<String, HashSet<String>> = HashMap::new();
    // in the order gallery's map and set iterate, the order they were first touched.
    let mut stripped_order: Vec<String> = Vec::new();
    let mut removed: Vec<String> = Vec::new();
    let mut target = from;
    while target <= to {
        let visible: Vec<Reservable> = rows
            .iter()
            .filter(|row| !removed.contains(&row.id) && is_visible_on(row, target))
            .map(|row| to_reservable(row, &stripped))
            .collect();
        if !visible.is_empty() {
            let plan = reservation::plan(&visible);
            for (memory, asset_ids) in plan.strip {
                if !stripped.contains_key(&memory) {
                    stripped_order.push(memory.clone());
                }
                stripped.entry(memory).or_default().extend(asset_ids);
            }
            for id in plan.remove {
                if !removed.contains(&id) {
                    removed.push(id);
                }
            }
        }
        target = day::plus_days(target, 1);
    }

    for id in &removed {
        stripped.remove(id);
        queries::delete(state, id).await?;
    }
    for id in stripped_order {
        if let Some(asset_ids) = stripped.get(&id) {
            queries::remove_asset_ids(state, &id, &asset_ids.iter().cloned().collect::<Vec<_>>()).await?;
        }
    }
    Ok(())
}

/// `MemoryCleanup`.
pub async fn cleanup(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    let retention_days = config["memories"]["retentionDays"].as_i64().unwrap_or(365);
    queries::cleanup(&state, retention_days).await?;
    Ok(JobStatus::None)
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn row(id: &str, kind: &str, data: Value, show: Option<Date>, hide: Option<Date>, assets: &[&str]) -> OverlapRow {
        OverlapRow {
            id: id.into(),
            kind: kind.into(),
            data,
            saved: false,
            show_at: show.map(day::start),
            hide_at: hide.map(day::end),
            assets: assets.iter().map(|a| (*a).into()).collect(),
        }
    }

    #[test]
    fn a_birthday_card_shows_from_its_trigger_day_through_the_birthday() {
        let trigger = date(2026, 2, 25);
        let hide_at = day::end(day::plus_days(trigger, 4 - 1));
        assert_eq!(imora_js::iso(hide_at), "2026-02-28T23:59:59.999Z");
        let card = row("b", "rule", json!({ "ruleId": "birthday" }), Some(trigger), Some(date(2026, 2, 28)), &[]);
        for offset in 0..4 {
            assert!(is_visible_on(&card, day::plus_days(trigger, offset)));
        }
        assert!(!is_visible_on(&card, day::plus_days(trigger, -1)));
        assert!(!is_visible_on(&card, day::plus_days(trigger, 4)));
    }

    #[test]
    fn reservable_memories_follow_their_type() {
        let today = Some(date(2026, 10, 1));
        let rule = to_reservable(
            &row("r", "rule", json!({ "ruleId": "birthday", "score": 342 }), today, today, &["1"]),
            &HashMap::new(),
        );
        assert!(rule.managed);
        assert_eq!((rule.priority, rule.floor), (RANK_RULE + 342.0, 3));

        let plain = to_reservable(
            &row("o", "on_this_day", json!({ "year": 2020 }), today, today, &["1", "2"]),
            &HashMap::new(),
        );
        assert_eq!((plain.priority, plain.floor, plain.managed), (RANK_ON_THIS_DAY, 3, true));

        let made_by_hand = to_reservable(&row("h", "on_this_day", json!({}), None, today, &["1"]), &HashMap::new());
        assert_eq!((made_by_hand.priority, made_by_hand.managed), (RANK_UNMANAGED, false));

        let gone = to_reservable(
            &row("g", "rule", json!({ "ruleId": "gone", "score": "x" }), today, today, &[]),
            &HashMap::new(),
        );
        assert_eq!((gone.priority, gone.floor, gone.managed), (RANK_UNMANAGED, 0, false));

        let stripped = HashMap::from([("o".to_string(), HashSet::from(["1".to_string()]))]);
        let rest =
            to_reservable(&row("o", "on_this_day", json!({ "year": 2020 }), today, today, &["1", "2"]), &stripped);
        assert_eq!(rest.asset_ids, ["2"]);
    }

    #[test]
    fn rule_data_leaves_out_what_a_rule_does_not_set() {
        let candidate = Candidate {
            rule_id: "month_recap",
            dedupe_key: "month_recap:2023-07".into(),
            score: 99,
            asset_ids: vec![],
            memory_at: jiff::Timestamp::UNIX_EPOCH,
            context: json!({ "year": 2023 }),
            visible_for_days: 7,
            supersedes_on_this_day_years: vec![],
        };
        assert_eq!(
            rule_data(&candidate),
            json!({ "ruleId": "month_recap", "dedupeKey": "month_recap:2023-07", "score": 99, "context": { "year": 2023 } })
        );
    }
}
