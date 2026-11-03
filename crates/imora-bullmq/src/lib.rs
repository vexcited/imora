//! a bullmq 5.81.3 client: the same lua scripts, keys and msgpack arguments gallery's `Queue` and
//! `Worker` use, so both processes share one set of queues in redis.

use std::{collections::HashMap, sync::LazyLock};

use redis::{AsyncCommands, Script, aio::MultiplexedConnection};
use rmpv::Value as Pack;
use serde_json::{Map, Value};

/// the `name` gallery's worker registers, `ImmichWorker.Microservices`.
pub const WORKER_NAME: &str = "microservices";

macro_rules! script {
    ($name:literal) => {
        LazyLock::new(|| Script::new(include_str!(concat!("scripts/", $name, ".lua"))))
    };
}

static ADD_STANDARD: LazyLock<Script> = script!("addStandardJob");
static ADD_DELAYED: LazyLock<Script> = script!("addDelayedJob");
static ADD_PRIORITIZED: LazyLock<Script> = script!("addPrioritizedJob");
static MOVE_TO_ACTIVE: LazyLock<Script> = script!("moveToActive");
static MOVE_TO_FINISHED: LazyLock<Script> = script!("moveToFinished");
static EXTEND_LOCK: LazyLock<Script> = script!("extendLock");
static MOVE_STALLED: LazyLock<Script> = script!("moveStalledJobsToWait");
static PAUSE: LazyLock<Script> = script!("pause");
static DRAIN: LazyLock<Script> = script!("drain");
static CLEAN: LazyLock<Script> = script!("cleanJobsInSet");
static GET_COUNTS: LazyLock<Script> = script!("getCounts");
static GET_JOBS: LazyLock<Script> = script!("getJobs");
static GET_STATE: LazyLock<Script> = script!("getStateV2");
static REMOVE: LazyLock<Script> = script!("removeJob");

/// `defaultJobOptions` of gallery's bull config.
pub fn default_options() -> Map<String, Value> {
    let mut options = Map::new();
    options.insert("attempts".into(), Value::from(1));
    options.insert("removeOnComplete".into(), Value::Bool(true));
    options.insert("removeOnFail".into(), Value::Bool(false));
    options
}

/// a job as bullmq's `Job.fromJSON` reads its hash.
#[derive(Debug, Clone)]
pub struct Job {
    pub id: String,
    pub name: String,
    pub data: Value,
    pub opts: Map<String, Value>,
    pub timestamp: i64,
}

impl Job {
    fn from_hash(id: String, fields: HashMap<String, String>) -> Self {
        let data =
            fields.get("data").and_then(|data| serde_json::from_str(data).ok()).unwrap_or(Value::Object(Map::new()));
        let opts = fields
            .get("opts")
            .and_then(|opts| serde_json::from_str::<Map<String, Value>>(opts).ok())
            .unwrap_or_default();
        let timestamp = fields.get("timestamp").and_then(|t| t.parse().ok()).unwrap_or(0);
        Self { id, name: fields.get("name").cloned().unwrap_or_default(), data, opts, timestamp }
    }
}

/// what `moveToActive` and a fetching `moveToFinished` hand back.
pub struct Next {
    pub job: Option<Job>,
    pub delay_until: i64,
}

#[derive(Clone)]
pub struct Queue {
    pub name: String,
    prefix: String,
    conn: MultiplexedConnection,
}

impl Queue {
    pub fn new(prefix: &str, name: &str, conn: MultiplexedConnection) -> Self {
        Self { name: name.to_owned(), prefix: prefix.to_owned(), conn }
    }

    pub fn key(&self, suffix: &str) -> String {
        format!("{}:{}:{suffix}", self.prefix, self.name)
    }

    /// `clientName()`: the prefix and the base64 queue name, what `getWorkers` matches on.
    pub fn client_name(&self) -> String {
        use base64::Engine;
        format!("{}:{}", self.prefix, base64::engine::general_purpose::STANDARD.encode(&self.name))
    }

