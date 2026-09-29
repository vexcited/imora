//! `imora-core`'s own work per request: building the system config from its stored partial, which
//! gallery caches in memory (`getConfig({ withCache: true })`).

use imora_bench::Bench;
use serde_json::json;

fn main() {
    let bench = Bench::new("imora-core");
    // what production stores: a handful of overrides over the defaults.
    let partial = json!({
        "oauth": { "enabled": true, "autoLaunch": true, "clientId": "imora", "issuerUrl": "https://id.example.com" },
        "passwordLogin": { "enabled": false },
        "ffmpeg": { "accel": "qsv", "realtime": { "enabled": true } },
        "server": { "externalDomain": "https://photos.example.com" },
        "notifications": { "smtp": { "enabled": true, "from": "photos@example.com" } },
    });
    bench.run("build the system config", || imora_core::system_config::build(Some(&partial)));
    bench.run("build and deserialize the system config", || {
        imora_core::system_config::SystemConfig::from_overrides(Some(partial.clone())).expect("config")
    });
}
