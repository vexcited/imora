// immich's `sessions/prepare.py`. for the cpu a model is written once more by onnx runtime with its
// weights prepacked into a data file, re-laid so every region starts aligned, then opened from
// there, so the weights are mapped from disk instead of copied into the heap. the providers that
// keep what they compile in a folder, openvino and tensorrt rtx, compile it there once. either way
// it runs in a child process, `imora-ml prepare <spec>`, so its memory never stays in the service.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, anyhow};
use serde_json::{Value, json};

/// what a prepared graph was made under, it is made again when any of it changes.
pub fn facts(source: &Path, providers: &[&str], overrides: &[(String, usize)], disabled_optimizers: &[&str]) -> Value {
    let modified = std::fs::metadata(source)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let size = std::fs::metadata(source).map_or(0, |m| m.len());
    // a prepack built for other instruction sets fails at runtime.
    let cpu = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|info| info.lines().find(|l| l.starts_with("flags") || l.starts_with("Features")).map(str::to_string))
        .unwrap_or_else(|| std::env::consts::ARCH.to_string());
    json!({
        "onnxruntime": ort::info(),
        "source": { "size": size, "modified": modified },
        "providers": providers,
        "overrides": overrides,
        "disabled_optimizers": disabled_optimizers,
        "device": cpu,
    })
}

/// `fresh`: whether the manifest says the folder was prepared under these facts.
pub fn fresh(directory: &Path, facts: &Value) -> bool {
    std::fs::read(directory.join("manifest.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|manifest| manifest["facts"] == *facts)
}

/// `prepared`: the folder prepared in a child process when it is not fresh.
pub fn prepared(source: &Path, directory: &Path, spec: &Value, facts: &Value) -> anyhow::Result<()> {
    if fresh(directory, facts) {
        return Ok(());
    }
    tracing::info!("Preparing {} for {}", source.display(), facts["providers"][0].as_str().unwrap_or_default());
    let status = std::process::Command::new(std::env::current_exe()?)
        .arg("prepare")
        .arg(spec.to_string())
        .status()
        .context("starting the preparing process")?;
    if fresh(directory, facts) { Ok(()) } else { Err(anyhow!("Preparing {} failed ({status})", source.display())) }
}

/// prepares the folder, then writes the manifest, last so that it means complete. `open` opens the
/// model once, given where to write the prepacked graph for the cpu.
pub fn prepare(
    directory: &Path,
    facts: &Value,
    prepack: bool,
    open: impl FnOnce(Option<&Path>) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let parent = directory.parent().ok_or_else(|| anyhow!("no parent for {}", directory.display()))?;
    std::fs::create_dir_all(parent)?;
    // several services may want the same graph.
    let lock = File::create(parent.join("prepare.lock"))?;
    if unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&lock), libc::LOCK_EX) } != 0 {
        return Err(anyhow!("could not lock {}", parent.display()));
    }
    if fresh(directory, facts) {
        return Ok(());
    }
    // whatever is here was made under other facts, or not finished.
    let _ = std::fs::remove_dir_all(directory);
    std::fs::create_dir_all(directory)?;
    if prepack {
        let graph = directory.join("model.onnx");
        open(Some(&graph))?;
        align(&graph, &directory.join("model.data"))?;
    } else {
        // the provider keeps what it compiles, in the folder it was given.
        open(None)?;
    }
    std::fs::write(directory.join("manifest.json"), json!({ "facts": facts }).to_string())?;
    Ok(())
}

/// the graph a v2 export is opened as: narrowed to fp16 for the providers that are not the cpu, then
/// the provider's rewrites. made once per model and provider, in a child process like the rest,
/// and shared by every shape. returns the source itself when nothing applies.
pub fn graph(source: &Path, directory: &Path, provider: &str, half: bool) -> anyhow::Result<PathBuf> {
    let plan = imora_onnx::plan(provider);
    if !half && plan.rewrites.is_empty() {
        return Ok(source.to_path_buf());
    }
    let mut facts = facts(source, &[provider], &[], &[]);
    facts["half"] = half.into();
    facts["rewrite"] = plan.digest.clone().into();
    let spec =
        json!({ "kind": "graph", "model": source, "directory": directory, "provider": provider, "facts": facts });
    prepared(source, directory, &spec, &facts)?;
    let manifest: Value = serde_json::from_slice(&std::fs::read(directory.join("manifest.json"))?)?;
    let graph = manifest["graph"].as_str().ok_or_else(|| anyhow!("no graph in {}", directory.display()))?;
    Ok(PathBuf::from(graph))
}

