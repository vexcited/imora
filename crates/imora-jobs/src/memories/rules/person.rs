//! the rules about people: `people_together` and `person_throwback`.

use jiff::civil::Date;
use serde_json::json;

use super::{Candidate, Context, best};
use crate::memories::{
    curation::{
        CHAPTER_MAX_SPAN_DAYS, Chapter, DayCount, Face, densest_chapter, group_by, js_cmp, median_time, pair_counts,
        recency_bonus, sample_by_time,
    },
    day, queries,
};

/// `PeopleTogetherMemoryRule`, "Anna & Ben": the pair most photographed together in this month
/// of a past year, on the 20th.
pub async fn people_together(context: &Context<'_>) -> anyhow::Result<Vec<Candidate>> {
    if context.target.day() != 20 {
        return Ok(Vec::new());
    }
    let rows =
        queries::faces_for_period(context.state, context.owner, &[context.month()], day::end(context.target)).await?;
    Ok(people_together_candidates(context.target, rows))
}

fn people_together_candidates(target: Date, rows: Vec<Face>) -> Vec<Candidate> {
    let target_year = i64::from(target.year());
    let month = i64::from(target.month());
    let candidates = group_by(rows.into_iter().filter(|row| row.year < target_year), |row| row.year)
        .into_iter()
        .filter_map(|(year, rows)| {
            let top = pair_counts(&rows).into_iter().next()?;
            if top.assets.len() < 6 || top.distinct_days < 2 {
                return None;
            }
            let count = top.assets.len() as i64;
            Some(
                Candidate::new(
                    "people_together",
                    format!("people_together:{}:{}:{year}-{month:02}", top.a.0, top.b.0),
                    100 + count * 3 + recency_bonus(year, target_year),
                    sample_by_time(&top.assets, 8),
                    median_time(&top.assets),
                )
                .visible_for(7)
                .context(json!({
                    "year": year,
                    "month": month,
                    "personAId": top.a.0,
                    "personAName": top.a.1,
                    "personBId": top.b.0,
                    "personBName": top.b.1,
                    "count": count,
                })),
            )
        })
        .collect();
    best(candidates, 2)
}

/// `RankedCandidate`.
struct Ranked {
    person_id: String,
    name: String,
    chapter: Chapter,
    score: i64,
}

/// the dormant people with a dense enough chapter, best first and at most five.
fn rank(people: Vec<(String, String)>, counts: Vec<(String, DayCount)>, target_year: i64) -> Vec<Ranked> {
    let days = group_by(counts, |(person, _)| person.clone());
    let mut ranked: Vec<Ranked> = people
        .into_iter()
        .filter_map(|(person_id, name)| {
            let person_days: Vec<DayCount> = days
                .iter()
                .find(|(id, _)| *id == person_id)
                .map(|(_, days)| days.iter().map(|(_, day)| day.clone()).collect())
                .unwrap_or_default();
            let chapter = densest_chapter(&person_days, CHAPTER_MAX_SPAN_DAYS).filter(|chapter| chapter.count >= 6)?;
            let chapter_year = i64::from(day::utc_day(chapter.to).year());
            let score = 110 + chapter.count.min(30) * 3 + recency_bonus(chapter_year, target_year);
            Some(Ranked { person_id, name, chapter, score })
        })
        .collect();
    ranked.sort_by(|left, right| right.score.cmp(&left.score).then_with(|| js_cmp(&left.person_id, &right.person_id)));
    ranked.truncate(5);
    ranked
}

/// `PersonThrowbackMemoryRule`, "Times with Anna": someone not seen for months, through their
/// densest chapter, on the 13th.
pub async fn person_throwback(context: &Context<'_>) -> anyhow::Result<Vec<Candidate>> {
    if context.target.day() != 13 {
        return Ok(Vec::new());
    }
    let (state, owner) = (context.state, context.owner);
    let dormancy = context.config["memories"]["personThrowbackDormancyMonths"].as_i64().unwrap_or(6);
    let last_seen_before = day::start(day::minus_months(context.target, dormancy));

    let people = queries::dormant_people(state, owner, last_seen_before, 10, 10).await?;
    if people.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<String> = people.iter().map(|(id, _)| id.clone()).collect();
    let counts = queries::person_daily_counts(state, owner, &ids, last_seen_before).await?;

    let mut candidates = Vec::new();
    for ranked in rank(people, counts, context.year()) {
        let Ok(assets) =
            queries::assets_for_person_window(state, owner, &ranked.person_id, ranked.chapter.from, ranked.chapter.to)
                .await
        else {
            continue;
        };
        if assets.len() < 6 {
            continue;
        }
        let memory_at = median_time(&assets);
        let when = day::utc_day(memory_at);
        candidates.push(
            Candidate::new(
                "person_throwback",
                format!("person_throwback:{}", ranked.person_id),
                ranked.score,
                sample_by_time(&assets, 8),
                memory_at,
            )
            .visible_for(7)
            .context(json!({
                "personId": ranked.person_id,
                "personName": ranked.name,
                "chapterFrom": imora_js::iso(ranked.chapter.from),
                "chapterTo": imora_js::iso(ranked.chapter.to),
                "count": ranked.chapter.count,
                "month": when.month(),
                "year": when.year(),
            })),
        );
    }
    Ok(candidates)
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn face(asset: &str, person: &str, name: &str, iso: &str) -> Face {
        let local = day::parse_iso(iso).unwrap();
        Face {
            asset_id: asset.into(),
            person_id: person.into(),
            person_name: name.into(),
            local,
            year: i64::from(day::utc_day(local).year()),
        }
    }

    fn together(year: i64, count: usize, days: usize) -> Vec<Face> {
        (0..count)
            .flat_map(|i| {
                let iso = format!("{year}-06-{:02}T10:{:02}:00Z", 1 + i % days, i);
                [face(&format!("a{year}-{i}"), "p1", "Anna", &iso), face(&format!("a{year}-{i}"), "p2", "Ben", &iso)]
            })
            .collect()
    }

    #[test]
    fn people_together_needs_six_photos_over_two_days() {
        let mut rows = together(2024, 7, 2);
        rows.extend(together(2023, 6, 1));
        let candidates = people_together_candidates(date(2026, 6, 20), rows);
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].dedupe_key, "people_together:p1:p2:2024-06");
        assert_eq!(candidates[0].score, 100 + 7 * 3 + 8);
        assert_eq!(candidates[0].context["personBName"], "Ben");
        assert_eq!(candidates[0].asset_ids.len(), 7);
    }

    fn day_count(iso: &str, count: i64) -> DayCount {
        DayCount { day: day::parse_iso(&format!("{iso}T00:00:00Z")).unwrap(), count }
    }

    #[test]
    fn ranks_dormant_people_by_their_chapter() {
        let people =
            vec![("p2".to_string(), "Ben".to_string()), ("p1".into(), "Anna".into()), ("p3".into(), "Cara".into())];
        let counts = vec![
            ("p1".to_string(), day_count("2020-03-01", 4)),
            ("p1".to_string(), day_count("2020-03-05", 4)),
            ("p2".to_string(), day_count("2020-05-01", 8)),
            ("p3".to_string(), day_count("2021-01-01", 5)),
        ];
        let ranked = rank(people, counts, 2026);
        let ids: Vec<&str> = ranked.iter().map(|r| r.person_id.as_str()).collect();
        // anna and ben tie on 8 photos in 2020, the smaller id goes first, cara has too few.
        assert_eq!(ids, ["p1", "p2"]);
        assert_eq!(ranked[0].score, 110 + 8 * 3 + 4);
    }
}
