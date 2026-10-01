//! the rules that recap a calendar period of a past year: `month_recap`, `favorites_throwback`,
//! `season_recap` and `video_moments`.

use jiff::civil::Date;
use serde_json::json;

use super::{Candidate, Context, best};
use crate::memories::{
    curation::{
        group_by, median_time, pick_evenly_spaced, recency_bonus, sample_by_time, season_months, season_starting_on,
        season_year_of,
    },
    day,
    queries::{self, Period, PeriodAsset},
};

fn by_year(assets: Vec<PeriodAsset>, target: Date) -> Vec<(i64, Vec<PeriodAsset>)> {
    let year = i64::from(target.year());
    group_by(assets.into_iter().filter(|asset| asset.year < year), |asset| asset.year)
}

async fn period(
    context: &Context<'_>,
    months: &[i64],
    favorites_only: bool,
    videos_only: bool,
) -> anyhow::Result<Vec<PeriodAsset>> {
    let period = Period { months, day: None, favorites_only, videos_only, taken_before: day::end(context.target) };
    queries::assets_for_period(context.state, context.owner, period).await
}

/// `MonthRecapMemoryRule`, "July 2023" on the first of the month.
pub async fn month_recap(context: &Context<'_>) -> anyhow::Result<Vec<Candidate>> {
    if context.target.day() != 1 {
        return Ok(Vec::new());
    }
    let assets = period(context, &[context.month()], false, false).await?;
    Ok(month_recap_candidates(context.target, assets))
}

fn month_recap_candidates(target: Date, assets: Vec<PeriodAsset>) -> Vec<Candidate> {
    let month = i64::from(target.month());
    let candidates = by_year(assets, target)
        .into_iter()
        .filter(|(_, assets)| assets.len() >= 10)
        .map(|(year, assets)| {
            let count = assets.len() as i64;
            Candidate::new(
                "month_recap",
                format!("month_recap:{year}-{month:02}"),
                80 + count.min(30) + recency_bonus(year, i64::from(target.year())),
                sample_by_time(&assets, 24),
                median_time(&assets),
            )
            .context(json!({ "year": year, "month": month, "count": count }))
            .visible_for(7)
        })
        .collect();
    best(candidates, 3)
}

/// `FavoritesThrowbackMemoryRule`, favorited photos of this month in a past year, on the 15th.
pub async fn favorites_throwback(context: &Context<'_>) -> anyhow::Result<Vec<Candidate>> {
    if context.target.day() != 15 {
        return Ok(Vec::new());
    }
    let assets = period(context, &[context.month()], true, false).await?;
    Ok(favorites_throwback_candidates(context.target, assets))
}

fn favorites_throwback_candidates(target: Date, assets: Vec<PeriodAsset>) -> Vec<Candidate> {
    let month = i64::from(target.month());
    let candidates = by_year(assets, target)
        .into_iter()
        .filter(|(_, assets)| assets.len() >= 4)
        .map(|(year, assets)| {
            let count = assets.len() as i64;
            Candidate::new(
                "favorites_throwback",
                format!("favorites_throwback:{year}-{month:02}"),
                200 + count.min(20) * 3 + recency_bonus(year, i64::from(target.year())),
                sample_by_time(&assets, 12),
                median_time(&assets),
            )
            .context(json!({ "year": year, "month": month, "count": count }))
            .visible_for(7)
        })
        .collect();
    best(candidates, 3)
}

/// `SeasonRecapMemoryRule`, "Summer 2024" on the day a season starts.
pub async fn season_recap(context: &Context<'_>) -> anyhow::Result<Vec<Candidate>> {
    let Some(season) = season_starting_on(context.target) else { return Ok(Vec::new()) };
    let assets = period(context, season_months(season), false, false).await?;
    Ok(season_recap_candidates(context.target, season, assets))
}

fn season_recap_candidates(target: Date, season: &str, assets: Vec<PeriodAsset>) -> Vec<Candidate> {
    let current = season_year_of(i64::from(target.month()), i64::from(target.year()));
    let season_year = |asset: &PeriodAsset| season_year_of(i64::from(day::utc_day(asset.local).month()), asset.year);
    let groups = group_by(assets.into_iter().filter(|asset| season_year(asset) < current), season_year);
    let candidates = groups
        .into_iter()
        .filter(|(_, assets)| assets.len() >= 15)
        .map(|(season_year, assets)| {
            let count = assets.len() as i64;
            Candidate::new(
                "season_recap",
                format!("season_recap:{season_year}-{season}"),
                90 + count.min(40) + recency_bonus(season_year, i64::from(target.year())),
                sample_by_time(&assets, 30),
                median_time(&assets),
            )
            .context(json!({ "seasonYear": season_year, "season": season, "count": count }))
            .visible_for(10)
        })
        .collect();
    best(candidates, 2)
}

/// `VideoMomentsMemoryRule`, videos of 3 seconds to 3 minutes from this month, on the 8th.
pub async fn video_moments(context: &Context<'_>) -> anyhow::Result<Vec<Candidate>> {
    if context.target.day() != 8 {
        return Ok(Vec::new());
    }
    let assets = period(context, &[context.month()], false, true).await?;
    Ok(video_moments_candidates(context.target, assets))
}

