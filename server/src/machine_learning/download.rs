// model downloads: `snapshot_download` of a hugging face repository into the model's cache folder,
// and rapidocr's onnx files for ocr, checked against their sha256.

use std::path::Path;

use anyhow::{Context, anyhow, bail};
use serde_json::Value;
use sha2::{Digest, Sha256};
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

/// `snapshot_download(repo, local_dir=cache_dir, ignore_patterns)`, the onnx files and configs.
pub async fn snapshot(repo: &str, cache_dir: &Path) -> anyhow::Result<()> {
    let listing: Value = client()?
        .get(format!("https://huggingface.co/api/models/{repo}/tree/main?recursive=true"))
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
        if path.ends_with(".armnn") || path.ends_with(".rknn") {
            continue;
        }
        let target = cache_dir.join(path);
        if target.is_file() {
            continue;
        }
        tracing::info!("downloading {repo}/{path}");
        fetch(&format!("https://huggingface.co/{repo}/resolve/main/{path}"), &target).await?;
    }
    Ok(())
}

const RAPIDOCR: &str = "https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.8.0/onnx/PP-OCRv5";

// rapidocr 3.8's `default_models.yaml`, the onnxruntime `PP-OCRv5` entries.
const OCR_MODELS: &[(&str, &str)] = &[
    ("det/ch_PP-OCRv5_det_mobile", "4d97c44a20d30a81aad087d6a396b08f786c4635742afc391f6621f5c6ae78ae"),
    ("det/ch_PP-OCRv5_det_server", "0f8846b1d4bba223a2a2f9d9b44022fbc22cc019051a602b41a7fda9667e4cad"),
    ("rec/ch_PP-OCRv5_rec_mobile", "5825fc7ebf84ae7a412be049820b4d86d77620f204a041697b0494669b1742c5"),
    ("rec/ch_PP-OCRv5_rec_server", "e09385400eaaaef34ceff54aeb7c4f0f1fe014c27fa8b9905d4709b65746562a"),
    ("rec/korean_PP-OCRv5_rec_mobile", "cd6e2ea50f6943ca7271eb8c56a877a5a90720b7047fe9c41a2e541a25773c9b"),
    ("rec/latin_PP-OCRv5_rec_mobile", "b20bd37c168a570f583afbc8cd7925603890efbcdc000a59e22c269d160b5f5a"),
    ("rec/eslav_PP-OCRv5_rec_mobile", "08705d6721849b1347d26187f15a5e362c431963a2a62bfff4feac578c489aab"),
    ("rec/en_PP-OCRv5_rec_mobile", "c3461add59bb4323ecba96a492ab75e06dda42467c9e3d0c18db5d1d21924be8"),
    ("rec/th_PP-OCRv5_rec_mobile", "de541dd83161c241ff426f7ecfd602a0ba77d686cf3ab9a6c255ea82fd08006e"),
    ("rec/el_PP-OCRv5_rec_mobile", "b4368bccd557123c702b7549fee6cd1e94b581337d1c9b65310f109131542b7f"),
];

/// `InferSession.get_model_url` then `DownloadFile.run`: the rapidocr model for a task, language and
/// size, `server` models only exist for chinese.
pub async fn ocr(task: &str, language: &str, server: bool, target: &Path) -> anyhow::Result<()> {
    let size = if server { "server" } else { "mobile" };
    let (entry, sha256) = OCR_MODELS
        .iter()
        .find(|(entry, _)| {
            let name = entry.rsplit('/').next().unwrap_or_default();
            entry.starts_with(task) && name.starts_with(language) && name.contains(size)
        })
        .ok_or_else(|| anyhow!("no {task} model for {language} {size}"))?;
    let url = format!("{RAPIDOCR}/{entry}.onnx");
    tracing::info!("downloading {url}");
    let bytes = fetch(&url, target).await?;
    let digest = hex(&Sha256::digest(&bytes));
    if digest != *sha256 {
        let _ = tokio::fs::remove_file(target).await;
        bail!("checksum mismatch for {url}");
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