    /// `Queue.add`: the default options, then the job's, then its `jobId`.
    pub async fn add(&self, name: &str, data: &Value, options: Map<String, Value>) -> redis::RedisResult<String> {
        let mut opts = default_options();
        opts.extend(options);
        // `new Job` puts `attempts: 0` first, then every option over it.
        let mut encoded = Map::new();
        encoded.insert("attempts".into(), Value::from(0));
        encoded.extend(opts);
        let job_id = encoded.get("jobId").and_then(Value::as_str).map(str::to_owned);
        let dedup = encoded.get("deduplication").and_then(|d| d.get("id")).and_then(Value::as_str).map(str::to_owned);
        if let Some(dedup) = encoded.remove("deduplication") {
            encoded.insert("de".into(), dedup);
        }
        let timestamp = jiff::Timestamp::now().as_millisecond();

        let args = Pack::Array(vec![
            Pack::from(self.key("")),
            Pack::from(job_id.clone().unwrap_or_default()),
            Pack::from(name),
            Pack::from(timestamp),
            Pack::Nil,
            Pack::Nil,
            Pack::Nil,
            Pack::Nil,
            dedup.map_or(Pack::Nil, |id| Pack::from(format!("{}:{id}", self.key("de")))),
        ]);
        let data = serde_json::to_string(data).expect("json");
        let opts_pack = pack_json(&Value::Object(encoded.clone()));

        let delay = encoded.get("delay").and_then(Value::as_f64).unwrap_or(0.0);
        let priority = encoded.get("priority").and_then(Value::as_f64).unwrap_or(0.0);
        let mut invocation;
        if delay > 0.0 {
            invocation = ADD_DELAYED.prepare_invoke();
            for key in ["marker", "meta", "id", "delayed", "completed", "events"] {
                invocation.key(self.key(key));
            }
        } else if priority != 0.0 {
            invocation = ADD_PRIORITIZED.prepare_invoke();
            for key in ["marker", "meta", "id", "prioritized", "delayed", "completed", "active", "events", "pc"] {
                invocation.key(self.key(key));
            }
        } else {
            invocation = ADD_STANDARD.prepare_invoke();
            for key in ["wait", "paused", "meta", "id", "completed", "delayed", "active", "events", "marker"] {
                invocation.key(self.key(key));
            }
        }
        invocation.arg(pack(&args)).arg(data).arg(opts_pack);
        let mut conn = self.conn.clone();
        let result: redis::Value = invocation.invoke_async(&mut conn).await?;
        match result {
            redis::Value::Int(code) if code < 0 => Err(redis::RedisError::from((
                redis::ErrorKind::Client,
                "addJob",
                format!("Unknown code {code} error for {}. addJob", job_id.unwrap_or_default()),
            ))),
            other => Ok(redis::from_redis_value::<String>(other).unwrap_or_default()),
        }
    }

    /// `pause(true)` / `pause(false)`.
    pub async fn set_paused(&self, paused: bool) -> redis::RedisResult<()> {
        let (src, dst) = if paused { ("wait", "paused") } else { ("paused", "wait") };
        let mut invocation = PAUSE.prepare_invoke();
        for key in [src, dst, "meta", "prioritized", "events", "delayed", "marker"] {
            invocation.key(self.key(key));
        }
        invocation.arg(if paused { "paused" } else { "resumed" });
        let mut conn = self.conn.clone();
        invocation.invoke_async::<()>(&mut conn).await
    }

    pub async fn is_paused(&self) -> redis::RedisResult<bool> {
        let mut conn = self.conn.clone();
        conn.hexists(self.key("meta"), "paused").await
    }

    pub async fn drain(&self, delayed: bool) -> redis::RedisResult<()> {
        let mut invocation = DRAIN.prepare_invoke();
        for key in ["wait", "paused", "delayed", "prioritized", "repeat"] {
            invocation.key(self.key(key));
        }
        invocation.arg(self.key("")).arg(if delayed { "1" } else { "0" });
        let mut conn = self.conn.clone();
        invocation.invoke_async::<()>(&mut conn).await
    }

