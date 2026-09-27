//! exiftool, as `exiftool-vendored` runs it. `IMORA_EXIFTOOL` points at gallery's vendored copy
//! so both read and write metadata with the same version.

use std::path::Path;

pub fn exiftool_path() -> String {
    std::env::var("IMORA_EXIFTOOL").unwrap_or_else(|_| "exiftool".into())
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
