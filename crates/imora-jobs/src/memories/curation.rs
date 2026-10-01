//! gallery's `curation.util`, `chapter.util` and `season.util`: the pure helpers the rules pick
//! and score their photos with.

use std::collections::{HashMap, HashSet};

use jiff::{Timestamp, civil::Date};

use super::day;

/// an asset a rule can place in time, `TimedAsset`.
pub trait Timed {
    fn id(&self) -> &str;
    fn local(&self) -> Timestamp;
}

/// `MemoryAsset`.
#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub id: String,
    pub local: Timestamp,
}

impl Timed for Asset {
    fn id(&self) -> &str {
        &self.id
    }
    fn local(&self) -> Timestamp {
        self.local
    }
}

/// javascript's `<` on strings, utf-16 code units.
pub fn js_cmp(left: &str, right: &str) -> std::cmp::Ordering {
    left.encode_utf16().cmp(right.encode_utf16())
}

/// groups `items` by `key`, groups in the order their first item came, like a javascript `Map`.
pub fn group_by<K: Eq + std::hash::Hash + Clone, T>(
    items: impl IntoIterator<Item = T>,
    key: impl Fn(&T) -> K,
) -> Vec<(K, Vec<T>)> {
    let mut index: HashMap<K, usize> = HashMap::new();
    let mut groups: Vec<(K, Vec<T>)> = Vec::new();
    for item in items {
        let k = key(&item);
        match index.get(&k) {
            Some(&at) => groups[at].1.push(item),
            None => {
                index.insert(k.clone(), groups.len());
                groups.push((k, vec![item]));
            }
        }
    }
    groups
}

/// `pickEvenlySpaced`: first and last always in when `count >= 2`.
pub fn pick_evenly_spaced<T: Clone>(items: &[T], count: i64) -> Vec<T> {
    if count <= 0 || items.is_empty() {
        return Vec::new();
    }
    let len = items.len() as i64;
    if count >= len {
        return items.to_vec();
    }
    if count == 1 {
        return vec![items[((len - 1) / 2) as usize].clone()];
    }
    (0..count)
        .map(|index| {
            let at = imora_js::round((index * (len - 1)) as f64 / (count - 1) as f64);
            items[at as usize].clone()
        })
        .collect()
}

fn by_time<T: Timed + Clone>(assets: &[T]) -> Vec<T> {
    let mut sorted = assets.to_vec();
    sorted.sort_by_key(Timed::local);
    sorted
}

/// `sampleAssetsByTime`: chronological, evenly sampled down to `cap`.
pub fn sample_by_time<T: Timed + Clone>(assets: &[T], cap: i64) -> Vec<String> {
    pick_evenly_spaced(&by_time(assets), cap).iter().map(|asset| asset.id().to_owned()).collect()
}

/// `medianTime`: the lower middle time.
pub fn median_time<T: Timed + Clone>(assets: &[T]) -> Timestamp {
    let sorted = by_time(assets);
    sorted[(sorted.len() - 1) / 2].local()
}

/// `sampleAssetsAcrossGroups`: slots handed out round robin, so every group shows before any
/// gets a second, then each group sampled evenly in time.
pub fn sample_across_groups<T: Timed + Clone>(groups: &[Vec<T>], cap: i64) -> Vec<String> {
    let mut quotas = vec![0_i64; groups.len()];
    let total: i64 = groups.iter().map(|group| group.len() as i64).sum();
    let mut remaining = cap.min(total);
    while remaining > 0 {
        let mut served = false;
        for (index, group) in groups.iter().enumerate() {
            if remaining == 0 || quotas[index] >= group.len() as i64 {
                continue;
            }
            quotas[index] += 1;
            remaining -= 1;
            served = true;
        }
        if !served {
            break;
        }
    }
    groups.iter().zip(quotas).flat_map(|(group, quota)| sample_by_time(group, quota)).collect()
}

/// `dominantBy`: the largest group and its share. ties go to the smaller key.
pub fn dominant_by<T: Clone>(items: &[T], key: impl Fn(&T) -> String) -> (String, Vec<T>, f64) {
    if items.is_empty() {
        return (String::new(), Vec::new(), 0.0);
    }
    let mut best: (String, Vec<T>) = (String::new(), Vec::new());
    for (group_key, group) in group_by(items.iter().cloned(), &key) {
        let better = group.len() > best.1.len()
            || (group.len() == best.1.len() && js_cmp(&group_key, &best.0) == std::cmp::Ordering::Less);
        if better {
            best = (group_key, group);
        }
    }
    let ratio = best.1.len() as f64 / items.len() as f64;
    (best.0, best.1, ratio)
}

