// immich-model's runtime half for the v2 exports: `onnx.f16.derive` and `runtime.apply_rewrites`,
// done on the protobuf itself. a provider gets its rows of the registry, in registry order.

pub mod fp16;
pub mod model;
pub mod rewrites;
pub mod schema;
pub mod tensor;

pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/proto/mod.rs"));
}

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub use model::Model;

/// bumped when a row's behaviour changes with its name and targets fixed.
pub const REWRITE_SET_VERSION: u32 = 22;

const CPU: &str = "CPUExecutionProvider";
const CUDA: &str = "CUDAExecutionProvider";
const OPENVINO: &str = "OpenVINOExecutionProvider";
const MIGRAPHX: &str = "MIGraphXExecutionProvider";
const COREML: &str = "CoreMLExecutionProvider";
const TENSORRT: &str = "TensorrtExecutionProvider";
const TENSORRT_RTX: &str = "NvTensorRTRTXExecutionProvider";

/// `REGISTRY`, the rows an ort provider takes, without the ones only `rknn compile` runs.
const REGISTRY: &[(&str, &[&str])] = &[
    ("decompose_attention", &[COREML, MIGRAPHX, OPENVINO, TENSORRT, TENSORRT_RTX]),
    ("broadcast_shape_workaround", &[MIGRAPHX]),
    ("decompose_reduce_l2", &[COREML]),
    ("decompose_prelu", &[MIGRAPHX]),
    ("symmetrize_conv_pads", &[MIGRAPHX]),
    ("unpack_scrfd_heads", &[COREML]),
    ("greedy_ctc_topk", &[CUDA, TENSORRT, TENSORRT_RTX]),
    ("hard_swish", &[CUDA, OPENVINO]),
    ("im2col_patchify", &[CUDA, TENSORRT, TENSORRT_RTX, OPENVINO]),
    ("im2col_patchify_ragged", &[OPENVINO]),
    ("skip_layer_norm", &[CPU, CUDA]),
    ("nchw_image_input", &[COREML]),
    ("host_ctc_decode", &[OPENVINO]),
    ("split_deep_reduction", &[COREML]),
];

/// `RewritePlan`: the rows for a provider and the digest what is prepared under it is keyed by.
#[derive(Clone, Debug)]
pub struct Plan {
    pub target: String,
    pub rewrites: Vec<&'static str>,
    pub digest: String,
    /// a narrowed graph keeps its weights inside: onnx runtime 1.24's coreml cannot read a sidecar.
    pub inline: bool,
}

/// `plan_rewrites` for a provider, `nv_tensorrt_rtx` planned as tensorrt rtx.
pub fn plan(provider: &str) -> Plan {
    let target = if provider == "nv_tensorrt_rtx" { TENSORRT_RTX } else { provider };
    let rewrites: Vec<&'static str> =
        REGISTRY.iter().filter(|(_, targets)| targets.contains(&target)).map(|(name, _)| *name).collect();
    let inline = target == COREML;
    let mut facts = format!("imora-onnx\x1f{REWRITE_SET_VERSION}\x1f{target}\x1f{rewrites:?}");
    if inline {
        facts.push_str("\x1finline");
    }
    let digest = const_hex::encode(Sha256::digest(facts.as_bytes()))[..12].to_string();
    Plan { target: target.to_string(), rewrites, digest, inline }
}

fn apply(model: &mut Model, name: &str) -> anyhow::Result<bool> {
    match name {
        "decompose_attention" => rewrites::decompose_attention(model),
        "broadcast_shape_workaround" => rewrites::broadcast_shape_workaround(model),
        "decompose_reduce_l2" => rewrites::decompose_reduce_l2(model),
        "decompose_prelu" => rewrites::decompose_prelu(model),
        "symmetrize_conv_pads" => rewrites::symmetrize_conv_pads(model),
        "unpack_scrfd_heads" => rewrites::unpack_scrfd_heads(model),
        "greedy_ctc_topk" => rewrites::fuse_greedy_ctc_topk(model),
        "hard_swish" => rewrites::fuse_hard_swish(model),
        "im2col_patchify" => rewrites::patch_embed_to_matmul(model, false),
        "im2col_patchify_ragged" => rewrites::patch_embed_to_matmul(model, true),
        "skip_layer_norm" => rewrites::fuse_skip_layer_norm(model),
        "nchw_image_input" => rewrites::nchw_image_input(model),
        "host_ctc_decode" => rewrites::host_ctc_decode(model),
        "split_deep_reduction" => rewrites::split_large_reduction(model, 7168, 2048),
        other => anyhow::bail!("unknown rewrite {other}"),
    }
}

/// `apply_rewrites` in memory: every row in order, then the clean up when any of them changed the
/// graph. returns whether one did.
pub fn rewrite(model: &mut Model, plan: &Plan) -> anyhow::Result<bool> {
    let mut modified = false;
    for name in &plan.rewrites {
        modified |= apply(model, name).map_err(|e| e.context(format!("rewrite {name}")))?;
    }
    if modified {
        model.lift_constants()?;
        model.remove_unused();
        model.topological_sort()?;
        model.prune_value_info();
    }
    Ok(modified)
}

/// `narrowed` then `rewritten` for one graph. a narrowed graph is written into `directory` with its
/// own weights, `model.onnx` and `model.data`, a rewritten one beside its source as
/// `<stem>.rw-<digest>.onnx` sharing the source's weights. returns the graph to open, the source
/// itself when nothing changed.
pub fn prepare(source: &Path, directory: &Path, half: bool, plan: &Plan) -> anyhow::Result<PathBuf> {
    let mut model = Model::load(source)?;
    if half {
        fp16::narrow(&mut model)?;
    }
    let rewritten = rewrite(&mut model, plan)?;
    if half {
        std::fs::create_dir_all(directory)?;
        let graph = directory.join("model.onnx");
        if !(plan.inline && model.save_inline(&graph)?) {
            model.save(&graph, Some("model.data"))?;
        }
        return Ok(graph);
    }
    if !rewritten {
        return Ok(source.to_path_buf());
    }
    let stem = source.file_stem().and_then(|s| s.to_str()).unwrap_or("model");
    let graph = source.with_file_name(format!("{stem}.rw-{}.onnx", plan.digest));
    model.save(&graph, None)?;
    Ok(graph)
}
