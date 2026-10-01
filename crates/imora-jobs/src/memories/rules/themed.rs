//! gallery's `ThemedMemoryRule` and `MemoryThemeSearchAdapter`, "Sunsets from 2023": a clip theme
//! of the month found again in a past year through smart search, on the 22nd.

use jiff::{SignedDuration, civil::date};
use serde_json::json;

use super::{Candidate, Context, best};
use crate::memories::{
    curation::{median_time, recency_bonus, sample_by_time},
    day, queries,
};

/// `THEMES`: a key and its clip prompt.
const THEMES: [(&str, &str); 6] = [
    ("sunset", "a beautiful sunset"),
    ("beach", "a beach with sand and ocean"),
    ("food", "a plate of food at a meal"),
    ("mountains", "mountains and hiking trails"),
    ("snow", "a snowy winter landscape"),
    ("city_night", "a city skyline at night"),
];

/// `themeForMonth`.
fn theme_for_month(month: i64) -> (&'static str, &'static str) {
    THEMES[((month - 1) % THEMES.len() as i64) as usize]
}

/// `SEARCH_WINDOW_MARGIN_DAYS`: the search filters on the file date, not the local one.
const SEARCH_WINDOW_MARGIN: SignedDuration = SignedDuration::from_hours(2 * 24);

/// `resolveEmbedding`: none when smart search is off or the text cannot be encoded.
async fn resolve_embedding(context: &Context<'_>, key: &str, query: &str) -> Option<String> {
    let ml = &context.config["machineLearning"];
    if ml["enabled"] != true || ml["clip"]["enabled"] != true {
        return None;
    }
    let urls: Vec<String> =
        ml["urls"].as_array().into_iter().flatten().filter_map(|url| url.as_str().map(str::to_owned)).collect();
    let model = ml["clip"]["modelName"].as_str().unwrap_or_default();
    match context.state.machine_learning.encode_text(&urls, model, query, None).await {
        Ok(embedding) => Some(embedding),
        Err(error) => {
            tracing::warn!("Failed to resolve theme embedding for \"{key}\": {}", error.message);
            None
        }
    }
}

pub async fn evaluate(context: &Context<'_>) -> anyhow::Result<Vec<Candidate>> {
    if context.target.day() != 22 {
        return Ok(Vec::new());
    }
    let (theme, query) = theme_for_month(context.month());
    let Some(embedding) = resolve_embedding(context, theme, query).await else { return Ok(Vec::new()) };
    let max_distance = context.config["memories"]["themeMaxDistance"].as_f64().unwrap_or(0.75);

    let mut candidates = Vec::new();
    for year in (context.year() - 3..context.year()).rev() {
        let first = date(year as i16, 1, 1);
        let last = date(year as i16, 12, 31);
        let assets = queries::theme_search(
            context.state,
            context.owner,
            &embedding,
            day::start(first) - SEARCH_WINDOW_MARGIN,
            day::end(last) + SEARCH_WINDOW_MARGIN,
            max_distance,
            40,
        )
        .await?;
        let filtered: Vec<_> =
            assets.into_iter().filter(|asset| i64::from(day::utc_day(asset.local).year()) == year).collect();
        if filtered.len() < 8 {
            continue;
        }
        let count = filtered.len() as i64;
        candidates.push(
            Candidate::new(
                "themed",
                format!("themed:{theme}:{year}"),
                70 + count.min(25) + recency_bonus(year, context.year()),
                sample_by_time(&filtered, 16),
                median_time(&filtered),
            )
            .visible_for(5)
            .context(json!({ "year": year, "theme": theme, "count": count })),
        );
    }
    Ok(best(candidates, 3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_rotate_by_month() {
        assert_eq!(theme_for_month(1).0, "sunset");
        assert_eq!(theme_for_month(6).0, "city_night");
        assert_eq!(theme_for_month(7).0, "sunset");
        assert_eq!(theme_for_month(12).0, "city_night");
        assert_eq!(theme_for_month(9), ("food", "a plate of food at a meal"));
    }
}
