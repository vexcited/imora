//! `imora-user-agent` against gallery's `getUserAgentDetails` over ua-parser-js 2.0.10, see
//! `bench/js/user-agent.mjs`, on the 7,980 agents of the parity corpus.

use std::io::Read;

use http::{HeaderMap, HeaderValue};
use imora_bench::Bench;

fn main() {
    let bench = Bench::new("imora-user-agent");
    let mut json = String::new();
    flate2::read::GzDecoder::new(&include_bytes!("../src/cases.json.gz")[..]).read_to_string(&mut json).expect("gzip");
    let cases: Vec<Vec<serde_json::Value>> = serde_json::from_str(&json).expect("json");
    let headers: Vec<HeaderMap> = cases
        .iter()
        .filter_map(|case| case[0].as_str())
        .filter_map(|agent| HeaderValue::from_str(agent).ok())
        .map(|value| {
            let mut map = HeaderMap::new();
            map.insert(http::header::USER_AGENT, value);
            map
        })
        .collect();
    let chrome = headers
        .iter()
        .find(|h| h[http::header::USER_AGENT].to_str().is_ok_and(|a| a.contains("Chrome/") && a.contains("Mac OS X")))
        .expect("a chrome agent")
        .clone();
    bench.run("one chrome agent", || imora_user_agent::device_details(&chrome));
    bench.run(&format!("{} corpus agents", headers.len()), || {
        headers.iter().map(|h| imora_user_agent::device_details(h).device_type.len()).sum::<usize>()
    });
}