    /// `clean(0, 1000, type)`.
    pub async fn clean(&self, kind: &str, limit: i64) -> redis::RedisResult<Vec<String>> {
        let kind = if kind == "waiting" { "wait" } else { kind };
        let timestamp = jiff::Timestamp::now().as_millisecond();
        let mut invocation = CLEAN.prepare_invoke();
        invocation
            .key(self.key(kind))
            .key(self.key("events"))
            .key(self.key("repeat"))
            .arg(self.key(""))
            .arg(timestamp)
            .arg(limit.min(10_000))
            .arg(kind);
        let mut conn = self.conn.clone();
        invocation.invoke_async(&mut conn).await
    }

    /// `getJobCounts(...types)`, in the order bullmq sanitizes them to.
    pub async fn counts(&self, types: &[&str]) -> redis::RedisResult<Vec<(String, i64)>> {
        let types = sanitize(types);
        let mut invocation = GET_COUNTS.prepare_invoke();
        invocation.key(self.key(""));
        for kind in &types {
            invocation.arg(if kind == "waiting" { "wait" } else { kind.as_str() });
        }
        let mut conn = self.conn.clone();
        let counts: Vec<i64> = invocation.invoke_async(&mut conn).await?;
        Ok(types.into_iter().zip(counts).collect())
    }

    /// `getJobs(types, start, end, asc)`: jobs grouped by type, in the order given.
    pub async fn jobs(&self, types: &[&str], start: i64, end: i64, asc: bool) -> redis::RedisResult<Vec<Job>> {
        let types = sanitize(types);
        let mut unique: Vec<&str> = Vec::new();
        for kind in &types {
            let kind = if kind == "waiting" { "wait" } else { kind.as_str() };
            if !unique.contains(&kind) {
                unique.push(kind);
            }
        }
        let mut invocation = GET_JOBS.prepare_invoke();
        invocation.key(self.key("")).arg(start).arg(end).arg(if asc { "1" } else { "0" }).arg(5);
        for kind in unique {
            invocation.arg(kind);
        }
        let mut conn = self.conn.clone();
        let groups: Vec<Vec<(String, Vec<String>)>> = invocation.invoke_async(&mut conn).await?;
        Ok(groups.into_iter().flatten().map(|(id, fields)| Job::from_hash(id, pairs(fields))).collect())
    }

    pub async fn job(&self, id: &str) -> redis::RedisResult<Option<Job>> {
        let mut conn = self.conn.clone();
        let fields: HashMap<String, String> = conn.hgetall(self.key(id)).await?;
        Ok((!fields.is_empty()).then(|| Job::from_hash(id.to_owned(), fields)))
    }

    /// `getState(jobId)`.
    pub async fn state(&self, id: &str) -> redis::RedisResult<String> {
        let mut invocation = GET_STATE.prepare_invoke();
        for key in ["completed", "failed", "delayed", "active", "wait", "paused", "waiting-children", "prioritized"] {
            invocation.key(self.key(key));
        }
        invocation.arg(id);
        let mut conn = self.conn.clone();
        invocation.invoke_async(&mut conn).await
    }

    pub async fn remove(&self, id: &str) -> redis::RedisResult<i64> {
        let mut invocation = REMOVE.prepare_invoke();
        invocation.key(self.key(id)).key(self.key("repeat")).arg(id).arg(1).arg(self.key(""));
        let mut conn = self.conn.clone();
        invocation.invoke_async(&mut conn).await
    }

    /// the active list, for gallery's orphan and dangling entry repairs.
    pub async fn active_ids(&self) -> redis::RedisResult<Vec<String>> {
        let mut conn = self.conn.clone();
        conn.lrange(self.key("active"), 0, -1).await
    }

    pub async fn lrem_active(&self, id: &str) -> redis::RedisResult<i64> {
        let mut conn = self.conn.clone();
        conn.lrem(self.key("active"), 0, id).await
    }

