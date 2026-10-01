//! `imora-ml`, gallery's machine learning service on its own: it only needs its model cache and
//! onnx runtime, so it can run on any machine the imora server reaches over http.
//!
//! - `imora-ml` serves `/ping` and `/predict` on `IMORA_ML_HOST`:`IMORA_ML_PORT` (`[::]:3003` by default).
//! - `imora-ml debug <step> <image>` prints a preprocessing step's bytes, compared with gallery's.

use std::io::IsTerminal;

use tracing_subscriber::EnvFilter;

/// mimalloc: faster than glibc's for the many small allocations of preprocessing, and it fragments
/// less while models load and unload.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("imora_ml=info")))
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .init();
    i915_submission();
    for (key, _) in std::env::vars() {
        // the host and port were immich's, the others are the server's.
        let renamed = match key.as_str() {
            "IMMICH_HOST" => Some("IMORA_ML_HOST"),
            "IMMICH_PORT" => Some("IMORA_ML_PORT"),
            _ => None,
        };
        if let Some(renamed) = renamed {
            tracing::warn!("{key} is not read by imora-ml, rename it to {renamed}");
        }
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    let runtime =
        tokio::runtime::Builder::new_multi_thread().enable_all().on_thread_start(imora_ml::flush_denormals).build()?;
    match args.first().map(String::as_str) {
        None => runtime.block_on(imora_ml::serve()),
        Some("debug") => imora_ml::debug(&args[1..]),
        Some("prepare") => imora_ml::prepare_child(args.get(1).map_or("", String::as_str)),
        Some(other) => anyhow::bail!("unknown command `{other}`, usage: imora-ml [debug <step> <image>]"),
    }
}

/// on i915, intel's runtime submits every allocation in the process with each run it gives
/// openvino's gpu plugin, unless direct submission is off.
fn i915_submission() {
    let i915 = std::fs::read_dir("/sys/class/drm").into_iter().flatten().filter_map(Result::ok).any(|entry| {
        entry.file_name().to_string_lossy().starts_with("renderD")
            && std::fs::canonicalize(entry.path().join("device/driver"))
                .is_ok_and(|driver| driver.file_name().is_some_and(|name| name == "i915"))
    });
    if !i915 {
        return;
    }
    for (key, value) in [("NEOReadDebugKeys", "1"), ("EnableDirectSubmission", "0")] {
        if std::env::var_os(key).is_none() {
            // before any other thread runs.
            unsafe { std::env::set_var(key, value) };
        }
    }
}
