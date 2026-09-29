//! the rewrite every mobile sync row goes through, postgres's `json_build_object` text to
//! `JSON.stringify`'s, against gallery's `JSON.parse` then `JSON.stringify`, see
//! `bench/js/sync.mjs`.

use imora_bench::Bench;

fn main() {
    let bench = Bench::new("imora-sync");
    let text = {
        let file = std::fs::File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/../../bench/fixtures/sync-rows.txt.gz"))
            .expect("fixture");
        std::io::read_to_string(flate2::read::GzDecoder::new(file)).expect("gzip")
    };
    let rows: Vec<&str> = text.lines().collect();
    bench.run("rewrite 3000 asset and exif rows (1.8 MB)", || {
        rows.iter().map(|row| imora_js::restringify(row).expect("json").len()).sum::<usize>()
    });
    if std::env::var("BENCH_BEFORE").is_ok() {
        bench.run("rewrite 3000 asset and exif rows, parse then stringify", || {
            rows.iter()
                .map(|row| imora_js::stringify(&serde_json::from_str::<serde_json::Value>(row).expect("json")).len())
                .sum::<usize>()
        });
    }
}