    pub async fn exists(&self, suffix: &str) -> redis::RedisResult<bool> {
        let mut conn = self.conn.clone();
        conn.exists(self.key(suffix)).await
    }

    pub async fn srem_stalled(&self, id: &str) -> redis::RedisResult<i64> {
        let mut conn = self.conn.clone();
        conn.srem(self.key("stalled"), id).await
    }

    /// `moveToActive`: locks the next job for `token`.
    pub async fn move_to_active(&self, token: &str, lock_duration: i64) -> redis::RedisResult<Next> {
        let mut invocation = MOVE_TO_ACTIVE.prepare_invoke();
        for key in [
            "wait",
            "active",
            "prioritized",
            "events",
            "stalled",
            "limiter",
            "delayed",
            "paused",
            "meta",
            "pc",
            "marker",
        ] {
            invocation.key(self.key(key));
        }
        let opts = Pack::Map(vec![
            (Pack::from("token"), Pack::from(token)),
            (Pack::from("lockDuration"), Pack::from(lock_duration)),
            (Pack::from("limiter"), Pack::Nil),
            (Pack::from("name"), Pack::from(WORKER_NAME)),
        ]);
        invocation.arg(self.key("")).arg(jiff::Timestamp::now().as_millisecond()).arg(pack(&opts));
        let mut conn = self.conn.clone();
        let raw: redis::Value = invocation.invoke_async(&mut conn).await?;
        Ok(next_job(raw))
    }

    /// `moveToFinished` for a completed job. `fetch_next` returns the following job.
    pub async fn complete(
        &self,
        job: &Job,
        token: &str,
        lock_duration: i64,
        fetch_next: bool,
    ) -> redis::RedisResult<Next> {
        self.finish(job, token, lock_duration, fetch_next, None).await
    }

    /// `moveToFailed` without retries, as gallery runs every job once.
    pub async fn fail(
        &self,
        job: &Job,
        token: &str,
        lock_duration: i64,
        fetch_next: bool,
        reason: &str,
    ) -> redis::RedisResult<Next> {
        self.finish(job, token, lock_duration, fetch_next, Some(reason)).await
    }

    /// `moveToFinished`, to `failed` with a reason, else to `completed`.
    async fn finish(
        &self,
        job: &Job,
        token: &str,
        lock_duration: i64,
        fetch_next: bool,
        failed: Option<&str>,
    ) -> redis::RedisResult<Next> {
        let target = if failed.is_some() { "failed" } else { "completed" };
        let mut invocation = MOVE_TO_FINISHED.prepare_invoke();
        for key in ["wait", "active", "prioritized", "events", "stalled", "limiter", "delayed", "paused", "meta", "pc"]
        {
            invocation.key(self.key(key));
        }
        invocation
            .key(self.key(target))
            .key(self.key(&job.id))
            .key(self.key(&format!("metrics:{target}")))
            .key(self.key("marker"));

        // a kept failure under a fixed id would swallow every later add of that id.
        let keep = match failed {
            Some(_) if job.opts.contains_key("jobId") => keep_jobs(Some(&Value::Bool(true))),
            Some(_) => keep_jobs(job.opts.get("removeOnFail")),
            None => keep_jobs(job.opts.get("removeOnComplete")),
        };
        let attempts = job.opts.get("attempts").and_then(Value::as_i64).unwrap_or(0);
        let opts = Pack::Map(vec![
            (Pack::from("token"), Pack::from(token)),
            (Pack::from("name"), Pack::from(WORKER_NAME)),
            (Pack::from("keepJobs"), keep),
            (Pack::from("limiter"), Pack::Nil),
            (Pack::from("lockDuration"), Pack::from(lock_duration)),
            (Pack::from("attempts"), Pack::from(attempts)),
            (Pack::from("maxMetricsSize"), Pack::from("")),
            (Pack::from("fpof"), Pack::from(false)),
            (Pack::from("cpof"), Pack::from(false)),
            (Pack::from("idof"), Pack::from(false)),
            (Pack::from("rdof"), Pack::from(false)),
        ]);
        invocation
            .arg(&job.id)
            .arg(jiff::Timestamp::now().as_millisecond())
            .arg(if failed.is_some() { "failedReason" } else { "returnvalue" })
            .arg(failed.unwrap_or("null"))
            .arg(target)
            .arg(if fetch_next { 1 } else { 0 })
            .arg(self.key(""))
            .arg(pack(&opts));
        let mut conn = self.conn.clone();
        let raw: redis::Value = invocation.invoke_async(&mut conn).await?;
        if let redis::Value::Int(code) = raw
            && code < 0
        {
            return Err(redis::RedisError::from((
                redis::ErrorKind::Client,
                "moveToFinished",
                format!("code {code} for job {}", job.id),
            )));
        }
        Ok(next_job(raw))
    }

