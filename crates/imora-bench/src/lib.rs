//! the timing harness imora's benchmarks share with their node and python counterparts in
//! `bench/`, so every side is measured the same way: a warmup, batches sized to take at least
//! 10 ms, samples for a fixed time, and the median time per operation.
//!
//! each case prints one json line, `{"crate","case","impl":"imora","ns","samples"}`, that
//! `bench/report.ts` joins with the reference lines.

use std::hint::black_box;
use std::time::{Duration, Instant};

/// how long each case samples for, `BENCH_TIME_MS` or 2 seconds.
fn budget() -> Duration {
    let ms = std::env::var("BENCH_TIME_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(2000);
    Duration::from_millis(ms)
}

/// the benchmarks of one crate.
pub struct Bench {
    krate: &'static str,
    filter: Option<String>,
}

impl Bench {
    /// the crate's name as the report shows it, and the case filter from the command line, the
    /// first argument that is not a flag cargo passes.
    pub fn new(krate: &'static str) -> Self {
        let filter = std::env::args().skip(1).find(|a| !a.starts_with('-'));
        Self { krate, filter }
    }

    fn skip(&self, case: &str) -> bool {
        self.filter.as_deref().is_some_and(|filter| !case.contains(filter))
    }

    fn report(&self, case: &str, mut samples: Vec<f64>) {
        samples.sort_by(f64::total_cmp);
        let median = samples[samples.len() / 2];
        let line = serde_json::json!({
            "crate": self.krate,
            "case": case,
            "impl": "imora",
            "ns": median,
            "samples": samples.len(),
        });
        println!("{line}");
    }

    /// times `f` and prints its line, `f`'s result goes through `black_box` so it is not optimized
    /// away.
    pub fn run<T>(&self, case: &str, mut f: impl FnMut() -> T) {
        if self.skip(case) {
            return;
        }
        // warmup, and the batch size that takes at least 10 ms.
        let mut batch = 1u64;
        loop {
            let start = Instant::now();
            for _ in 0..batch {
                black_box(f());
            }
            if start.elapsed() >= Duration::from_millis(10) {
                break;
            }
            batch *= 2;
        }
        let budget = budget();
        let mut samples = Vec::new();
        let started = Instant::now();
        while started.elapsed() < budget || samples.len() < 5 {
            let start = Instant::now();
            for _ in 0..batch {
                black_box(f());
            }
            samples.push(start.elapsed().as_nanos() as f64 / batch as f64);
        }
        self.report(case, samples);
    }

    /// `run` for asynchronous work, sampled inside one `block_on` like code already on the runtime,
    /// each sample one awaited call as `benchAsync` does in `bench/js/harness.mjs`.
    pub fn run_async<T, F: Future<Output = T>>(
        &self,
        runtime: &tokio::runtime::Runtime,
        case: &str,
        mut f: impl FnMut() -> F,
    ) {
        if self.skip(case) {
            return;
        }
        let budget = budget();
        let samples = runtime.block_on(async {
            for _ in 0..3 {
                black_box(f().await);
            }
            let mut samples = Vec::new();
            let started = Instant::now();
            while started.elapsed() < budget || samples.len() < 5 {
                let start = Instant::now();
                black_box(f().await);
                samples.push(start.elapsed().as_nanos() as f64);
            }
            samples
        });
        self.report(case, samples);
    }
}
