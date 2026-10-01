//! the rules about places: `on_this_day_place`, `recent_trip` and `trip_anniversary`.

use jiff::civil::Date;
use serde_json::{Value, json};

use super::{Candidate, Context, best};
use crate::memories::{
    curation::{dominant_by, group_by, recency_bonus, sample_across_groups},
    day,
    queries::{self, Period, PeriodAsset},
    trip::{Cluster, curate_trip_assets, find_trip_starting_on, infer_home, is_away_from_home, place_key},
};

/// a usable place needs a city that is not blank.
fn has_city(asset: &PeriodAsset) -> bool {
    asset.city.as_deref().is_some_and(|city| !imora_js::trim(city).is_empty())
}

fn asset_place(asset: &PeriodAsset) -> String {
    place_key(asset.country.as_deref(), asset.city.as_deref())
}

/// `placeLabel`: "city, country", or the country alone.
fn place_label(cluster: &Cluster) -> Value {
    match (cluster.city.as_deref().filter(|city| !city.is_empty()), cluster.country.as_deref()) {
        (Some(city), Some(country)) => format!("{city}, {country}").into(),
        (Some(city), None) => format!("{city}, null").into(),
        (None, country) => country.into(),
    }
}

async fn assets_on_this_day(context: &Context<'_>) -> anyhow::Result<Vec<PeriodAsset>> {
    let period = Period {
        months: &[context.month()],
        day: Some(i64::from(context.target.day())),
        favorites_only: false,
        videos_only: false,
        taken_before: day::end(context.target),
    };
    queries::assets_for_period(context.state, context.owner, period).await
}

/// `OnThisDayPlaceMemoryRule`, "On this day in Lisbon": a place that held this date in two or
/// more past years.
pub async fn on_this_day_place(context: &Context<'_>) -> anyhow::Result<Vec<Candidate>> {
    let assets = assets_on_this_day(context).await?;
    Ok(on_this_day_place_candidates(context.target, assets))
}

/// `ContributingYear`.
struct Contributing {
    year: i64,
    city: Option<String>,
    country: Option<String>,
    assets: Vec<PeriodAsset>,
    day_coverage: f64,
}

fn on_this_day_place_candidates(target: Date, assets: Vec<PeriodAsset>) -> Vec<Candidate> {
    let target_year = i64::from(target.year());
    let by_year = group_by(assets.into_iter().filter(|asset| asset.year < target_year), |asset| asset.year);

    // a year counts for the one place that dominates it.
    let mut contributing: Vec<(String, Contributing)> = Vec::new();
    for (year, day_assets) in by_year {
        let geotagged: Vec<PeriodAsset> = day_assets.iter().filter(|asset| has_city(asset)).cloned().collect();
        let (key, items, ratio) = dominant_by(&geotagged, asset_place);
        if items.len() < 4 || ratio < 0.6 {
            continue;
        }
        let day_coverage = items.len() as f64 / day_assets.len() as f64;
        let (city, country) = (items[0].city.clone(), items[0].country.clone());
        contributing.push((key, Contributing { year, city, country, assets: items, day_coverage }));
    }

    let (mm, dd) = (target.month(), target.day());
    let candidates = group_by(contributing, |(key, _)| key.clone())
        .into_iter()
        .filter(|(_, years)| years.len() >= 2)
        .map(|(key, years)| {
            let mut years: Vec<Contributing> = years.into_iter().map(|(_, year)| year).collect();
            years.sort_by_key(|year| year.year);
            let latest = &years[years.len() - 1];
            let count: i64 = years.iter().map(|year| year.assets.len() as i64).sum();
            let year_bonus = ((years.len() as i64 - 1) * 10).min(30);
            let groups: Vec<Vec<PeriodAsset>> = years.iter().map(|year| year.assets.clone()).collect();
            let memory_at = day::start(day::set_year(target, latest.year as i16));
            Candidate {
                supersedes_on_this_day_years: years
                    .iter()
                    .filter(|year| year.day_coverage >= 0.75)
                    .map(|year| year.year)
                    .collect(),
                ..Candidate::new(
                    "on_this_day_place",
                    format!("place_day:{}-{mm:02}-{dd:02}:{key}", latest.year),
                    100 + count.min(30) * 3 + recency_bonus(latest.year, target_year) + year_bonus,
                    sample_across_groups(&groups, 16),
                    memory_at,
                )
                .context(json!({
                    "city": latest.city,
                    "country": latest.country,
                    "count": count,
                    "years": years.iter().map(|year| year.year).collect::<Vec<_>>(),
                }))
            }
        })
        .collect();
    best(candidates, 3)
}

