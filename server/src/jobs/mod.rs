//! background jobs, queued on gallery's bullmq queues so its workers run them
//! exactly as if gallery's api had queued them. the redis calls replay what
//! bullmq 5 sends for `Queue.addBulk`, with its `addStandardJob` script
//! (MIT licensed, copied verbatim so redis sees the same script hash).

use redis::{Script, aio::ConnectionManager};
use serde_json::Value;
use tokio::sync::OnceCell;

const PREFIX: &str = "immich_bull";
static ADD_STANDARD_JOB: std::sync::LazyLock<Script> =
    std::sync::LazyLock::new(|| Script::new(include_str!("add_standard_job.lua")));

/// the jobs imora queues and the queue gallery's workers take them from.
#[derive(Debug, Clone, Copy)]
pub enum Job {
    SidecarWrite,
    AssetEmptyTrash,
    AssetGenerateThumbnails,
}

impl Job {
    fn name(self) -> &'static str {
        match self {
            Self::SidecarWrite => "SidecarWrite",
            Self::AssetEmptyTrash => "AssetEmptyTrash",
            Self::AssetGenerateThumbnails => "AssetGenerateThumbnails",
        }
    }

    fn queue(self) -> &'static str {
        match self {
            Self::SidecarWrite => "sidecar",
            Self::AssetEmptyTrash => "backgroundTask",
            Self::AssetGenerateThumbnails => "thumbnailGeneration",
        }
    }
}

pub struct Jobs {
    info: redis::ConnectionInfo,
    connection: OnceCell<ConnectionManager>,
}

/// the msgpack encoding msgpackr produces for the values bullmq packs.
mod pack {
    pub fn str(out: &mut Vec<u8>, text: &str) {
        let bytes = text.as_bytes();
        match bytes.len() {
            len @ 0..32 => out.push(0xa0 | len as u8),
            len @ 32..256 => out.extend([0xd9, len as u8]),
            len @ 256..65536 => {
                out.push(0xda);
                out.extend((len as u16).to_be_bytes());
            }
            len => {
                out.push(0xdb);
                out.extend((len as u32).to_be_bytes());
            }
        }
        out.extend(bytes);
    }

    /// the three default options of gallery's queues, `{ attempts: 1, removeOnComplete: true, removeOnFail: false }`.
    pub fn default_options() -> Vec<u8> {
        let mut out = vec![0xde, 0x00, 0x03];
        str(&mut out, "attempts");
        out.push(0x01);
        str(&mut out, "removeOnComplete");
        out.push(0xc3);
        str(&mut out, "removeOnFail");
        out.push(0xc2);
        out
    }

    /// `[keyPrefix, jobId, name, timestamp, parentKey, parentDependenciesKey, parent, repeatJobKey, deduplicationKey]`.
    pub fn arguments(prefix: &str, name: &str, timestamp: f64) -> Vec<u8> {
        let mut out = vec![0x99];
        str(&mut out, prefix);
        str(&mut out, "");
        str(&mut out, name);
        out.push(0xcb);
        out.extend(timestamp.to_be_bytes());
        out.extend([0xc0; 5]);
        out
    }
}

impl Jobs {
    pub fn new(info: redis::ConnectionInfo) -> Self {
        Self { info, connection: OnceCell::new() }
    }

    async fn connection(&self) -> redis::RedisResult<ConnectionManager> {
        self.connection
            .get_or_try_init(|| async {
                let client = redis::Client::open(self.info.clone())?;
                ConnectionManager::new(client).await
            })
            .await
            .cloned()
    }

    /// `jobRepository.queueAll`, one standard job per payload.
    pub async fn queue_all(&self, job: Job, payloads: &[Value]) -> anyhow::Result<()> {
        if payloads.is_empty() {
            return Ok(());
        }
        let mut connection = self.connection().await?;
        let base = format!("{PREFIX}:{}:", job.queue());
        let keys = ["wait", "paused", "meta", "id", "completed", "delayed", "active", "events", "marker"];
        let options = pack::default_options();

        for payload in payloads {
            let timestamp = jiff::Timestamp::now().as_millisecond() as f64;
            let mut invocation = ADD_STANDARD_JOB.prepare_invoke();
            for key in keys {
                invocation.key(format!("{base}{key}"));
            }
            invocation.arg(pack::arguments(&base, job.name(), timestamp));
            invocation.arg(serde_json::to_string(payload)?);
            invocation.arg(&options);
            let _: redis::Value = invocation.invoke_async(&mut connection).await?;
        }
        Ok(())
    }

    pub async fn queue(&self, job: Job, payload: Value) -> anyhow::Result<()> {
        self.queue_all(job, &[payload]).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_like_msgpackr() {
        // captured from gallery queueing a `SidecarWrite` job.
        let captured = b"\x99\xb4immich_bull:sidecar:\xa0\xacSidecarWrite\xcbBz\r\xdf\xa5L\x80\x00\xc0\xc0\xc0\xc0\xc0";
        let timestamp = f64::from_be_bytes(captured[37..45].try_into().unwrap());
        assert_eq!(pack::arguments("immich_bull:sidecar:", "SidecarWrite", timestamp), captured);
        assert_eq!(
            pack::default_options(),
            b"\xde\x00\x03\xa8attempts\x01\xb0removeOnComplete\xc3\xacremoveOnFail\xc2"
        );
    }
}
