//! `imora-bullmq` against bullmq 5.81.3's `Queue` and `Worker`, see `bench/js/bullmq.mjs`: both run
//! the same lua scripts on the same redis (`REDIS_URL`, the dev redis on 6390 by default), one
//! call at a time, so the difference is each client's own work around a round trip.

use imora_bench::Bench;
use imora_bullmq::Queue;
use serde_json::{Map, Value, json};

fn main() {
    let bench = Bench::new("imora-bullmq");
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime");
    let url = std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6390/15".into());
    let client = redis::Client::open(url).expect("redis url");
    let conn = runtime.block_on(client.get_multiplexed_async_connection()).expect("redis");
    let queue = Queue::new("bench_imora", "thumbnailGeneration", conn.clone());
    let data = json!({ "id": "0b2c4d6e-8f10-4a12-9b14-16c18d20e222", "source": "upload" });
    let options = || {
        let mut options = Map::new();
        options.insert("removeOnComplete".into(), Value::Bool(true));
        options
    };
    let flush = || {
        let mut conn = conn.clone();
        runtime.block_on(async {
            let keys: Vec<String> =
                redis::cmd("KEYS").arg("bench_imora:*").query_async(&mut conn).await.unwrap_or_default();
            if !keys.is_empty() {
                let _: () = redis::cmd("DEL").arg(keys).query_async(&mut conn).await.expect("del");
            }
        });
    };

    bench.run_async(&runtime, "redis ping round trip", || {
        let mut conn = conn.clone();
        async move { redis::cmd("PING").query_async::<String>(&mut conn).await.expect("ping") }
    });
    flush();
    bench.run_async(&runtime, "add a job", || async {
        queue.add("AssetGenerateThumbnails", &data, options()).await.expect("add")
    });
    flush();
    bench.run_async(&runtime, "add, fetch and complete a job", || async {
        queue.add("AssetGenerateThumbnails", &data, options()).await.expect("add");
        let next = queue.move_to_active("bench-token", 30_000).await.expect("fetch");
        let job = next.job.expect("a job");
        queue.complete(&job, "bench-token", 30_000, false).await.expect("complete");
    });
    flush();
}