/// `RecentTripMemoryRule`: a trip away from home in the last 30 days.
pub async fn recent_trip(context: &Context<'_>) -> anyhow::Result<Vec<Candidate>> {
    let (state, owner, target) = (context.state, context.owner, context.target);
    let recent_from = day::plus_days(target, -30);
    let baseline_from = day::plus_days(recent_from, -90);
    let baseline_to = day::plus_days(recent_from, -1);

    let baseline = queries::location_clusters(state, owner, day::start(baseline_from), day::end(baseline_to)).await?;
    let recent = queries::location_clusters(state, owner, day::start(recent_from), day::end(target)).await?;
    let latest = queries::latest_rule_memories(state, owner).await?;

    let Some(home) = infer_home(&baseline) else { return Ok(Vec::new()) };
    let Some(trip) =
        recent.iter().find(|item| item.asset_count >= 7 && item.day_count >= 2 && is_away_from_home(item, home))
    else {
        return Ok(Vec::new());
    };
    let Some(country) = trip.country.as_deref().filter(|country| !country.is_empty()) else { return Ok(Vec::new()) };

    let key = place_key(Some(country), trip.city.as_deref());
    let cooldown = day::start(day::plus_days(target, -30));
    let cooling_down = latest.iter().any(|(data, memory_at)| {
        data["ruleId"] == "recent_trip"
            && data["context"]["placeKey"].as_str() == Some(key.as_str())
            && memory_at.is_some_and(|at| at >= cooldown)
    });
    if cooling_down {
        return Ok(Vec::new());
    }

    let assets = queries::assets_for_location(
        state,
        owner,
        country,
        trip.city.as_deref(),
        day::start(recent_from),
        day::end(target),
    )
    .await?;
    Ok(vec![
        Candidate::new(
            "recent_trip",
            format!("recent_trip:{key}:{}", day::ymd(target)),
            50 + trip.day_count * 5 + trip.asset_count.min(20),
            curate_trip_assets(&assets, 10),
            day::start(target),
        )
        .visible_for(trip.day_count.clamp(3, 7))
        .context(json!({
            "placeKey": key,
            "placeLabel": place_label(trip),
            "country": trip.country,
            "city": trip.city,
            "assetCount": trip.asset_count,
            "dayCount": trip.day_count,
            "tripWindowStart": imora_js::iso(trip.first),
            "tripWindowEnd": imora_js::iso(trip.last),
        })),
    ])
}

/// `probeQualifyingYears`: the latest four past years whose photos of this day are dominated by
/// one place.
fn probe_years(target: Date, assets: Vec<PeriodAsset>) -> Vec<i64> {
    let target_year = i64::from(target.year());
    let by_year =
        group_by(assets.into_iter().filter(|asset| asset.year < target_year && has_city(asset)), |asset| asset.year);
    let mut years: Vec<i64> = by_year
        .into_iter()
        .filter(|(_, assets)| {
            let (_, items, ratio) = dominant_by(assets, asset_place);
            items.len() >= 3 && ratio >= 0.6
        })
        .map(|(year, _)| year)
        .collect();
    years.sort_by(|left, right| right.cmp(left));
    years.truncate(4);
    years
}