/// `recencyBonus`: up to ten for this year, one less per year back.
pub fn recency_bonus(year: i64, target_year: i64) -> i64 {
    (10 - (target_year - year)).max(0)
}

/// `FaceRow`, a named person's face on an asset.
#[derive(Clone, Debug)]
pub struct Face {
    pub asset_id: String,
    pub person_id: String,
    pub person_name: String,
    pub local: Timestamp,
    pub year: i64,
}

/// `PairStat`.
#[derive(Clone, Debug, PartialEq)]
pub struct Pair {
    /// ordered so `a.0 < b.0`.
    pub a: (String, String),
    pub b: (String, String),
    pub assets: Vec<Asset>,
    pub distinct_days: usize,
}

/// `pairCounts`: every pair of people seen together, most photos first.
pub fn pair_counts(rows: &[Face]) -> Vec<Pair> {
    let mut times: HashMap<&str, Timestamp> = HashMap::new();
    let by_asset = group_by(rows.iter(), |row| row.asset_id.as_str());
    for row in rows {
        times.insert(&row.asset_id, row.local);
    }

    let mut pairs: Vec<Pair> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for (asset_id, faces) in by_asset {
        // one subject per person, a later row naming them again wins like `Map.set`.
        let mut subjects: Vec<(String, String)> = Vec::new();
        for face in faces {
            match subjects.iter_mut().find(|(id, _)| *id == face.person_id) {
                Some(subject) => subject.1.clone_from(&face.person_name),
                None => subjects.push((face.person_id.clone(), face.person_name.clone())),
            }
        }
        for i in 0..subjects.len() {
            for j in i + 1..subjects.len() {
                let (a, b) = if js_cmp(&subjects[i].0, &subjects[j].0).is_lt() {
                    (&subjects[i], &subjects[j])
                } else {
                    (&subjects[j], &subjects[i])
                };
                let key = format!("{}:{}", a.0, b.0);
                let at = *index.entry(key).or_insert_with(|| {
                    pairs.push(Pair { a: a.clone(), b: b.clone(), assets: Vec::new(), distinct_days: 0 });
                    pairs.len() - 1
                });
                pairs[at].assets.push(Asset { id: asset_id.to_owned(), local: times[asset_id] });
            }
        }
    }

    for pair in &mut pairs {
        pair.assets.sort_by_key(|asset| asset.local);
        pair.distinct_days = pair.assets.iter().map(|asset| day::utc_day(asset.local)).collect::<HashSet<Date>>().len();
    }
    pairs.sort_by(|left, right| {
        right
            .assets
            .len()
            .cmp(&left.assets.len())
            .then_with(|| js_cmp(&format!("{}:{}", left.a.0, left.b.0), &format!("{}:{}", right.a.0, right.b.0)))
    });
    pairs
}

/// `CHAPTER_MAX_SPAN_DAYS`.
pub const CHAPTER_MAX_SPAN_DAYS: i64 = 14;

/// `DayCount`.
#[derive(Clone, Debug)]
pub struct DayCount {
    pub day: Timestamp,
    pub count: i64,
}

/// `Chapter`.
#[derive(Clone, Debug, PartialEq)]
pub struct Chapter {
    pub from: Timestamp,
    pub to: Timestamp,
    pub count: i64,
}

const MS_PER_DAY: f64 = 86_400_000.0;

/// `densestChapter`: the window of at most `max_span_days` days holding the most photos, the most
/// recent one on a tie.
pub fn densest_chapter(days: &[DayCount], max_span_days: i64) -> Option<Chapter> {
    let mut sorted = days.to_vec();
    sorted.sort_by_key(|day| day.day);
    let mut left = 0;
    let mut sum = 0;
    let mut best: Option<Chapter> = None;
    for right in 0..sorted.len() {
        sum += sorted[right].count;
        while (sorted[right].day.as_millisecond() - sorted[left].day.as_millisecond()) as f64 / MS_PER_DAY
            > (max_span_days - 1) as f64
        {
            sum -= sorted[left].count;
            left += 1;
        }
        if best.as_ref().is_none_or(|best| sum >= best.count) {
            best = Some(Chapter { from: sorted[left].day, to: sorted[right].day, count: sum });
        }
    }
    best
}

/// `SEASON_MONTHS`.
pub fn season_months(season: &str) -> &'static [i64] {
    match season {
        "spring" => &[3, 4, 5],
        "summer" => &[6, 7, 8],
        "autumn" => &[9, 10, 11],
        _ => &[12, 1, 2],
    }
}

