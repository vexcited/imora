//! bullmq's `Worker` loop for the queues imora has handlers for: fetch with `moveToActive`, run,
//! complete or fail, renew the lock, and recover stalled jobs.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use futures_util::{FutureExt, future::BoxFuture};
use serde_json::Value;
use tokio::sync::Notify;

use imora_bullmq::Queue;

use crate::state::AppState;

/// what a handler reports, `JobStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobStatus {
    Success,
    Skipped,
    Failed,
    /// the handler returned nothing, so no follow ups run.
    None,
}

pub type Handler = fn(AppState, Value) -> BoxFuture<'static, anyhow::Result<JobStatus>>;

/// gallery's `onDone`, what a job that succeeded or was skipped hands over to.
pub type OnDone = for<'a> fn(&'a AppState, &'a str, &'a Value) -> BoxFuture<'a, anyhow::Result<()>>;

/// the jobs a process can run, by name, and what runs after them.
pub struct Handlers {
    pub jobs: HashMap<&'static str, Handler>,
    pub on_done: OnDone,
}

/// bullmq's defaults, with gallery's longer lock for the facial recognition queue.
fn lock_duration(queue: &str) -> i64 {
    if queue == "facialRecognition" { 300_000 } else { 30_000 }
}

const DRAIN_DELAY_SECONDS: f64 = 5.0;

/// starts a worker for every queue imora handles, when this process runs gallery's `microservices` worker.
pub fn start(state: AppState, handlers: &'static Handlers) {
    if !state.jobs.microservices() {
        return;
    }
    if let Err(error) = imora_media::vips::available() {
        tracing::warn!("libvips could not be loaded, image jobs will fail: {error}");
    }
    let mut queues: Vec<&'static str> = handlers.jobs.keys().filter_map(|job| super::queue_of(job)).collect();
    queues.sort_unstable();
    queues.dedup();
    for queue in queues {
        let state = state.clone();
        tokio::spawn(async move {
            if let Err(error) = run_queue(state, queue, handlers).await {
                tracing::error!("worker for {queue} stopped: {error}");
            }
        });
    }
}