/// `TripAnniversaryMemoryRule`, "Your trip to Rome": a past trip on the anniversary of its first day.
pub async fn trip_anniversary(context: &Context<'_>) -> anyhow::Result<Vec<Candidate>> {
    let (state, owner, target) = (context.state, context.owner, context.target);
    let years = probe_years(target, assets_on_this_day(context).await?);
    let (mm, dd) = (target.month(), target.day());
    let mut candidates = Vec::new();

    for year in years {
        let anniversary = day::set_year(target, year as i16);
        // a leap day in a common year is clamped by luxon, that year is skipped.
        if anniversary.day() != target.day() || anniversary.month() != target.month() {
            continue;
        }
        let home_clusters = queries::location_clusters(
            state,
            owner,
            day::start(day::plus_days(anniversary, -90)),
            day::end(day::plus_days(anniversary, -6)),
        )
        .await?;
        let Some(home) = infer_home(&home_clusters) else { continue };
        let trip_clusters = queries::location_clusters(
            state,
            owner,
            day::start(day::plus_days(anniversary, -5)),
            day::end(day::plus_days(anniversary, 21)),
        )
        .await?;
        let Some(trip) = find_trip_starting_on(&trip_clusters, anniversary, home, 7, 2) else { continue };
        let Some(country) = trip.country.as_deref().filter(|country| !country.is_empty()) else { continue };

        let assets =
            queries::assets_for_location(state, owner, country, trip.city.as_deref(), trip.first, trip.last).await?;
        let key = place_key(Some(country), trip.city.as_deref());
        candidates.push(
            Candidate::new(
                "trip_anniversary",
                format!("place_day:{year}-{mm:02}-{dd:02}:{key}"),
                260 + trip.day_count * 4 + trip.asset_count.min(20) + recency_bonus(year, i64::from(target.year())),
                curate_trip_assets(&assets, 10),
                trip.first,
            )
            .visible_for(trip.day_count.clamp(3, 7))
            .context(json!({
                "year": year,
                "yearsAgo": i64::from(target.year()) - year,
                "placeKey": key,
                "placeLabel": place_label(trip),
                "country": trip.country,
                "city": trip.city,
                "assetCount": trip.asset_count,
                "dayCount": trip.day_count,
                "tripStart": imora_js::iso(trip.first),
                "tripEnd": imora_js::iso(trip.last),
            })),
        );
    }
    Ok(best(candidates, 2))
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn asset(id: &str, iso: &str, country: Option<&str>, city: Option<&str>) -> PeriodAsset {
        let local = day::parse_iso(iso).unwrap();
        PeriodAsset {
            id: id.into(),
            local,
            year: i64::from(day::utc_day(local).year()),
            country: country.map(Into::into),
            city: city.map(Into::into),
            is_favorite: false,
            duration: None,
        }
    }

    fn year_in(year: i64, prefix: &str, count: usize, city: Option<&str>) -> Vec<PeriodAsset> {
        (0..count)
            .map(|i| {
                asset(&format!("{prefix}{i}"), &format!("{year}-06-14T{:02}:00:00Z", 8 + i), Some("Portugal"), city)
            })
            .collect()
    }

    #[test]
    fn on_this_day_place_needs_the_place_in_two_years() {
        let mut assets = year_in(2021, "a", 5, Some("Lisbon"));
        assets.extend(year_in(2023, "b", 4, Some("Lisbon")));
        assets.extend(year_in(2023, "u", 2, None));
        assets.extend(year_in(2024, "c", 6, Some("Porto")));
        let candidates = on_this_day_place_candidates(date(2026, 6, 14), assets);
        assert_eq!(candidates.len(), 1);
        let candidate = &candidates[0];
        assert_eq!(candidate.dedupe_key, "place_day:2023-06-14:portugal:lisbon");
        assert_eq!(candidate.score, 100 + 9 * 3 + 7 + 10);
        assert_eq!(
            candidate.context,
            json!({ "city": "Lisbon", "country": "Portugal", "count": 9, "years": [2021, 2023] })
        );
        assert_eq!(imora_js::iso(candidate.memory_at), "2023-06-14T00:00:00.000Z");
        // 2023 holds untagged photos, 4 of 6 is under the coverage it needs to stand in for the day.
        assert_eq!(candidate.supersedes_on_this_day_years, [2021]);
        assert_eq!(candidate.asset_ids.len(), 9);
    }

    #[test]
    fn on_this_day_place_skips_years_without_a_dominant_place() {
        let mut assets = year_in(2021, "a", 4, Some("Lisbon"));
        assets.extend(year_in(2022, "b", 3, Some("Lisbon")));
        assets.extend(year_in(2022, "c", 3, Some("Porto")));
        assert!(on_this_day_place_candidates(date(2026, 6, 14), assets).is_empty());
    }

    #[test]
    fn probes_years_dominated_by_one_city() {
        let mut assets = year_in(2019, "a", 3, Some("Rome"));
        assets.extend(year_in(2020, "b", 2, Some("Rome")));
        assets.extend(year_in(2021, "c", 3, Some(" ")));
        for year in [2022, 2023, 2024, 2025, 2026] {
            assets.extend(year_in(year, &format!("y{year}"), 3, Some("Paris")));
        }
        assert_eq!(probe_years(date(2026, 6, 14), assets), [2025, 2024, 2023, 2022]);
    }

    #[test]
    fn labels_places() {
        let cluster = |country: Option<&str>, city: Option<&str>| Cluster {
            country: country.map(Into::into),
            city: city.map(Into::into),
            asset_count: 0,
            day_count: 0,
            first: jiff::Timestamp::UNIX_EPOCH,
            last: jiff::Timestamp::UNIX_EPOCH,
        };
        assert_eq!(place_label(&cluster(Some("Italy"), Some("Rome"))), json!("Rome, Italy"));
        assert_eq!(place_label(&cluster(Some("Italy"), None)), json!("Italy"));
        assert_eq!(place_label(&cluster(Some("Italy"), Some(""))), json!("Italy"));
    }
}