/// the child's half of [`graph`].
pub fn graph_child(spec: &Value) -> anyhow::Result<()> {
    let text = |value: &Value| value.as_str().map(PathBuf::from).ok_or_else(|| anyhow!("bad spec"));
    let (source, directory) = (text(&spec["model"])?, text(&spec["directory"])?);
    let facts = &spec["facts"];
    let parent = directory.parent().ok_or_else(|| anyhow!("no parent for {}", directory.display()))?;
    std::fs::create_dir_all(parent)?;
    let lock = File::create(parent.join("prepare.lock"))?;
    if unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&lock), libc::LOCK_EX) } != 0 {
        return Err(anyhow!("could not lock {}", parent.display()));
    }
    if fresh(&directory, facts) {
        return Ok(());
    }
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory)?;
    let provider = spec["provider"].as_str().unwrap_or_default();
    let plan = imora_onnx::plan(provider);
    let half = facts["half"].as_bool().unwrap_or(false);
    let start = std::time::Instant::now();
    let graph = imora_onnx::prepare(&source, &directory, half, &plan)?;
    tracing::info!(
        "Prepared {} for {provider} in {:.1?}: {}{:?}",
        source.display(),
        start.elapsed(),
        if half { "fp16, " } else { "" },
        plan.rewrites
    );
    std::fs::write(directory.join("manifest.json"), json!({ "facts": facts, "graph": graph }).to_string())?;
    Ok(())
}

/// the session options onnx runtime writes a prepacked model with.
pub const SAVE_ENTRIES: [(&str, &str); 3] = [
    ("session.optimized_model_external_initializers_file_name", "model.data"),
    ("session.save_external_prepacked_constant_initializers", "1"),
    ("session.optimized_model_external_initializers_min_size_in_bytes", "1024"),
];

/// `align`: re-lays the data file so every region starts aligned, a page for large ones and 64
/// bytes for the rest. onnx runtime pads only large regions, so one odd length skews all that
/// follow, and mlas reads a packed weight with aligned loads.
fn align(graph: &Path, data: &Path) -> anyhow::Result<()> {
    if !data.is_file() {
        return Ok(());
    }
    let model = std::fs::read(graph)?;
    // every region the graph points at, by offset.
    let mut regions: std::collections::BTreeMap<u64, u64> = std::collections::BTreeMap::new();
    rewrite_entries(&model, &mut |key, value| {
        collect(key, value, &mut regions);
        None
    })?;
    let mut moved = std::collections::HashMap::new();
    let mut cursor = 0u64;
    for (offset, length) in &regions {
        let alignment = if *length > 1 << 20 { 4096 } else { 64 };
        cursor += (alignment - cursor % alignment) % alignment;
        moved.insert(*offset, cursor);
        cursor += length;
    }

    let aligned = data.with_extension("aligned");
    {
        let mut source = File::open(data)?;
        let mut target = File::create(&aligned)?;
        let mut buffer = vec![0u8; 1 << 20];
        for (offset, length) in &regions {
            source.seek(SeekFrom::Start(*offset))?;
            // what it skips reads as zeros.
            target.seek(SeekFrom::Start(moved[offset]))?;
            let mut left = *length;
            while left > 0 {
                let chunk = left.min(buffer.len() as u64) as usize;
                source.read_exact(&mut buffer[..chunk])?;
                target.write_all(&buffer[..chunk])?;
                left -= chunk as u64;
            }
        }
        target.set_len(cursor)?;
    }
    std::fs::rename(&aligned, data)?;

    let rewritten = rewrite_entries(&model, &mut |key, value| match key {
        "offset" => value.parse::<u64>().ok().and_then(|o| moved.get(&o)).map(|o| o.to_string()),
        key if key.starts_with("prepacked_") => {
            let mut parts = value.split('|');
            let blob = parts.next()?;
            let triples: Option<Vec<String>> = parts
                .map(|triple| {
                    let mut items = triple.split(';');
                    let (offset, length, check) = (items.next()?, items.next()?, items.next()?);
                    Some(format!("{};{length};{check}", moved.get(&offset.parse::<u64>().ok()?)?))
                })
                .collect();
            Some(std::iter::once(blob.to_string()).chain(triples?).collect::<Vec<_>>().join("|"))
        }
        _ => None,
    })?;
    std::fs::write(graph, rewritten)?;
    Ok(())
}

fn collect(key: &str, value: &str, regions: &mut std::collections::BTreeMap<u64, u64>) {
    if key.starts_with("prepacked_") {
        for triple in value.split('|').skip(1) {
            let mut items = triple.split(';');
            if let (Some(Ok(offset)), Some(Ok(length))) =
                (items.next().map(str::parse::<u64>), items.next().map(str::parse::<u64>))
            {
                regions.insert(offset, length);
            }
        }
    }
}

