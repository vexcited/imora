//! `imora-library`'s request validation against gallery's zod schemas, see `bench/js/validation.mjs`:
//! the timeline bucket query every scroll of the photos page sends, valid and invalid.

use imora_bench::Bench;
use imora_core::http::validate::parse_query;
use imora_library::timeline::TimeBucketAssetQuery;

fn main() {
    let bench = Bench::new("imora-library");
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let fixture: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{root}/bench/fixtures/validation.json")).expect("fixture"),
    )
    .expect("json");
    let good = fixture["timeBucketQuery"].as_object().expect("object").clone();
    let bad = fixture["badTimeBucketQuery"].as_object().expect("object").clone();
    assert!(parse_query::<TimeBucketAssetQuery>(&good).is_ok());
    assert!(parse_query::<TimeBucketAssetQuery>(&bad).is_err());
    bench.run("validate a timeline bucket query", || parse_query::<TimeBucketAssetQuery>(&good).is_ok());
    bench.run("reject an invalid timeline bucket query", || parse_query::<TimeBucketAssetQuery>(&bad).is_err());
}