async fn run_queue(state: AppState, name: &'static str, handlers: &'static Handlers) -> anyhow::Result<()> {
    let client = state.jobs.client().clone();
    let queue = state.jobs.queue_handle(name).await?;
    repair_orphans(&queue).await;

    let worker_id = uuid::Uuid::new_v4().to_string();
    let concurrency = Arc::new(AtomicUsize::new(concurrency(&state, name).await));
    let tokens = Arc::new(AtomicUsize::new(0));
    let wake = Arc::new(Notify::new());
    tracing::info!("starting the {name} worker");

    // stalled jobs go back to wait; the script itself makes sure one worker checks per interval.
    {
        let queue = queue.clone();
        let interval = lock_duration(name);
        tokio::spawn(async move {
            loop {
                if let Err(error) = queue.move_stalled(interval).await {
                    tracing::warn!("stalled check on {}: {error}", queue.name);
                }
                tokio::time::sleep(Duration::from_millis(interval as u64)).await;
            }
        });
    }

    let mut slots = 0;
    loop {
        let wanted = concurrency.load(Ordering::Relaxed);
        while slots < wanted {
            let slot = Slot {
                state: state.clone(),
                queue: queue.clone(),
                client: client.clone(),
                handlers,
                index: slots,
                concurrency: concurrency.clone(),
                worker_id: worker_id.clone(),
                tokens: tokens.clone(),
                wake: wake.clone(),
            };
            tokio::spawn(slot.run());
            slots += 1;
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
        concurrency.store(concurrency_or(&state, name, wanted).await, Ordering::Relaxed);
    }
}

async fn concurrency(state: &AppState, queue: &str) -> usize {
    concurrency_or(state, queue, 1).await
}

/// `config.job[queue].concurrency` for concurrent queues, one for the rest. a machine learning queue
/// runs at least as many jobs as the servers in use take at once, the extra ones waiting for a slot.
async fn concurrency_or(state: &AppState, queue: &str, fallback: usize) -> usize {
    if !super::is_concurrent(queue) {
        return 1;
    }
    let mut db = state.db();
    match crate::system_config::load_value(&mut db).await {
        Ok(config) => {
            let configured = config
                .pointer(&format!("/job/{queue}/concurrency"))
                .and_then(Value::as_u64)
                .map_or(fallback, |n| n.max(1) as usize);
            if super::uses_machine_learning(queue) {
                state.machine_learning.capacity(&crate::ml::servers(&config)).map_or(configured, |c| configured.max(c))
            } else {
                configured
            }
        }
        Err(_) => fallback,
    }
}

/// `removeOrphanedActiveJobs`: active ids without a job hash wedge a queue, drop them first.
async fn repair_orphans(queue: &Queue) {
    let Ok(ids) = queue.active_ids().await else {
        return;
    };
    let mut removed = Vec::new();
    for id in ids {
        if matches!(queue.job(&id).await, Ok(None)) && queue.lrem_active(&id).await.is_ok() {
            removed.push(id);
        }
    }
    if !removed.is_empty() {
        tracing::warn!("Removed {} orphaned active job(s) from {}: {}", removed.len(), queue.name, removed.join(", "));
    }
}

struct Slot {
    state: AppState,
    queue: Queue,
    client: redis::Client,
    handlers: &'static Handlers,
    index: usize,
    concurrency: Arc<AtomicUsize>,
    worker_id: String,
    tokens: Arc<AtomicUsize>,
    wake: Arc<Notify>,
}

impl Slot {
    async fn run(self) {
        let mut blocking = None;
        loop {
            if self.index >= self.concurrency.load(Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
            let token = format!("{}:{}", self.worker_id, self.tokens.fetch_add(1, Ordering::Relaxed));
            let lock = lock_duration(&self.queue.name);
            let mut next = match self.queue.move_to_active(&token, lock).await {
                Ok(next) => next,
                Err(error) => {
                    tracing::warn!("fetching from {}: {error}", self.queue.name);
                    tokio::time::sleep(Duration::from_secs(15)).await;
                    continue;
                }
            };
            let mut delay_until = next.delay_until;
            while let Some(job) = next.job.take() {
                let fetch_next = self.index < self.concurrency.load(Ordering::Relaxed);
                match self.process(job, &token, lock, fetch_next).await {
                    Ok(following) => {
                        delay_until = following.delay_until;
                        next = following;
                    }
                    Err(error) => {
                        tracing::warn!("completing a job on {}: {error}", self.queue.name);
                        break;
                    }
                }
            }
            self.wait(&mut blocking, delay_until).await;
        }
    }

    /// runs one job with its lock kept fresh, then completes it and maybe fetches the next.
    async fn process(
        &self,
        job: imora_bullmq::Job,
        token: &str,
        lock: i64,
        fetch_next: bool,
    ) -> redis::RedisResult<imora_bullmq::Next> {
        let renew = {
            let queue = self.queue.clone();
            let id = job.id.clone();
            let token = token.to_owned();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_millis((lock / 2) as u64)).await;
                    if let Err(error) = queue.extend_lock(&id, &token, lock).await {
                        tracing::warn!("renewing the lock of {id}: {error}");
                    }
                }
            })
        };

        let failed = run_job(&self.state, self.handlers, &job.name, job.data.clone()).await;
        renew.abort();
        let result = match failed {
            Some(reason) => self.queue.fail(&job, token, lock, fetch_next, &reason).await,
            None => self.queue.complete(&job, token, lock, fetch_next).await,
        };
        self.wake.notify_waiters();
        result
    }

    /// `waitForJob`: blocks on the marker until a job arrives, a delayed one is due or 5s pass.
    async fn wait(&self, blocking: &mut Option<redis::aio::MultiplexedConnection>, delay_until: i64) {
        let timeout = if delay_until > 0 {
            let delay = (delay_until - jiff::Timestamp::now().as_millisecond()) as f64 / 1000.0;
            if delay <= 0.0 {
                return;
            }
            delay.clamp(0.001, 10.0)
        } else {
            DRAIN_DELAY_SECONDS
        };

        if blocking.is_none() {
            match self.client.get_multiplexed_async_connection().await {
                Ok(mut conn) => {
                    let name = format!("{}:w:{}", self.queue.client_name(), imora_bullmq::WORKER_NAME);
                    let _: redis::RedisResult<()> =
                        redis::cmd("CLIENT").arg("SETNAME").arg(name).query_async(&mut conn).await;
                    *blocking = Some(conn);
                }
                Err(error) => {
                    tracing::warn!("blocking connection for {}: {error}", self.queue.name);
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    return;
                }
            }
        }
        let conn = blocking.as_mut().expect("connected");
        let marker = self.queue.key("marker");
        let mut command = redis::cmd("BZPOPMIN");
        command.arg(&marker).arg(timeout);
        let blocked = command.query_async::<redis::Value>(conn);
        tokio::select! {
            result = tokio::time::timeout(Duration::from_secs_f64(timeout + 1.0), blocked) => {
                if !matches!(result, Ok(Ok(_))) {
                    *blocking = None;
                }
            }
            _ = self.wake.notified() => {}
        }
    }
}

/// `onJobRun`: runs the handler, logs failures, and queues the follow ups of a finished job. a job
/// that failed or errored hands back why, so it lands in `failed` and the queue counts it.
async fn run_job(state: &AppState, handlers: &Handlers, name: &str, data: Value) -> Option<String> {
    let Some(handler) = handlers.jobs.get(name) else {
        tracing::warn!("Skipping unknown job: \"{name}\"");
        return None;
    };
    // a panicking handler fails its job instead of taking the worker down.
    let outcome = std::panic::AssertUnwindSafe(handler(state.clone(), data.clone())).catch_unwind().await;
    let outcome = outcome.unwrap_or_else(|panic| {
        let message = panic
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        Err(anyhow::anyhow!("handler panicked: {message}"))
    });
    match outcome {
        Ok(JobStatus::Success | JobStatus::Skipped) => {
            if let Err(error) = (handlers.on_done)(state, name, &data).await {
                tracing::error!("queueing the follow ups of {name}: {error}");
            }
            None
        }
        Ok(JobStatus::None) => None,
        Ok(JobStatus::Failed) => Some(format!("{name} failed")),
        Err(error) => {
            tracing::error!("Unable to run job handler ({name}): {error:#} {data}");
            Some(format!("{error:#}"))
        }
    }
}
