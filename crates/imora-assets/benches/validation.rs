//! `imora-assets`' request validation against gallery's zod schemas, see `bench/js/validation.mjs`:
//! a bulk update of 100 photos, marking them favorites with a rating and a description.

use imora_assets::BulkUpdate;
use imora_bench::Bench;
use imora_core::http::validate::parse;
use serde_json::json;

fn main() {
    let bench = Bench::new("imora-assets");
    let ids: Vec<String> = (0..100).map(|i| format!("0b2c4d6e-8f10-4a12-9b14-{i:012}")).collect();
    let body = json!({ "ids": ids, "isFavorite": true, "rating": 4, "description": "Summer in Lisbon" });
    assert!(parse::<BulkUpdate>(Some(&body)).is_ok());
    bench.run("validate a bulk update of 100 photos", || parse::<BulkUpdate>(Some(&body)).is_ok());
}