/// the `external_data` entries of every initializer of a `ModelProto`, given to `edit` with the
/// `length` that goes with an `offset`. returns the model with the values `edit` replaced.
fn rewrite_entries(model: &[u8], edit: &mut dyn FnMut(&str, &str) -> Option<String>) -> anyhow::Result<Vec<u8>> {
    // ModelProto.graph = 7, GraphProto.initializer = 5, TensorProto.external_data = 13.
    map_fields(model, &mut |field, graph| {
        if field != 7 {
            return None;
        }
        map_fields(graph, &mut |field, tensor| {
            if field != 5 {
                return None;
            }
            // an offset's length sits in a sibling entry.
            let mut entries = Vec::new();
            map_fields(tensor, &mut |field, entry| {
                if field == 13
                    && let Ok(pair) = key_value(entry)
                {
                    entries.push(pair);
                }
                None
            })
            .ok()?;
            let length = entries.iter().find(|(k, _)| k == "length").map(|(_, v)| v.clone());
            map_fields(tensor, &mut |field, entry| {
                if field != 13 {
                    return None;
                }
                let (key, value) = key_value(entry).ok()?;
                if key == "offset"
                    && let Some(length) = &length
                {
                    // a plain region, in the form of a prepacked one, so one pass sees every region.
                    edit("prepacked_region", &format!("|{value};{length};0"));
                }
                let replaced = edit(&key, &value)?;
                Some(encode_entry(&key, &replaced))
            })
            .ok()
        })
        .ok()
    })
}

fn key_value(entry: &[u8]) -> anyhow::Result<(String, String)> {
    let (mut key, mut value) = (String::new(), String::new());
    map_fields(entry, &mut |field, bytes| {
        match field {
            1 => key = String::from_utf8_lossy(bytes).into_owned(),
            2 => value = String::from_utf8_lossy(bytes).into_owned(),
            _ => {}
        }
        None
    })?;
    Ok((key, value))
}

fn encode_entry(key: &str, value: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for (field, text) in [(1u64, key), (2, value)] {
        varint(&mut out, field << 3 | 2);
        varint(&mut out, text.len() as u64);
        out.extend_from_slice(text.as_bytes());
    }
    out
}

fn varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn read_varint(bytes: &[u8], at: &mut usize) -> anyhow::Result<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *bytes.get(*at).ok_or_else(|| anyhow!("truncated protobuf"))?;
        *at += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(anyhow!("bad varint"))
}

/// what replaces a length delimited field, given its number and contents.
type Replace<'a> = dyn FnMut(u64, &[u8]) -> Option<Vec<u8>> + 'a;

/// copies a protobuf message, handing each length delimited field to `replace`, which may give new
/// contents for it.
fn map_fields(bytes: &[u8], replace: &mut Replace<'_>) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        let key = read_varint(bytes, &mut at)?;
        let (field, wire) = (key >> 3, key & 7);
        match wire {
            0 => {
                read_varint(bytes, &mut at)?;
            }
            1 => at += 8,
            5 => at += 4,
            2 => {
                let length = read_varint(bytes, &mut at)? as usize;
                let body = bytes.get(at..at + length).ok_or_else(|| anyhow!("truncated protobuf"))?;
                at += length;
                if let Some(new) = replace(field, body) {
                    varint(&mut out, key);
                    varint(&mut out, new.len() as u64);
                    out.extend_from_slice(&new);
                    continue;
                }
            }
            other => return Err(anyhow!("unsupported wire type {other}")),
        }
        out.extend_from_slice(bytes.get(start..at).ok_or_else(|| anyhow!("truncated protobuf"))?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_offsets_inside_initializers() {
        let entry = |k: &str, v: &str| {
            let mut out = Vec::new();
            varint(&mut out, 13 << 3 | 2);
            let e = encode_entry(k, v);
            varint(&mut out, e.len() as u64);
            out.extend(e);
            out
        };
        let mut tensor = Vec::new();
        tensor.extend(entry("location", "model.data"));
        tensor.extend(entry("offset", "100"));
        tensor.extend(entry("length", "5"));
        let wrap = |field: u64, body: &[u8]| {
            let mut out = Vec::new();
            varint(&mut out, field << 3 | 2);
            varint(&mut out, body.len() as u64);
            out.extend_from_slice(body);
            out
        };
        let model = wrap(7, &wrap(5, &tensor));
        let mut regions = std::collections::BTreeMap::new();
        rewrite_entries(&model, &mut |k, v| {
            collect(k, v, &mut regions);
            None
        })
        .unwrap();
        assert_eq!(regions.into_iter().collect::<Vec<_>>(), [(100, 5)]);
        let out = rewrite_entries(&model, &mut |k, _| (k == "offset").then(|| "0".to_string())).unwrap();
        let mut seen = Vec::new();
        rewrite_entries(&out, &mut |k, v| {
            seen.push((k.to_string(), v.to_string()));
            None
        })
        .unwrap();
        assert!(seen.contains(&("offset".into(), "0".into())));
        assert!(seen.contains(&("location".into(), "model.data".into())));
    }
}
