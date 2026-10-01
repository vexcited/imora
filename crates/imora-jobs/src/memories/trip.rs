//! gallery's `trip.util`: home inference, trips away from it, and the photos a trip card shows.

use std::collections::HashSet;

use jiff::{Timestamp, civil::Date};

use super::{
    curation::{Asset, group_by, js_cmp, pick_evenly_spaced},
    day,
};

pub const BURST_WINDOW_MS: i64 = 2 * 60 * 1000;
pub const SMALL_TRIP_MAX: usize = 6;
pub const HOME_DOMINANCE_RATIO: f64 = 1.25;

/// `MemoryLocationCluster`.
#[derive(Clone, Debug, PartialEq)]
pub struct Cluster {
    pub country: Option<String>,
    pub city: Option<String>,
    pub asset_count: i64,
    pub day_count: i64,
    pub first: Timestamp,
    pub last: Timestamp,
}

fn filled(value: &Option<String>) -> bool {
    value.as_deref().is_some_and(|text| !text.is_empty())
}

/// `placeKeyOf`, shared by both place rules.
pub fn place_key(country: Option<&str>, city: Option<&str>) -> String {
    format!("{}:{}", country.unwrap_or_default(), city.unwrap_or_default()).to_lowercase()
}

/// `inferHome`: the top cluster, unless it has no country or a cluster in another country comes
/// close to it.
pub fn infer_home(clusters: &[Cluster]) -> Option<&Cluster> {
    let home = clusters.first().filter(|home| filled(&home.country))?;
    let ambiguous = clusters.get(1).is_some_and(|runner_up| {
        runner_up.country != home.country
            && runner_up.asset_count as f64 >= home.asset_count as f64 / HOME_DOMINANCE_RATIO
    });
    if ambiguous { None } else { Some(home) }
}

/// `isAwayFromHome`: another country, or another known city of the same one.
pub fn is_away_from_home(item: &Cluster, home: &Cluster) -> bool {
    if item.country != home.country {
        return true;
    }
    filled(&home.city) && filled(&item.city) && item.city != home.city
}

/// `findTripStartingOn`: the biggest qualifying trip whose first photo falls on `anniversary`.
pub fn find_trip_starting_on<'a>(
    clusters: &'a [Cluster],
    anniversary: Date,
    home: &Cluster,
    min_assets: i64,
    min_days: i64,
) -> Option<&'a Cluster> {
    let mut qualifying: Vec<&Cluster> = clusters
        .iter()
        .filter(|item| {
            day::utc_day(item.first) == anniversary
                && is_away_from_home(item, home)
                && item.asset_count >= min_assets
                && item.day_count >= min_days
        })
        .collect();
    qualifying.sort_by(|left, right| {
        right.asset_count.cmp(&left.asset_count).then_with(|| {
            js_cmp(
                &place_key(left.country.as_deref(), left.city.as_deref()),
                &place_key(right.country.as_deref(), right.city.as_deref()),
            )
        })
    });
    qualifying.first().copied()
}

/// `collapseBurstAssets`: a photo within two minutes of the one before it is dropped.
fn collapse_bursts(assets: &[Asset]) -> Vec<Asset> {
    let mut representatives = Vec::new();
    let mut previous: Option<&Asset> = None;
    for asset in assets {
        if previous
            .is_none_or(|previous| asset.local.as_millisecond() - previous.local.as_millisecond() > BURST_WINDOW_MS)
        {
            representatives.push(asset.clone());
        }
        previous = Some(asset);
    }
    representatives
}

/// `getTripTargetSize`.
fn target_size(day_count: usize, representatives: usize) -> usize {
    if representatives <= SMALL_TRIP_MAX {
        return representatives;
    }
    if day_count >= 5 || representatives >= 18 {
        return 10;
    }
    if day_count >= 4 || representatives >= 12 {
        return 8;
    }
    7
}

