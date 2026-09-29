//! exiftool, as `exiftool-vendored` runs it. `IMORA_EXIFTOOL` points at gallery's vendored copy
//! so both read and write metadata with the same version.

use std::path::Path;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

pub fn exiftool_path() -> String {
    std::env::var("IMORA_EXIFTOOL").unwrap_or_else(|_| "exiftool".into())
}

/// exiftool-vendored's batch of `exiftool -stay_open True -@ -` processes: starting perl costs
/// far more than reading a file, so reads go to processes that stay up. `DefaultMaxProcs` of them,
/// a quarter of the cpus rounded up, each replaced after `maxTasksPerProcess`, 500 tasks.
struct Pool {
    procs: Vec<Mutex<Option<Proc>>>,
    next: AtomicUsize,
}

struct Proc {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    tasks: usize,
}

const MAX_TASKS_PER_PROCESS: usize = 500;
/// gallery's `taskTimeoutMillis`, two minutes.
const TASK_TIMEOUT: Duration = Duration::from_secs(120);

static POOL: LazyLock<Pool> = LazyLock::new(|| {
    let cpus = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    Pool { procs: (0..cpus.div_ceil(4)).map(|_| Mutex::new(None)).collect(), next: AtomicUsize::new(0) }
});

impl Proc {
    fn spawn() -> anyhow::Result<Self> {
        let mut child = Command::new(exiftool_path())
            .args(["-stay_open", "True", "-@", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let stdin = child.stdin.take().ok_or_else(|| anyhow::anyhow!("exiftool has no stdin"))?;
        let stdout = BufReader::new(child.stdout.take().ok_or_else(|| anyhow::anyhow!("exiftool has no stdout"))?);
        Ok(Self { child, stdin, stdout, tasks: 0 })
    }

    /// one task: the arguments a line each, `-execute`, then stdout up to `{ready}`.
    async fn run(&mut self, command: &str) -> anyhow::Result<Vec<u8>> {
        self.stdin.write_all(command.as_bytes()).await?;
        self.stdin.flush().await?;
        let mut out = Vec::new();
        let mut line = Vec::new();
        loop {
            line.clear();
            if self.stdout.read_until(b'\n', &mut line).await? == 0 {
                anyhow::bail!("exiftool exited");
            }
            if line.trim_ascii() == b"{ready}" {
                return Ok(out);
            }
            out.extend_from_slice(&line);
        }
    }
}

/// `ExifToolTask.renderCommand`: blank arguments dropped, and none may hold a line break or nul,
/// which would split it into several once written a line each.
fn render_command(args: &[String]) -> anyhow::Result<String> {
    let mut command = String::new();
    for arg in args.iter().filter(|a| !a.trim().is_empty()) {
        if arg.contains(['\r', '\n', '\0']) {
            anyhow::bail!("Internal error: argument contains control character: {arg:?}");
        }
        command.push_str(arg);
        command.push('\n');
    }
    command.push_str("-execute\n");
    Ok(command)
}

/// runs `args` in a pooled exiftool, its stdout.
pub async fn stay_open(args: &[String]) -> anyhow::Result<Vec<u8>> {
    let command = render_command(args)?;
    let pool = &*POOL;
    // an idle process if there is one, else wait for the next in turn.
    let mut slot = match pool.procs.iter().find_map(|p| p.try_lock().ok()) {
        Some(slot) => slot,
        None => pool.procs[pool.next.fetch_add(1, Ordering::Relaxed) % pool.procs.len()].lock().await,
    };
    if slot.is_none() {
        *slot = Some(Proc::spawn()?);
    }
    let proc = slot.as_mut().expect("spawned above");
    match tokio::time::timeout(TASK_TIMEOUT, proc.run(&command)).await {
        Ok(Ok(out)) => {
            proc.tasks += 1;
            if proc.tasks >= MAX_TASKS_PER_PROCESS
                && let Some(mut done) = slot.take()
            {
                // `exitCommand`, then let it go.
                let _ = done.stdin.write_all(b"-stay_open\nFalse\n").await;
                tokio::spawn(async move {
                    let _ = tokio::time::timeout(Duration::from_secs(5), done.child.wait()).await;
                });
            }
            Ok(out)
        }
        Ok(Err(error)) => {
            *slot = None;
            Err(error)
        }
        Err(_) => {
            *slot = None;
            anyhow::bail!("exiftool timed out after {}s", TASK_TIMEOUT.as_secs())
        }
    }
}

async fn run(args: &[String]) -> anyhow::Result<std::process::Output> {
    Ok(tokio::process::Command::new(exiftool_path()).args(args).output().await?)
}

/// `extractBinaryTagToBuffer(tag, file)`: the tag's bytes, an error when it is missing.
pub async fn extract_binary_tag(tag: &str, file: &Path) -> anyhow::Result<Vec<u8>> {
    let output = run(&["-b".into(), format!("-{tag}"), file.to_string_lossy().into()]).await?;
    if !output.status.success() || output.stdout.is_empty() {
        anyhow::bail!("{tag} not found in {}", file.display());
    }
    Ok(output.stdout)
}

/// `write(file, tags, { ignoreMinorErrors: true, writeArgs: ['-overwrite_original'] })`.
pub async fn write(file: &Path, tags: &[(&str, String)]) -> anyhow::Result<()> {
    let mut args: Vec<String> = vec!["-overwrite_original".into(), "-m".into()];
    for (tag, value) in tags {
        args.push(format!("-{tag}={value}"));
    }
    args.push(file.to_string_lossy().into());
    let output = run(&args).await?;
    if !output.status.success() {
        anyhow::bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(())
}

/// `copyTagGroup(group, source, target)`.
pub async fn copy_tag_group(group: &str, source: &Path, target: &Path) -> anyhow::Result<()> {
    let args: Vec<String> = vec![
        "-TagsFromFile".into(),
        source.to_string_lossy().into(),
        format!("-{group}:all>{group}:all"),
        "-overwrite_original".into(),
        "-m".into(),
        target.to_string_lossy().into(),
    ];
    let output = run(&args).await?;
    if !output.status.success() {
        anyhow::bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(())
}
