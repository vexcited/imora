// model downloads: `snapshot_download` of a hugging face repository into the model's cache folder.

use std::path::Path;

use anyhow::{Context, anyhow};
use serde_json::Value;
use tokio::io::AsyncWriteExt;

fn client() -> anyhow::Result<reqwest::Client> {
    Ok(reqwest::Client::builder().user_agent("imora-machine-learning").build()?)
}

async fn fetch(url: &str, target: &Path) -> anyhow::Result<Vec<u8>> {
    let response = client()?.get(url).send().await?.error_for_status().with_context(|| format!("downloading {url}"))?;
    let bytes = response.bytes().await?.to_vec();
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    // written beside, then moved, so an interrupted download never looks complete.
    let partial = target.with_extension("incomplete");
    let mut file = tokio::fs::File::create(&partial).await?;
    file.write_all(&bytes).await?;
    file.flush().await?;
    tokio::fs::rename(&partial, target).await?;
    Ok(bytes)
}

/// written once every file of a snapshot is in the cache folder.
const COMPLETE: &str = ".complete";

/// whether a snapshot into `cache_dir` finished, an interrupted one leaves some files out.
pub fn is_complete(cache_dir: &Path) -> bool {
    cache_dir.join(COMPLETE).is_file()
}

/// `snapshot_download(repo, revision, local_dir=cache_dir, ignore_patterns)`, the onnx files, their
/// weights and configs.
pub async fn snapshot(repo: &str, revision: &str, cache_dir: &Path) -> anyhow::Result<()> {
    snapshot_ignoring(repo, revision, cache_dir, &[]).await
}

/// [`snapshot`] leaving out the files ending with one of `ignored`, as the `*` patterns of a model
/// that ships variants.
pub async fn snapshot_ignoring(repo: &str, revision: &str, cache_dir: &Path, ignored: &[&str]) -> anyhow::Result<()> {
    let listing: Value = client()?
        .get(format!("https://huggingface.co/api/models/{repo}/tree/{revision}?recursive=true"))
        .send()
        .await?
        .error_for_status()
        .with_context(|| format!("listing {repo}"))?
        .json()
        .await?;
    let files = listing.as_array().ok_or_else(|| anyhow!("unexpected listing for {repo}"))?;
    for file in files {
        if file["type"] != "file" {
            continue;
        }
        let Some(path) = file["path"].as_str() else {
            continue;
        };
        if path.ends_with(".armnn") || path.ends_with(".rknn") || ignored.iter().any(|suffix| path.ends_with(suffix)) {
            continue;
        }
        let target = cache_dir.join(path);
        if target.is_file() {
            continue;
        }
        tracing::info!("downloading {repo}/{path}");
        fetch(&format!("https://huggingface.co/{repo}/resolve/{revision}/{path}"), &target).await?;
    }
    tokio::fs::create_dir_all(cache_dir).await?;
    tokio::fs::write(cache_dir.join(COMPLETE), b"").await?;
    Ok(())
}