    pub async fn extend_lock(&self, id: &str, token: &str, duration: i64) -> redis::RedisResult<i64> {
        let mut invocation = EXTEND_LOCK.prepare_invoke();
        invocation.key(format!("{}:lock", self.key(id))).key(self.key("stalled")).arg(token).arg(duration).arg(id);
        let mut conn = self.conn.clone();
        invocation.invoke_async(&mut conn).await
    }

    pub async fn move_stalled(&self, interval: i64) -> redis::RedisResult<()> {
        let mut invocation = MOVE_STALLED.prepare_invoke();
        for key in ["stalled", "wait", "active", "stalled-check", "meta", "paused", "marker", "events", "repeat"] {
            invocation.key(self.key(key));
        }
        invocation.arg(1).arg(self.key("")).arg(jiff::Timestamp::now().as_millisecond()).arg(interval);
        let mut conn = self.conn.clone();
        invocation.invoke_async::<()>(&mut conn).await
    }
}

/// `getKeepJobs(shouldRemove, undefined)`.
fn keep_jobs(remove: Option<&Value>) -> Pack {
    match remove {
        Some(Value::Object(map)) => {
            Pack::Map(map.iter().map(|(key, value)| (Pack::from(key.as_str()), json_to_pack(value))).collect())
        }
        Some(Value::Number(count)) => {
            Pack::Map(vec![(Pack::from("count"), json_to_pack(&Value::Number(count.clone())))])
        }
        Some(Value::Bool(true)) => Pack::Map(vec![(Pack::from("count"), Pack::from(0))]),
        _ => Pack::Map(vec![(Pack::from("count"), Pack::from(-1))]),
    }
}

/// `sanitizeJobTypes`: `waiting` brings `paused` along, duplicates drop.
fn sanitize(types: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut all: Vec<&str> = types.to_vec();
    if all.contains(&"waiting") {
        all.push("paused");
    }
    for kind in all {
        if !out.iter().any(|seen| seen == kind) {
            out.push(kind.to_owned());
        }
    }
    out
}

fn pairs(fields: Vec<String>) -> HashMap<String, String> {
    fields.chunks(2).filter(|pair| pair.len() == 2).map(|pair| (pair[0].clone(), pair[1].clone())).collect()
}

/// `raw2NextJobData`: `[hash, id, rateLimitDelay, delayUntil]`.
fn next_job(raw: redis::Value) -> Next {
    let redis::Value::Array(items) = raw else {
        return Next { job: None, delay_until: 0 };
    };
    let delay_until = items.get(3).and_then(|v| redis::from_redis_value::<i64>(v.clone()).ok()).unwrap_or(0);
    let job = match (items.first(), items.get(1)) {
        (Some(redis::Value::Array(fields)), Some(id)) => {
            let fields: Vec<String> = fields.iter().filter_map(|v| redis::from_redis_value(v.clone()).ok()).collect();
            let id: String = redis::from_redis_value(id.clone()).unwrap_or_default();
            Some(Job::from_hash(id, pairs(fields)))
        }
        _ => None,
    };
    Next { job, delay_until }
}

