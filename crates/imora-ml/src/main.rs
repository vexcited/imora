//! `imora-ml`, gallery's machine learning service on its own: it only needs its model cache and
//! onnx runtime, so it can run on any machine the imora server reaches over http.
//!
//! - `imora-ml` serves `/ping` and `/predict` on `IMMICH_HOST`:`IMMICH_PORT` (`[::]:3003` by default).
//! - `imora-ml debug <step> <image>` prints a preprocessing step's bytes, compared with gallery's.

use std::io::IsTerminal;

use tracing_subscriber::EnvFilter;

/// mimalloc: faster than glibc's for the many small allocations of preprocessing, and it fragments
/// less while models load and unload.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("imora_ml=info")))
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => imora_ml::serve().await,
        Some("debug") => imora_ml::debug(&args[1..]),
        Some(other) => anyhow::bail!("unknown command `{other}`, usage: imora-ml [debug <step> <image>]"),
    }
}
