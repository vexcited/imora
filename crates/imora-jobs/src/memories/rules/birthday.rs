//! the `birthday` rule. it follows immich 3.3's birthday memories instead of gallery's rule: three
//! days ahead of a birthday, the photos of the person taken on their birthday in each year since
//! their birth, shown until the end of the birthday. the card keeps gallery's rule format.

use jiff::civil::Date;
use rand::seq::SliceRandom;
use serde_json::json;

use super::{Candidate, Context};
use crate::memories::{day, queries};

/// `DAYS_UNTIL_BIRTHDAY`.
const DAYS_UNTIL_BIRTHDAY: i64 = 3;
/// `BIRTHDAY_MEMORY_ASSETS_PER_YEAR`.
const ASSETS_PER_YEAR: i64 = 5;
/// `MEMORY_ASSET_LIMIT`.
const ASSET_LIMIT: usize = 25;

/// `isLeapDayObserved`: people born on february 29th are celebrated on the 28th in common years.
fn is_leap_day_observed(day: Date) -> bool {
    day.month() == 2 && day.day() == 28 && !day.in_leap_year()
}

/// the years to show and how many photos each, newest first. more than 25 years get 25 of them
/// at random, one photo each.
fn plan_years(years: Vec<i64>, rng: &mut impl rand::Rng) -> (Vec<i64>, i64) {
    let per_year = ASSETS_PER_YEAR.min((ASSET_LIMIT / years.len().max(1)) as i64);
    if years.len() <= ASSET_LIMIT {
        return (years, per_year);
    }
    let mut shuffled = years;
    shuffled.shuffle(rng);
    shuffled.truncate(ASSET_LIMIT);
    shuffled.sort_by(|left, right| right.cmp(left));
    (shuffled, 1)
}

/// `300 + distinctYears * 10 + assets`, gallery's score for a birthday across years.
fn score(years: usize, assets: usize) -> i64 {
    300 + years as i64 * 10 + assets as i64
}

pub async fn evaluate(context: &Context<'_>) -> anyhow::Result<Vec<Candidate>> {
    let (state, owner) = (context.state, context.owner);
    let birthday = day::plus_days(context.target, DAYS_UNTIL_BIRTHDAY);
    let (year, month, day_of_month) =
        (i64::from(birthday.year()), i64::from(birthday.month()), i64::from(birthday.day()));
    let people =
        queries::birthday_people(state, owner, year, month, day_of_month, is_leap_day_observed(birthday)).await?;

    let mut candidates = Vec::new();
    for person in people {
        let years =
            queries::birthday_years(state, owner, &person.id, person.birth, (year, month, day_of_month)).await?;
        if years.is_empty() {
            continue;
        }
        let (years, per_year) = plan_years(years, &mut rand::rng());
        let mut asset_ids = Vec::new();
        for photo_year in &years {
            let date = (*photo_year, person.birth.1, person.birth.2);
            asset_ids.extend(queries::birthday_assets(state, owner, &person.id, date, per_year).await?);
        }
        if asset_ids.is_empty() {
            continue;
        }
        candidates.push(
            Candidate::new(
                "birthday",
                format!("birthday:{}:{}", person.id, day::ymd(birthday)),
                score(years.len(), asset_ids.len()),
                asset_ids,
                day::start(birthday),
            )
            // from the trigger day through the end of the birthday.
            .visible_for(DAYS_UNTIL_BIRTHDAY + 1)
            .context(json!({
                "personId": person.id,
                "personName": person.name,
                "variant": "across_years",
                "distinctYears": years.len(),
                "year": person.birth.0,
            })),
        );
    }
    Ok(candidates)
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn observes_leap_days_on_the_28th_of_common_years() {
        assert!(is_leap_day_observed(date(2025, 2, 28)));
        assert!(!is_leap_day_observed(date(2024, 2, 28)));
        assert!(!is_leap_day_observed(date(2000, 2, 28)));
        assert!(is_leap_day_observed(date(1900, 2, 28)));
        assert!(is_leap_day_observed(date(2100, 2, 28)));
        assert!(!is_leap_day_observed(date(2025, 2, 27)));
        assert!(!is_leap_day_observed(date(2025, 3, 28)));
    }

    #[test]
    fn looks_three_days_ahead_across_month_and_year_ends() {
        assert_eq!(day::plus_days(date(2026, 12, 30), DAYS_UNTIL_BIRTHDAY), date(2027, 1, 2));
        assert_eq!(day::plus_days(date(2025, 2, 25), DAYS_UNTIL_BIRTHDAY), date(2025, 2, 28));
        assert_eq!(day::plus_days(date(2028, 2, 26), DAYS_UNTIL_BIRTHDAY), date(2028, 2, 29));
        assert_eq!(day::plus_days(date(2025, 2, 26), DAYS_UNTIL_BIRTHDAY), date(2025, 3, 1));
    }

    #[test]
    fn spreads_twenty_five_photos_over_the_years() {
        let mut rng = rand::rng();
        assert_eq!(plan_years(vec![2025, 2020], &mut rng), (vec![2025, 2020], 5));
        assert_eq!(plan_years(vec![2025, 2024, 2023, 2022, 2021, 2020], &mut rng).1, 4);
        let thirteen: Vec<i64> = (2000..2013).rev().collect();
        assert_eq!(plan_years(thirteen.clone(), &mut rng), (thirteen, 1));
        let twenty_five: Vec<i64> = (2000..2025).rev().collect();
        assert_eq!(plan_years(twenty_five.clone(), &mut rng), (twenty_five, 1));
    }

    #[test]
    fn picks_twenty_five_random_years_newest_first() {
        let years: Vec<i64> = (1940..2026).rev().collect();
        let (picked, per_year) = plan_years(years.clone(), &mut rand::rng());
        assert_eq!((picked.len(), per_year), (25, 1));
        assert!(picked.windows(2).all(|pair| pair[0] > pair[1]));
        assert!(picked.iter().all(|year| years.contains(year)));
    }

    #[test]
    fn scores_like_gallery_across_years() {
        assert_eq!(score(3, 12), 342);
        assert!(score(1, 1) > 300);
    }
}