/// `seasonYearOf`: january and february belong to the winter of the december before.
pub fn season_year_of(month: i64, year: i64) -> i64 {
    if month == 1 || month == 2 { year - 1 } else { year }
}

/// `seasonStartingOn`.
pub fn season_starting_on(target: Date) -> Option<&'static str> {
    if target.day() != 1 {
        return None;
    }
    match target.month() {
        3 => Some("spring"),
        6 => Some("summer"),
        9 => Some("autumn"),
        12 => Some("winter"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn at(iso: &str) -> Timestamp {
        day::parse_iso(iso).unwrap()
    }

    fn asset(id: &str, iso: &str) -> Asset {
        Asset { id: id.into(), local: at(iso) }
    }

    fn group(prefix: &str, count: usize, start: &str) -> Vec<Asset> {
        let first = day::utc_day(at(start));
        (0..count)
            .map(|i| Asset { id: format!("{prefix}{i}"), local: day::start(day::plus_days(first, i as i64)) })
            .collect()
    }

    fn face(asset_id: &str, person: &str, name: &str, iso: &str) -> Face {
        Face { asset_id: asset_id.into(), person_id: person.into(), person_name: name.into(), local: at(iso), year: 0 }
    }

    fn keys(pairs: &[Pair]) -> Vec<String> {
        pairs.iter().map(|pair| format!("{}:{}", pair.a.0, pair.b.0)).collect()
    }

    #[test]
    fn picks_evenly_spaced_items() {
        assert!(pick_evenly_spaced(&[1, 2, 3], 0).is_empty());
        assert!(pick_evenly_spaced(&[1, 2, 3], -1).is_empty());
        assert!(pick_evenly_spaced::<i32>(&[], 3).is_empty());
        assert_eq!(pick_evenly_spaced(&[1, 2, 3], 5), [1, 2, 3]);
        assert_eq!(pick_evenly_spaced(&[0, 1, 2, 3, 4], 1), [2]);
        assert_eq!(pick_evenly_spaced(&[0, 1, 2, 3], 1), [1]);
        assert_eq!(pick_evenly_spaced(&[0, 1, 2, 3, 4], 2), [0, 4]);
        let ten: Vec<i32> = (0..10).collect();
        assert_eq!(pick_evenly_spaced(&ten, 4), [0, 3, 6, 9]);
        assert_eq!(pick_evenly_spaced(&ten, 3), [0, 5, 9]);
    }

    #[test]
    fn samples_by_time() {
        let assets = [
            asset("b", "2023-07-10T00:00:00Z"),
            asset("a", "2023-07-01T00:00:00Z"),
            asset("c", "2023-07-20T00:00:00Z"),
        ];
        assert_eq!(sample_by_time(&assets, 3), ["a", "b", "c"]);
        assert_eq!(sample_by_time(&assets[..2], 10), ["a", "b"]);
        assert!(sample_by_time(&assets[..1], 0).is_empty());
        assert_eq!(sample_by_time(&group("a", 10, "2023-07-01T00:00:00Z"), 4), ["a0", "a3", "a6", "a9"]);
    }

    #[test]
    fn samples_across_groups() {
        assert!(sample_across_groups::<Asset>(&[], 5).is_empty());
        assert!(sample_across_groups(&[group("a", 3, "2021-07-01T00:00:00Z")], 0).is_empty());
        let small = [group("a", 2, "2021-07-01T00:00:00Z"), group("b", 2, "2023-07-01T00:00:00Z")];
        assert_eq!(sample_across_groups(&small, 10), ["a0", "a1", "b0", "b1"]);
        let count = |ids: &[String], prefix: &str| ids.iter().filter(|id| id.starts_with(prefix)).count();
        let uneven =
            sample_across_groups(&[group("a", 30, "2021-07-01T00:00:00Z"), group("b", 10, "2023-07-01T00:00:00Z")], 16);
        assert_eq!((count(&uneven, "a"), count(&uneven, "b")), (8, 8));
        let short =
            sample_across_groups(&[group("a", 40, "2021-07-01T00:00:00Z"), group("b", 5, "2023-07-01T00:00:00Z")], 16);
        assert_eq!((count(&short, "a"), count(&short, "b")), (11, 5));
        let even = [group("a", 10, "2021-07-01T00:00:00Z"), group("b", 10, "2023-07-01T00:00:00Z")];
        assert_eq!(sample_across_groups(&even, 8), ["a0", "a3", "a6", "a9", "b0", "b3", "b6", "b9"]);
        let gap = [group("a", 4, "2021-07-01T00:00:00Z"), vec![], group("b", 4, "2023-07-01T00:00:00Z")];
        assert_eq!(sample_across_groups(&gap, 4), ["a0", "a3", "b0", "b3"]);
    }

    #[test]
    fn median_is_the_lower_middle() {
        let odd = [
            asset("c", "2023-07-03T00:00:00Z"),
            asset("a", "2023-07-01T00:00:00Z"),
            asset("b", "2023-07-02T00:00:00Z"),
        ];
        assert_eq!(median_time(&odd), at("2023-07-02T00:00:00Z"));
        let even = group("a", 4, "2023-07-01T00:00:00Z");
        assert_eq!(median_time(&even), at("2023-07-02T00:00:00Z"));
    }

    #[test]
    fn dominant_group_breaks_ties_on_the_smaller_key() {
        let id = |v: &&str| (*v).to_owned();
        assert_eq!(dominant_by(&["x", "x", "x"], id), ("x".into(), vec!["x", "x", "x"], 1.0));
        let (key, items, ratio) = dominant_by(&["a", "a", "a", "b"], id);
        assert_eq!((key.as_str(), items.len(), ratio), ("a", 3, 0.75));
        assert_eq!(dominant_by(&["b", "b", "a", "a"], id).0, "a");
        assert_eq!(dominant_by::<&str>(&[], id), (String::new(), vec![], 0.0));
        assert_eq!(dominant_by(&["", "", "a", "a"], id).1, ["", ""]);
        assert_eq!(dominant_by(&["a", "a", "", ""], id).1, ["", ""]);
    }

    #[test]
    fn recency_bonus_fades_over_ten_years() {
        assert_eq!(recency_bonus(2026, 2026), 10);
        assert_eq!(recency_bonus(2023, 2026), 7);
        assert_eq!(recency_bonus(2016, 2026), 0);
        assert_eq!(recency_bonus(2000, 2026), 0);
    }

    #[test]
    fn counts_pairs_of_people() {
        let one = pair_counts(&[
            face("a1", "p1", "Anna", "2023-06-10T10:00:00Z"),
            face("a1", "p2", "Ben", "2023-06-10T10:00:00Z"),
        ]);
        assert_eq!(
            one,
            [Pair {
                a: ("p1".into(), "Anna".into()),
                b: ("p2".into(), "Ben".into()),
                assets: vec![asset("a1", "2023-06-10T10:00:00Z")],
                distinct_days: 1,
            }]
        );

        let three = pair_counts(&[
            face("a1", "p1", "Anna", "2023-06-10T10:00:00Z"),
            face("a1", "p2", "Ben", "2023-06-10T10:00:00Z"),
            face("a1", "p3", "Cara", "2023-06-10T10:00:00Z"),
        ]);
        let mut sorted = keys(&three);
        sorted.sort();
        assert_eq!(sorted, ["p1:p2", "p1:p3", "p2:p3"]);

        assert!(pair_counts(&[face("a1", "p1", "Anna", "2023-06-10T10:00:00Z")]).is_empty());
        let twice = pair_counts(&[
            face("a1", "p1", "Anna", "2023-06-10T10:00:00Z"),
            face("a1", "p1", "Anna", "2023-06-10T10:00:00Z"),
            face("a1", "p2", "Ben", "2023-06-10T10:00:00Z"),
        ]);
        assert_eq!((twice.len(), twice[0].assets.len()), (1, 1));

        let days = pair_counts(&[
            face("a3", "p1", "Anna", "2023-06-11T09:00:00Z"),
            face("a3", "p2", "Ben", "2023-06-11T09:00:00Z"),
            face("a1", "p1", "Anna", "2023-06-10T10:00:00Z"),
            face("a1", "p2", "Ben", "2023-06-10T10:00:00Z"),
            face("a2", "p2", "Ben", "2023-06-10T15:00:00Z"),
            face("a2", "p1", "Anna", "2023-06-10T15:00:00Z"),
        ]);
        let ids: Vec<&str> = days[0].assets.iter().map(|a| a.id.as_str()).collect();
        assert_eq!((ids, days[0].distinct_days), (vec!["a1", "a2", "a3"], 2));
        assert_eq!(days[0].a.0, "p1");

        let ranked = pair_counts(&[
            face("a1", "p1", "Anna", "2023-06-10T10:00:00Z"),
            face("a1", "p2", "Ben", "2023-06-10T10:00:00Z"),
            face("a2", "p1", "Anna", "2023-06-11T10:00:00Z"),
            face("a2", "p2", "Ben", "2023-06-11T10:00:00Z"),
            face("a3", "p1", "Anna", "2023-06-12T10:00:00Z"),
            face("a3", "p3", "Cara", "2023-06-12T10:00:00Z"),
        ]);
        assert_eq!(keys(&ranked), ["p1:p2", "p1:p3"]);
        let tied = pair_counts(&[
            face("a1", "p2", "Ben", "2023-06-10T10:00:00Z"),
            face("a1", "p3", "Cara", "2023-06-10T10:00:00Z"),
            face("a2", "p1", "Anna", "2023-06-11T10:00:00Z"),
            face("a2", "p2", "Ben", "2023-06-11T10:00:00Z"),
        ]);
        assert_eq!(keys(&tied), ["p1:p2", "p2:p3"]);
        assert!(pair_counts(&[]).is_empty());
    }

    fn day_count(iso: &str, count: i64) -> DayCount {
        DayCount { day: at(&format!("{iso}T00:00:00Z")), count }
    }

    fn chapter(from: &str, to: &str, count: i64) -> Option<Chapter> {
        Some(Chapter { from: at(&format!("{from}T00:00:00Z")), to: at(&format!("{to}T00:00:00Z")), count })
    }

    #[test]
    fn finds_the_densest_chapter() {
        assert_eq!(densest_chapter(&[], 14), None);
        assert_eq!(densest_chapter(&[day_count("2024-05-01", 3)], 14), chapter("2024-05-01", "2024-05-01", 3));
        let spread = [day_count("2024-05-01", 2), day_count("2024-05-03", 4), day_count("2024-05-05", 1)];
        assert_eq!(densest_chapter(&spread, 14), chapter("2024-05-01", "2024-05-05", 7));
        let clusters = [
            day_count("2020-01-01", 2),
            day_count("2020-01-02", 2),
            day_count("2020-06-01", 5),
            day_count("2020-06-02", 6),
        ];
        assert_eq!(densest_chapter(&clusters, 14), chapter("2020-06-01", "2020-06-02", 11));
        let mut reversed = clusters.to_vec();
        reversed.reverse();
        assert_eq!(densest_chapter(&reversed, 14), densest_chapter(&clusters, 14));
        let tie: Vec<DayCount> = ["2020-01-01", "2020-01-02", "2020-01-03", "2020-06-01", "2020-06-02", "2020-06-03"]
            .iter()
            .map(|d| day_count(d, 3))
            .collect();
        assert_eq!(densest_chapter(&tie, 14), chapter("2020-06-01", "2020-06-03", 9));
        let edge = [day_count("2020-01-01", 4), day_count("2020-01-14", 5)];
        assert_eq!(densest_chapter(&edge, CHAPTER_MAX_SPAN_DAYS), chapter("2020-01-01", "2020-01-14", 9));
        let apart = [day_count("2020-01-01", 4), day_count("2020-01-15", 5)];
        assert_eq!(densest_chapter(&apart, CHAPTER_MAX_SPAN_DAYS), chapter("2020-01-15", "2020-01-15", 5));
        let first = [
            day_count("2020-01-01", 10),
            day_count("2020-01-02", 10),
            day_count("2020-03-01", 1),
            day_count("2020-05-01", 1),
        ];
        assert_eq!(densest_chapter(&first, 14), chapter("2020-01-01", "2020-01-02", 20));
    }

    #[test]
    fn seasons_follow_the_meteorological_calendar() {
        assert_eq!((season_year_of(12, 2024), season_year_of(1, 2025), season_year_of(2, 2025)), (2024, 2024, 2024));
        assert_eq!((season_year_of(7, 2024), season_year_of(3, 2025)), (2024, 2025));
        assert_eq!(season_starting_on(date(2026, 3, 1)), Some("spring"));
        assert_eq!(season_starting_on(date(2026, 6, 1)), Some("summer"));
        assert_eq!(season_starting_on(date(2026, 9, 1)), Some("autumn"));
        assert_eq!(season_starting_on(date(2026, 12, 1)), Some("winter"));
        assert_eq!(season_starting_on(date(2026, 6, 2)), None);
        assert_eq!(season_starting_on(date(2026, 1, 1)), None);
        assert_eq!(season_starting_on(date(2026, 7, 1)), None);
        assert_eq!(season_months("winter"), [12, 1, 2]);
    }
}