fn video_moments_candidates(target: Date, assets: Vec<PeriodAsset>) -> Vec<Candidate> {
    const CAP: usize = 8;
    let month = i64::from(target.month());
    let in_band = |asset: &PeriodAsset| asset.duration.is_some_and(|duration| (3000..=180_000).contains(&duration));
    let candidates = by_year(assets.into_iter().filter(in_band).collect(), target)
        .into_iter()
        .filter(|(_, survivors)| survivors.len() >= 3)
        .map(|(year, survivors)| {
            let count = survivors.len() as i64;
            let (mut favourites, mut others): (Vec<PeriodAsset>, Vec<PeriodAsset>) =
                survivors.into_iter().partition(|asset| asset.is_favorite);
            favourites.sort_by_key(|asset| asset.local);
            others.sort_by_key(|asset| asset.local);
            let favorite_count = favourites.len() as i64;
            let mut selected = if favourites.len() >= CAP {
                pick_evenly_spaced(&favourites, CAP as i64)
            } else {
                let rest = pick_evenly_spaced(&others, (CAP - favourites.len()) as i64);
                favourites.into_iter().chain(rest).collect()
            };
            selected.sort_by_key(|asset| asset.local);
            Candidate::new(
                "video_moments",
                format!("video_moments:{year}-{month:02}"),
                60 + count.min(15) * 2 + favorite_count.min(10) * 3 + recency_bonus(year, i64::from(target.year())),
                selected.iter().map(|asset| asset.id.clone()).collect(),
                median_time(&selected),
            )
            .context(json!({ "year": year, "month": month, "count": count, "favoriteCount": favorite_count }))
            .visible_for(5)
        })
        .collect();
    best(candidates, 3)
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn asset(id: &str, iso: &str) -> PeriodAsset {
        let local = day::parse_iso(iso).unwrap();
        PeriodAsset {
            id: id.into(),
            local,
            year: i64::from(day::utc_day(local).year()),
            country: None,
            city: None,
            is_favorite: false,
            duration: None,
        }
    }

    /// `count` assets a day apart from `start`.
    fn days(prefix: &str, count: usize, start: &str) -> Vec<PeriodAsset> {
        let first = day::utc_day(day::parse_iso(start).unwrap());
        (0..count)
            .map(|i| {
                asset(
                    &format!("{prefix}{i}"),
                    &imora_js::iso(day::start(day::plus_days(first, i as i64)) + jiff::SignedDuration::from_hours(12)),
                )
            })
            .collect()
    }

    #[test]
    fn month_recap_keeps_past_years_with_enough_photos() {
        let mut assets = days("a", 12, "2023-07-01T00:00:00Z");
        assets.extend(days("b", 9, "2024-07-01T00:00:00Z"));
        assets.extend(days("c", 20, "2026-07-01T00:00:00Z"));
        let candidates = month_recap_candidates(date(2026, 7, 1), assets);
        assert_eq!(candidates.len(), 1);
        let candidate = &candidates[0];
        assert_eq!(candidate.dedupe_key, "month_recap:2023-07");
        assert_eq!(candidate.score, 80 + 12 + 7);
        assert_eq!(candidate.asset_ids.len(), 12);
        assert_eq!(imora_js::iso(candidate.memory_at), "2023-07-06T12:00:00.000Z");
        assert_eq!(candidate.context, json!({ "year": 2023, "month": 7, "count": 12 }));
        assert_eq!(candidate.visible_for_days, 7);
    }

    #[test]
    fn month_recap_caps_at_three_years_by_score() {
        let mut assets = Vec::new();
        for (index, year) in [2018, 2020, 2022, 2024].iter().enumerate() {
            assets.extend(days(&format!("y{index}-"), 10 + index, &format!("{year}-03-01T00:00:00Z")));
        }
        let keys: Vec<String> =
            month_recap_candidates(date(2026, 3, 1), assets).into_iter().map(|c| c.dedupe_key).collect();
        assert_eq!(keys, ["month_recap:2024-03", "month_recap:2022-03", "month_recap:2020-03"]);
    }

    #[test]
    fn favorites_throwback_needs_four_favorites() {
        let candidates = favorites_throwback_candidates(date(2026, 7, 15), days("f", 4, "2025-07-01T00:00:00Z"));
        assert_eq!(candidates[0].dedupe_key, "favorites_throwback:2025-07");
        assert_eq!(candidates[0].score, 200 + 4 * 3 + 9);
        assert!(favorites_throwback_candidates(date(2026, 7, 15), days("f", 3, "2025-07-01T00:00:00Z")).is_empty());
    }

    #[test]
    fn season_recap_puts_january_in_the_winter_before() {
        let mut assets = days("d", 5, "2024-12-20T00:00:00Z");
        assets.extend(days("j", 12, "2025-01-10T00:00:00Z"));
        assets.extend(days("now", 20, "2025-12-02T00:00:00Z"));
        let candidates = season_recap_candidates(date(2025, 12, 1), "winter", assets);
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].dedupe_key, "season_recap:2024-winter");
        assert_eq!(candidates[0].context, json!({ "seasonYear": 2024, "season": "winter", "count": 17 }));
        assert_eq!(candidates[0].score, 90 + 17 + 9);
        assert_eq!(candidates[0].visible_for_days, 10);
    }

    #[test]
    fn video_moments_prefers_favorites_in_the_duration_band() {
        let mut assets = days("v", 12, "2024-05-01T00:00:00Z");
        for (index, asset) in assets.iter_mut().enumerate() {
            asset.duration = Some(if index == 0 { 2000 } else { 10_000 });
            asset.is_favorite = index >= 9;
        }
        let candidates = video_moments_candidates(date(2026, 5, 8), assets);
        let candidate = &candidates[0];
        assert_eq!(candidate.dedupe_key, "video_moments:2024-05");
        assert_eq!(candidate.context, json!({ "year": 2024, "month": 5, "count": 11, "favoriteCount": 3 }));
        assert_eq!(candidate.score, 60 + 11 * 2 + 3 * 3 + 8);
        assert_eq!(candidate.asset_ids.len(), 8);
        assert!(["v9", "v10", "v11"].iter().all(|id| candidate.asset_ids.contains(&(*id).to_string())));
        assert!(!candidate.asset_ids.contains(&"v0".to_string()));
    }
}
