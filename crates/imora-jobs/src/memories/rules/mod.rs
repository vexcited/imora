//! gallery's `memory-rules`: each rule looks at an owner's library on a trigger day and proposes
//! memories, the engine in [`super`] decides which ones become cards.

mod birthday;
mod period;
mod person;
mod place;
mod themed;

use jiff::{Timestamp, civil::Date};
use serde_json::Value;

use imora_core::state::AppState;

/// `MemoryRuleCandidate`. no rule writes a title or subtitle, clients build them from `context`.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub rule_id: &'static str,
    pub dedupe_key: String,
    pub score: i64,
    pub asset_ids: Vec<String>,
    pub memory_at: Timestamp,
    pub context: Value,
    /// days the memory stays visible from its trigger day.
    pub visible_for_days: i64,
    /// years whose plain `on_this_day` memory of the day this card replaces.
    pub supersedes_on_this_day_years: Vec<i64>,
}

impl Candidate {
    fn new(
        rule_id: &'static str,
        dedupe_key: String,
        score: i64,
        asset_ids: Vec<String>,
        memory_at: Timestamp,
    ) -> Self {
        Self {
            rule_id,
            dedupe_key,
            score,
            asset_ids,
            memory_at,
            context: Value::Null,
            visible_for_days: 1,
            supersedes_on_this_day_years: Vec::new(),
        }
    }

    fn context(mut self, context: Value) -> Self {
        self.context = context;
        self
    }

    fn visible_for(mut self, days: i64) -> Self {
        self.visible_for_days = days;
        self
    }
}

/// `MemoryRuleContext`, with what the rules read from the config.
pub struct Context<'a> {
    pub state: &'a AppState,
    pub owner: &'a str,
    pub target: Date,
    pub config: &'a Value,
}

impl Context<'_> {
    fn year(&self) -> i64 {
        i64::from(self.target.year())
    }

    fn month(&self) -> i64 {
        i64::from(self.target.month())
    }
}

/// `toSorted` by score, highest first, then the first `count`.
fn best(mut candidates: Vec<Candidate>, count: usize) -> Vec<Candidate> {
    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.score));
    candidates.truncate(count);
    candidates
}

/// `rule.evaluate` for the rule of `key`.
pub async fn evaluate(key: &str, context: &Context<'_>) -> anyhow::Result<Vec<Candidate>> {
    match key {
        "birthday" => birthday::evaluate(context).await,
        "recent_trip" => place::recent_trip(context).await,
        "month_recap" => period::month_recap(context).await,
        "favorites_throwback" => period::favorites_throwback(context).await,
        "on_this_day_place" => place::on_this_day_place(context).await,
        "season_recap" => period::season_recap(context).await,
        "people_together" => person::people_together(context).await,
        "video_moments" => period::video_moments(context).await,
        "trip_anniversary" => place::trip_anniversary(context).await,
        "themed" => themed::evaluate(context).await,
        "person_throwback" => person::person_throwback(context).await,
        _ => Ok(Vec::new()),
    }
}
