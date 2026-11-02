use imora_core::db::raw::Sql;

use super::builder::{self, Built, Options};

/// `AssetFilter`. the taken bounds are the dates `new Date(...)` gives, compared with
/// `localDateTime`, the end exclusive. a `Some(None)` place, camera or rating asks for no value,
/// an empty string for no filter.
#[derive(Clone, Copy, Default)]
pub struct AssetFilter<'a> {
    pub taken_after: Option<&'a str>,
    pub taken_before: Option<&'a str>,
    pub country: Option<Option<&'a str>>,
    pub state: Option<Option<&'a str>>,
    pub city: Option<Option<&'a str>>,
    pub make: Option<Option<&'a str>>,
    pub model: Option<Option<&'a str>>,
    pub lens_model: Option<Option<&'a str>>,
    pub rating: Option<Option<i64>>,
}

impl<'a> AssetFilter<'a> {
    /// only the taken range.
    pub fn taken(taken_after: Option<&'a str>, taken_before: Option<&'a str>) -> Self {
        Self { taken_after, taken_before, ..Default::default() }
    }

    /// the filter keys of the flat search options.
    pub fn of(options: &'a Options) -> Self {
        let text = |value: &'a Option<Option<String>>| value.as_ref().map(Option::as_deref);
        Self {
            taken_after: options.taken_after.as_deref(),
            taken_before: options.taken_before.as_deref(),
            country: text(&options.country),
            state: text(&options.state),
            city: text(&options.city),
            make: text(&options.make),
            model: text(&options.model),
            lens_model: text(&options.lens_model),
            rating: options.rating,
        }
    }

    /// `assetFilterConditions`, one condition per active filter.
    pub fn conditions(&self, sql: &mut Sql) -> Vec<String> {
        let mut conditions = Vec::new();
        if let Some(after) = self.taken_after.filter(|a| !a.is_empty()) {
            conditions.push(format!(r#""asset"."localDateTime" >= {}::timestamptz"#, sql.param(after)));
        }
        if let Some(before) = self.taken_before.filter(|b| !b.is_empty()) {
            conditions.push(format!(r#""asset"."localDateTime" < {}::timestamptz"#, sql.param(before)));
        }

        let mut exif = Vec::new();
        for (column, value) in [
            ("country", self.country),
            ("state", self.state),
            ("city", self.city),
            ("make", self.make),
            ("model", self.model),
            ("lensModel", self.lens_model),
        ] {
            match value {
                Some(None) => exif.push(format!(r#""asset_exif"."{column}" is null"#)),
                Some(Some(value)) if !value.is_empty() => {
                    exif.push(format!(r#""asset_exif"."{column}" = {}"#, sql.param(value)))
                }
                _ => {}
            }
        }
        match self.rating {
            Some(None) => exif.push(r#""asset_exif"."rating" is null"#.into()),
            Some(Some(rating)) => exif.push(format!(r#""asset_exif"."rating" >= {}::integer"#, sql.param(rating))),
            None => {}
        }
        if !exif.is_empty() {
            // kysely's `and` of a single condition leaves out the parentheses.
            let inner = if exif.len() == 1 { exif.remove(0) } else { format!("({})", exif.join(" and ")) };
            conditions.push(format!(
                r#"exists (select from "asset_exif" where "asset_exif"."assetId" = "asset"."id" and {inner})"#
            ));
        }
        conditions
    }
}

/// `without(options, ...assetFilterKeys)`.
pub fn without_filter(options: &Options) -> Options {
    Options {
        taken_after: None,
        taken_before: None,
        country: None,
        state: None,
        city: None,
        make: None,
        model: None,
        lens_model: None,
        rating: None,
        ..options.clone()
    }
}

/// `searchAssetBuilderWithLocalTaken`: the flat search with its taken range swapped for this one.
pub fn build_with_local_taken(sql: &mut Sql, options: &Options) -> Built {
    let legacy = Options { taken_after: None, taken_before: None, ..options.clone() };
    let mut built = builder::build(sql, &legacy);
    let taken = AssetFilter::taken(options.taken_after.as_deref(), options.taken_before.as_deref());
    built.conditions.extend(taken.conditions(sql));
    built
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taken_range_is_local_with_an_exclusive_end() {
        let mut sql = Sql::default();
        let conditions =
            AssetFilter::taken(Some("2024-01-01T00:00:00.000Z"), Some("2024-02-01T00:00:00.000Z")).conditions(&mut sql);
        assert_eq!(
            conditions,
            [r#""asset"."localDateTime" >= $1::timestamptz"#, r#""asset"."localDateTime" < $2::timestamptz"#]
        );
    }

    #[test]
    fn exif_filters_share_one_exists() {
        let mut sql = Sql::default();
        let filter = AssetFilter {
            country: Some(Some("France")),
            city: Some(Some("")),
            model: Some(None),
            rating: Some(Some(3)),
            ..Default::default()
        };
        assert_eq!(
            filter.conditions(&mut sql),
            [
                r#"exists (select from "asset_exif" where "asset_exif"."assetId" = "asset"."id" and ("asset_exif"."country" = $1 and "asset_exif"."model" is null and "asset_exif"."rating" >= $2::integer))"#
            ]
        );

        let mut sql = Sql::default();
        let filter = AssetFilter { rating: Some(None), ..Default::default() };
        assert_eq!(
            filter.conditions(&mut sql),
            [
                r#"exists (select from "asset_exif" where "asset_exif"."assetId" = "asset"."id" and "asset_exif"."rating" is null)"#
            ]
        );
    }
}