/// `curateTripAssets`: bursts collapsed, a photo from the middle of each day, then the rest of the
/// slots spread over what is left. chronological.
pub fn curate_trip_assets(assets: &[Asset], cap: usize) -> Vec<String> {
    let representatives = collapse_bursts(assets);
    if representatives.len() <= SMALL_TRIP_MAX {
        return representatives.into_iter().map(|asset| asset.id).collect();
    }

    let buckets: Vec<Vec<Asset>> =
        group_by(representatives.iter().cloned(), |asset| day::utc_day(asset.local)).into_iter().map(|g| g.1).collect();
    let target = cap.min(target_size(buckets.len(), representatives.len()));
    let chosen = if buckets.len() <= target { buckets } else { pick_evenly_spaced(&buckets, target as i64) };
    let mut selected: Vec<Asset> = chosen.iter().map(|bucket| bucket[(bucket.len() - 1) / 2].clone()).collect();

    if selected.len() < target {
        let ids: HashSet<String> = selected.iter().map(|asset| asset.id.clone()).collect();
        let remaining: Vec<Asset> = representatives.into_iter().filter(|asset| !ids.contains(&asset.id)).collect();
        selected.extend(pick_evenly_spaced(&remaining, (target - selected.len()) as i64));
    }

    selected.sort_by_key(|asset| asset.local);
    selected.into_iter().map(|asset| asset.id).collect()
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn at(iso: &str) -> Timestamp {
        day::parse_iso(iso).unwrap()
    }

    fn cluster(country: Option<&str>, city: Option<&str>, assets: i64, days: i64, first: &str) -> Cluster {
        Cluster {
            country: country.map(Into::into),
            city: city.map(Into::into),
            asset_count: assets,
            day_count: days,
            first: at(first),
            last: at(first),
        }
    }

    fn asset(id: &str, iso: &str) -> Asset {
        Asset { id: id.into(), local: at(iso) }
    }

    fn four_days() -> Vec<Asset> {
        let mut assets = Vec::new();
        for d in 1..=4 {
            for (suffix, hour) in [("a", 9), ("b", 12), ("c", 15)] {
                assets.push(asset(&format!("d{d}{suffix}"), &format!("2023-08-0{d}T{hour:02}:00:00Z")));
            }
        }
        assets
    }

    #[test]
    fn place_keys_are_lowercase() {
        assert_eq!(place_key(Some("Italy"), Some("Rome")), "italy:rome");
        assert_eq!(place_key(Some("ITALY"), Some("ROME")), "italy:rome");
        assert_eq!(place_key(None, Some("Rome")), ":rome");
        assert_eq!(place_key(Some("Italy"), None), "italy:");
    }

    #[test]
    fn infers_home() {
        let home = cluster(Some("Germany"), Some("Berlin"), 20, 12, "2023-01-01T00:00:00Z");
        let paris = cluster(Some("France"), Some("Paris"), 5, 3, "2023-04-01T00:00:00Z");
        assert_eq!(infer_home(&[home.clone(), paris]), Some(&home));
        assert_eq!(infer_home(&[cluster(None, None, 20, 12, "2023-01-01T00:00:00Z")]), None);
        let close = cluster(Some("France"), Some("Paris"), 16, 8, "2023-04-01T00:00:00Z");
        assert_eq!(infer_home(&[home.clone(), close]), None);
        let munich = cluster(Some("Germany"), Some("Munich"), 20, 10, "2023-04-01T00:00:00Z");
        assert_eq!(infer_home(&[home.clone(), munich]), Some(&home));
        assert_eq!(infer_home(&[]), None);
    }

    #[test]
    fn tells_trips_from_home() {
        let home = cluster(Some("Germany"), Some("Berlin"), 20, 12, "2023-01-01T00:00:00Z");
        let away =
            |country, city| is_away_from_home(&cluster(Some(country), city, 8, 3, "2023-04-01T00:00:00Z"), &home);
        assert!(away("France", Some("Paris")));
        assert!(away("Germany", Some("Munich")));
        assert!(!away("Germany", Some("Berlin")));
        assert!(!away("Germany", None));
        let no_city = cluster(Some("Germany"), None, 20, 12, "2023-01-01T00:00:00Z");
        assert!(!is_away_from_home(&cluster(Some("Germany"), Some("Munich"), 8, 3, "2023-04-01T00:00:00Z"), &no_city));
    }

    #[test]
    fn finds_trips_starting_on_the_anniversary() {
        let home = cluster(Some("Germany"), Some("Berlin"), 40, 20, "2020-01-01T00:00:00Z");
        let day = date(2023, 6, 14);
        let find = |clusters: &[Cluster]| find_trip_starting_on(clusters, day, &home, 7, 2).cloned();
        let trip = cluster(Some("France"), Some("Paris"), 8, 3, "2023-06-14T09:00:00Z");
        assert_eq!(find(std::slice::from_ref(&trip)), Some(trip));
        assert_eq!(find(&[cluster(Some("France"), Some("Paris"), 8, 3, "2023-06-13T09:00:00Z")]), None);
        assert_eq!(find(&[cluster(Some("France"), Some("Paris"), 8, 3, "2023-06-15T09:00:00Z")]), None);
        let late = cluster(Some("France"), Some("Paris"), 8, 3, "2023-06-14T23:30:00Z");
        assert_eq!(find(std::slice::from_ref(&late)), Some(late));
        assert_eq!(find(&[cluster(Some("France"), Some("Paris"), 6, 2, "2023-06-14T09:00:00Z")]), None);
        assert!(find(&[cluster(Some("France"), Some("Paris"), 7, 2, "2023-06-14T09:00:00Z")]).is_some());
        assert_eq!(find(&[cluster(Some("France"), Some("Paris"), 7, 1, "2023-06-14T09:00:00Z")]), None);
        assert_eq!(find(&[cluster(Some("Germany"), Some("Berlin"), 8, 3, "2023-06-14T09:00:00Z")]), None);
        let weaker = cluster(Some("France"), Some("Paris"), 8, 2, "2023-06-14T09:00:00Z");
        let stronger = cluster(Some("Italy"), Some("Rome"), 10, 2, "2023-06-14T09:00:00Z");
        assert_eq!(find(&[weaker.clone(), stronger.clone()]), Some(stronger.clone()));
        assert_eq!(find(&[stronger.clone(), weaker]), Some(stronger));
        let italy = cluster(Some("Italy"), Some("Rome"), 9, 2, "2023-06-14T09:00:00Z");
        let france = cluster(Some("France"), Some("Paris"), 9, 2, "2023-06-14T09:00:00Z");
        assert_eq!(find(&[italy.clone(), france.clone()]), Some(france.clone()));
        assert_eq!(find(&[france.clone(), italy]), Some(france));
        assert_eq!(find(&[]), None);
    }

    #[test]
    fn curates_trip_photos() {
        let bursts = [
            asset("a1", "2023-06-01T09:00:00Z"),
            asset("a2", "2023-06-01T09:01:00Z"),
            asset("a3", "2023-06-01T09:02:30Z"),
            asset("a4", "2023-06-01T09:10:00Z"),
            asset("a5", "2023-06-01T09:20:00Z"),
        ];
        assert_eq!(curate_trip_assets(&bursts, 10), ["a1", "a4", "a5"]);
        let six: Vec<Asset> = (1..=6).map(|d| asset(&format!("b{d}"), &format!("2023-07-0{d}T09:00:00Z"))).collect();
        assert_eq!(curate_trip_assets(&six, 10), ["b1", "b2", "b3", "b4", "b5", "b6"]);
        assert_eq!(curate_trip_assets(&four_days(), 10), ["d1a", "d1b", "d2a", "d2b", "d3b", "d3c", "d4b", "d4c"]);
        assert_eq!(curate_trip_assets(&four_days(), 4), ["d1b", "d2b", "d3b", "d4b"]);
    }
}
