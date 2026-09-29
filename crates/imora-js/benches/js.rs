//! `imora-js` against v8's own `JSON.stringify`, `Number#toString`, `Number()` and
//! `Date#toISOString`, see `bench/js/js.mjs`.

use imora_bench::Bench;
use serde_json::Value;

fn fixture(name: &str) -> Value {
    let path = format!("{}/../../bench/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).expect("fixture")).expect("json")
}

/// the numbers every side formats: embedding-like floats, coordinates, sizes and small integers.
fn numbers() -> Vec<f64> {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    (0..10_000)
        .map(|i| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let unit = (state >> 11) as f64 / (1u64 << 53) as f64;
            match i % 4 {
                0 => unit * 2.0 - 1.0,
                1 => unit * 360.0 - 180.0,
                2 => (unit * 1e10).floor(),
                _ => (unit * 100.0).floor(),
            }
        })
        .collect()
}

fn main() {
    let bench = Bench::new("imora-js");
    let search = fixture("search-metadata.json");
    let bucket = fixture("timeline-bucket.json");
    bench.run("stringify search metadata (250 assets, 350 KB)", || imora_js::stringify(&search));
    if std::env::var("BENCH_SERDE").is_ok() {
        bench.run("serde_json to_vec search metadata", || serde_json::to_vec(&search).expect("json"));
    }
    bench.run("stringify timeline bucket (227 assets, 52 KB)", || imora_js::stringify(&bucket));

    let numbers = numbers();
    bench.run("number to string x10k", || numbers.iter().map(|&n| imora_js::number_to_string(n).len()).sum::<usize>());
    let texts: Vec<String> = numbers.iter().map(|&n| imora_js::number_to_string(n)).collect();
    bench.run("Number() parse x10k", || texts.iter().map(|t| imora_js::parse_number(t)).sum::<f64>());
    let stamps: Vec<jiff::Timestamp> = numbers
        .iter()
        .map(|&n| jiff::Timestamp::from_millisecond((n.abs() * 1e3) as i64 % 4_000_000_000_000).expect("in range"))
        .collect();
    bench.run("Date toISOString x10k", || stamps.iter().map(|&t| imora_js::iso(t).len()).sum::<usize>());
}