fn pack(value: &Pack) -> Vec<u8> {
    let mut out = Vec::new();
    rmpv::encode::write_value(&mut out, value).expect("in memory");
    out
}

fn pack_json(value: &Value) -> Vec<u8> {
    pack(&json_to_pack(value))
}

/// msgpackr's view of a json value: integers stay integers, other numbers are float64.
fn json_to_pack(value: &Value) -> Pack {
    match value {
        Value::Null => Pack::Nil,
        Value::Bool(b) => Pack::Boolean(*b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Pack::from(i)
            } else if let Some(u) = n.as_u64() {
                Pack::from(u)
            } else {
                let f = n.as_f64().unwrap_or(f64::NAN);
                if f.is_finite() && f.fract() == 0.0 && f.abs() < 9.2e18 { Pack::from(f as i64) } else { Pack::F64(f) }
            }
        }
        Value::String(s) => Pack::from(s.as_str()),
        Value::Array(items) => Pack::Array(items.iter().map(json_to_pack).collect()),
        Value::Object(map) => Pack::Map(map.iter().map(|(k, v)| (Pack::from(k.as_str()), json_to_pack(v))).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_match_bullmq() {
        // the sha gallery's ioredis registers for `addStandardJob:5.81.3`.
        assert_eq!(ADD_STANDARD.get_hash(), "808626431266f2e834f108cac6b35ce556927132");
    }

    #[test]
    fn sanitizes_like_bullmq() {
        assert_eq!(
            sanitize(&["active", "completed", "failed", "delayed", "waiting", "paused"]),
            ["active", "completed", "failed", "delayed", "waiting", "paused"]
        );
        assert_eq!(sanitize(&["waiting"]), ["waiting", "paused"]);
    }

    #[test]
    fn keeps_jobs_like_bullmq() {
        assert_eq!(keep_jobs(Some(&Value::Bool(true))), Pack::Map(vec![(Pack::from("count"), Pack::from(0))]));
        assert_eq!(keep_jobs(Some(&Value::Bool(false))), Pack::Map(vec![(Pack::from("count"), Pack::from(-1))]));
        assert_eq!(keep_jobs(None), Pack::Map(vec![(Pack::from("count"), Pack::from(-1))]));
    }

    /// a failure lands in `failed` with its reason, unless a fixed id would then swallow later adds.
    #[tokio::test]
    #[ignore = "needs a redis in IMORA_TEST_REDIS_URL"]
    async fn fails_a_job_into_failed() {
        let url = std::env::var("IMORA_TEST_REDIS_URL").expect("IMORA_TEST_REDIS_URL");
        let conn = redis::Client::open(url).unwrap().get_multiplexed_async_connection().await.unwrap();
        let queue = Queue::new("imora-test", &format!("fail-{}", jiff::Timestamp::now().as_millisecond()), conn);

        let id = queue.add("Plain", &Value::Null, Map::new()).await.unwrap();
        let job = queue.move_to_active("token", 30_000).await.unwrap().job.unwrap();
        queue.fail(&job, "token", 30_000, false, "boom").await.unwrap();
        assert_eq!(queue.state(&id).await.unwrap(), "failed");
        assert_eq!(queue.counts(&["failed"]).await.unwrap(), [("failed".to_string(), 1)]);

        let mut fixed = Map::new();
        fixed.insert("jobId".into(), Value::from("fixed"));
        queue.add("Fixed", &Value::Null, fixed.clone()).await.unwrap();
        let job = queue.move_to_active("token", 30_000).await.unwrap().job.unwrap();
        queue.fail(&job, "token", 30_000, false, "boom").await.unwrap();
        assert!(queue.job("fixed").await.unwrap().is_none());
        queue.add("Fixed", &Value::Null, fixed).await.unwrap();
        assert_eq!(queue.state("fixed").await.unwrap(), "waiting");

        queue.drain(true).await.unwrap();
        queue.clean("failed", 1000).await.unwrap();
    }
}
