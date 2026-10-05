// immich-model's `onnx/lowering.py` rows and the one `rknn/_onnx.py` rule coreml borrows, each a
// single sweep over the graph like an onnxscript `RewritePass`: a match is the nodes a rule binds,
// valid only when what they compute is read nowhere else, and its replacement takes over the names
// of the values it stands for, with their declared types.

use std::collections::HashSet;

use anyhow::{anyhow, bail};

use crate::{
    model::{self, Dim, Edit, Index, Model, ValueType, attr_float, attr_int, attr_ints, attr_string},
    proto::onnx::{AttributeProto, NodeProto, TensorProto},
    tensor::{self, BOOL, FLOAT, FLOAT16, INT32, Values},
};

const MS_DOMAIN: &str = "com.microsoft";

fn is_op(node: &NodeProto, op: &str) -> bool {
    node.op_type() == op && (node.domain().is_empty() || node.domain() == "ai.onnx")
}

/// the node producing a value when it is the given op of the default domain.
fn producer(model: &Model, ix: &Index, value: &str, op: &str) -> Option<usize> {
    let &n = ix.producer.get(value)?;
    is_op(&model.graph().node[n], op).then_some(n)
}

fn node(model: &Model, n: usize) -> &NodeProto {
    &model.graph().node[n]
}

/// an attribute pattern of a constant: present, and equal.
fn int_is(node: &NodeProto, name: &str, value: i64) -> bool {
    model::attr(node, name).is_some_and(|a| a.i() == value)
}

fn ints_are(node: &NodeProto, name: &str, values: &[i64]) -> bool {
    model::attr(node, name).is_some_and(|a| a.ints == values)
}

/// `_valid_to_replace`: what the matched nodes compute, past the pattern's outputs, is read only by them.
fn valid(model: &Model, ix: &Index, matched: &[usize], outputs: &[&str]) -> bool {
    let set: HashSet<usize> = matched.iter().copied().collect();
    matched.iter().all(|&n| {
        node(model, n)
            .output
            .iter()
            .filter(|o| !o.is_empty() && !outputs.contains(&o.as_str()))
            .all(|o| !ix.is_output(o) && ix.uses(o).iter().all(|(reader, _)| set.contains(reader)))
    })
}

fn static_dim(ty: Option<&ValueType>, axis: isize, rank: usize) -> Option<i64> {
    let ty = ty?;
    if ty.rank()? != rank {
        return None;
    }
    ty.dim(axis)?.value().filter(|d| *d > 0)
}

/// a replacement under construction: its nodes, in order, and the initializers they read.
struct Builder<'m> {
    model: &'m mut Model,
    nodes: Vec<NodeProto>,
    initializers: Vec<TensorProto>,
    types: Vec<(String, ValueType)>,
    rule: &'static str,
}

impl<'m> Builder<'m> {
    fn new(model: &'m mut Model, rule: &'static str) -> Self {
        Self { model, nodes: Vec::new(), initializers: Vec::new(), types: Vec::new(), rule }
    }

    /// a node of the default domain with one fresh output.
    fn op(&mut self, op: &str, inputs: &[&str], attributes: Vec<AttributeProto>) -> String {
        let out = self.model.fresh("imora");
        self.emit(op, "", inputs, &[&out], attributes);
        out
    }

    fn emit(&mut self, op: &str, domain: &str, inputs: &[&str], outputs: &[&str], attributes: Vec<AttributeProto>) {
        let mut n = model::node(op, domain, inputs, outputs, attributes);
        let mut tag = crate::proto::onnx::StringStringEntryProto::new();
        tag.key = Some("pkg.onnxscript.rewriter.rule_name".into());
        tag.value = Some(self.rule.into());
        n.metadata_props.push(tag);
        self.nodes.push(n);
    }

    /// `op.Constant(value=...)`, kept as an initializer as `CanonicalizeConstantsPass` leaves it.
    fn constant(&mut self, mut value: TensorProto) -> String {
        let name = self.model.fresh("imora_const");
        value.name = Some(name.clone());
        self.initializers.push(value);
        name
    }

    fn ints(&mut self, values: &[i64]) -> String {
        self.constant(tensor::from_i64("", &[values.len() as i64], values))
    }

    fn typed(&mut self, value: &str, ty: ValueType) {
        self.types.push((value.to_string(), ty));
    }

    /// the edit replacing the matched nodes, the new ones placed at the root.
    fn finish(self, edit: &mut Edit, matched: &[usize], root: usize) {
        edit.remove.extend_from_slice(matched);
        edit.add.extend(self.nodes.into_iter().map(|n| (root, n)));
        edit.initializers.extend(self.initializers);
        edit.types.extend(self.types);
    }
}

/// one sweep of a rule set: every node, in order, tried as the root of each rule.
fn sweep(
    model: &mut Model,
    mut rule: impl FnMut(&mut Model, &Index, usize, &HashSet<usize>, &mut Edit) -> anyhow::Result<Option<Vec<usize>>>,
) -> anyhow::Result<usize> {
    let ix = model.index();
    let mut edit = Edit::default();
    let mut taken: HashSet<usize> = HashSet::new();
    let mut count = 0;
    for n in 0..model.graph().node.len() {
        if taken.contains(&n) {
            continue;
        }
        if let Some(matched) = rule(model, &ix, n, &taken, &mut edit)? {
            taken.extend(matched);
            count += 1;
        }
    }
    if count > 0 {
        model.apply(edit);
        model.topological_sort()?;
    }
    Ok(count)
}

fn overlaps(matched: &[usize], taken: &HashSet<usize>) -> bool {
    matched.iter().any(|n| taken.contains(n))
}

/// `DecomposeAttentionPass`: opset 23 `Attention` as pre-scaled q, `MatMul(q', kᵀ)`, the mask
/// added, a softmax and `MatMul(probs, v)`.
pub fn decompose_attention(model: &mut Model) -> anyhow::Result<bool> {
    let count = sweep(model, |model, ix, n, taken, edit| {
        let attention = node(model, n).clone();
        if !is_op(&attention, "Attention") || attention.input.len() < 3 || attention.output.len() != 1 {
            return Ok(None);
        }
        let has_mask = attention.input.get(3).is_some_and(|m| !m.is_empty());
        let is_causal = attr_int(&attention, "is_causal").unwrap_or(0) != 0;
        if (is_causal && has_mask) || attr_float(&attention, "softcap").unwrap_or(0.0) != 0.0 {
            return Ok(None);
        }
        if overlaps(&[n], taken) {
            return Ok(None);
        }
        let (q, k, v) = (attention.input[0].clone(), attention.input[1].clone(), attention.input[2].clone());
        let out = attention.output[0].clone();
        let dtype = ix.dtype(&q).unwrap_or(FLOAT);
        let heads = attr_int(&attention, "q_num_heads");
        let q_ty = ix.ty(&q).cloned();
        let three_d = heads.is_some() && q_ty.as_ref().is_none_or(|t| t.shape.is_none() || t.rank() == Some(3));
        let mask = attention.input.get(3).filter(|m| !m.is_empty()).cloned();

        let mut b = Builder::new(model, "DecomposeAttention");
        let (mut q, mut k, mut v) = (q, k, v);
        let (head_dim, q_seq, kv_seq, v_width);
        if three_d {
            let heads = heads.unwrap();
            if attr_int(&attention, "kv_num_heads").is_some_and(|kv| kv != heads) {
                bail!("grouped-query Attention {} is not handled by the decomposition", attention.name());
            }
            let qs = static_dim(ix.ty(&q), 1, 3);
            let ks = static_dim(ix.ty(&k), 1, 3);
            let width = static_dim(ix.ty(&q), -1, 3);
            let vw = static_dim(ix.ty(&v), -1, 3);
            let (Some(qs), Some(ks), Some(width), Some(vw)) = (qs, ks, width, vw) else {
                bail!("could not resolve 3D head layout for Attention producing {out}");
            };
            if width % heads != 0 || vw % heads != 0 {
                bail!("could not resolve 3D head layout for Attention producing {out}");
            }
            let (hd, vhd) = (width / heads, vw / heads);
            let mut to_heads = |x: &str, seq: i64, dim: i64| {
                let target = b.ints(&[-1, seq, heads, dim]);
                let reshaped = b.op("Reshape", &[x, &target], vec![]);
                b.op("Transpose", &[&reshaped], vec![model::ints_attr("perm", &[0, 2, 1, 3])])
            };
            q = to_heads(&q, qs, hd);
            k = to_heads(&k, ks, hd);
            v = to_heads(&v, ks, vhd);
            head_dim = Some(hd);
            (q_seq, kv_seq, v_width) = (Some(qs), Some(ks), Some(vw));
        } else {
            let last = |name: &str| ix.ty(name).and_then(|t| t.dim(-1)).and_then(Dim::value).filter(|d| *d > 0);
            head_dim = last(&q).or_else(|| last(&k));
            q_seq = static_dim(ix.ty(&q), -2, 4);
            kv_seq = static_dim(ix.ty(&k), -2, 4);
            v_width = None;
        }
        let scale = match attr_float(&attention, "scale") {
            Some(scale) => scale as f64,
            None => {
                let hd =
                    head_dim.ok_or_else(|| anyhow!("could not determine head_dim for Attention producing {out}"))?;
                1.0 / (hd as f64).sqrt()
            }
        };
        let factor = b.constant(tensor::from_float("", dtype, &[], &[scale]));
        let scaled = b.op("Mul", &[&q, &factor], vec![]);
        let kt = b.op("Transpose", &[&k], vec![model::ints_attr("perm", &[0, 1, 3, 2])]);
        let mut scores = b.op("MatMul", &[&scaled, &kt], vec![]);
        let mut mask = mask;
        if is_causal {
            let (Some(qs), Some(ks)) = (q_seq, kv_seq) else {
                bail!("cannot build a causal mask for Attention producing {out}: sequence lengths are not static");
            };
            if qs != ks {
                bail!("cannot build a causal mask for Attention producing {out}: q/kv lengths {qs}/{ks} differ");
            }
            let s = qs as usize;
            let values: Vec<f64> = (0..s * s).map(|i| if i % s > i / s { -1.0e4 } else { 0.0 }).collect();
            mask = Some(b.constant(tensor::from_float("", dtype, &[1, 1, qs, qs], &values)));
        }
        if let Some(m) = mask {
            let m = if ix.dtype(&m) == Some(BOOL) {
                let keep = b.constant(tensor::from_float("", dtype, &[], &[0.0]));
                let fill = b.constant(tensor::from_float("", dtype, &[], &[-1.0e4]));
                b.op("Where", &[&m, &keep, &fill], vec![])
            } else {
                m
            };
            scores = b.op("Add", &[&scores, &m], vec![]);
        }
        let probs = b.op("Softmax", &[&scores], vec![model::int_attr("axis", -1)]);
        if three_d {
            let context = b.op("MatMul", &[&probs, &v], vec![]);
            let moved = b.op("Transpose", &[&context], vec![model::ints_attr("perm", &[0, 2, 1, 3])]);
            let target = b.ints(&[-1, q_seq.unwrap(), v_width.unwrap()]);
            b.emit("Reshape", "", &[&moved, &target], &[&out], vec![]);
        } else {
            b.emit("MatMul", "", &[&probs, &v], &[&out], vec![]);
        }
        b.finish(edit, &[n], n);
        Ok(Some(vec![n]))
    })?;
    let stuck = model.graph().node.iter().filter(|n| n.op_type() == "Attention").count();
    if stuck > 0 {
        bail!("{stuck} fused Attention op(s) survived the decomposition");
    }
    Ok(count > 0)
}

/// `DecomposeReduceL2Pass`: `ReduceL2(x, axes)` as `Sqrt(ReduceSum(Mul(x, x), axes))`.
pub fn decompose_reduce_l2(model: &mut Model) -> anyhow::Result<bool> {
    let count = sweep(model, |model, _ix, n, _taken, edit| {
        let reduce = node(model, n).clone();
        if !is_op(&reduce, "ReduceL2") || reduce.input.len() != 2 || reduce.output.len() != 1 {
            return Ok(None);
        }
        let keepdims = attr_int(&reduce, "keepdims").unwrap_or(1);
        let mut b = Builder::new(model, "DecomposeReduceL2");
        let squared = b.op("Mul", &[&reduce.input[0], &reduce.input[0]], vec![]);
        let summed = b.op("ReduceSum", &[&squared, &reduce.input[1]], vec![model::int_attr("keepdims", keepdims)]);
        b.emit("Sqrt", "", &[&summed], &[&reduce.output[0]], vec![]);
        b.finish(edit, &[n], n);
        Ok(Some(vec![n]))
    })?;
    let stuck = model.graph().node.iter().filter(|n| is_op(n, "ReduceL2")).count();
    if stuck > 0 {
        bail!("{stuck} ReduceL2 op(s) survived the decomposition");
    }
    Ok(count > 0)
}

/// `DecomposePReluPass`: `PRelu(x, slope)` as `Relu(x) + slope * (x - Relu(x))`.
pub fn decompose_prelu(model: &mut Model) -> anyhow::Result<bool> {
    let count = sweep(model, |model, _ix, n, _taken, edit| {
        let prelu = node(model, n).clone();
        if !is_op(&prelu, "PRelu") || prelu.input.len() != 2 || prelu.output.len() != 1 {
            return Ok(None);
        }
        let (x, slope) = (&prelu.input[0], &prelu.input[1]);
        let mut b = Builder::new(model, "DecomposePRelu");
        let relu = b.op("Relu", &[x], vec![]);
        let negative = b.op("Sub", &[x, &relu], vec![]);
        let scaled = b.op("Mul", &[slope, &negative], vec![]);
        b.emit("Add", "", &[&relu, &scaled], &[&prelu.output[0]], vec![]);
        b.finish(edit, &[n], n);
        Ok(Some(vec![n]))
    })?;
    Ok(count > 0)
}

/// `FuseHardSwishPass`: `Mul(x, HardSigmoid(x, 1/6, 1/2))` as `HardSwish(x)`, either operand the gate.
pub fn fuse_hard_swish(model: &mut Model) -> anyhow::Result<bool> {
    let count = sweep(model, |model, ix, n, taken, edit| {
        let mul = node(model, n).clone();
        if !is_op(&mul, "Mul") || mul.input.len() != 2 || mul.output.len() != 1 {
            return Ok(None);
        }
        for (x, gate) in [(&mul.input[0], &mul.input[1]), (&mul.input[1], &mul.input[0])] {
            let Some(g) = producer(model, ix, gate, "HardSigmoid") else { continue };
            let sigmoid = node(model, g);
            if sigmoid.input.len() != 1 || sigmoid.input[0] != *x || sigmoid.output.len() != 1 {
                continue;
            }
            if !hard_swish_gate(sigmoid) || ix.is_output(gate) || ix.uses(gate).len() != 1 {
                continue;
            }
            let matched = [g, n];
            if !valid(model, ix, &matched, &[&mul.output[0]]) || overlaps(&matched, taken) {
                continue;
            }
            let mut b = Builder::new(model, "FuseHardSwish");
            b.emit("HardSwish", "", &[x], &[&mul.output[0]], vec![]);
            b.finish(edit, &matched, n);
            return Ok(Some(matched.to_vec()));
        }
        Ok(None)
    })?;
    let stuck = unfused_hard_swish(model);
    if stuck > 0 {
        bail!("{stuck} hard-swish site(s) survived the fusion");
    }
    Ok(count > 0)
}

fn hard_swish_gate(sigmoid: &NodeProto) -> bool {
    // the onnx defaults, not the hard swish ones.
    let alpha = attr_float(sigmoid, "alpha").unwrap_or(0.2) as f64;
    let beta = attr_float(sigmoid, "beta").unwrap_or(0.5) as f64;
    (alpha - 1.0 / 6.0).abs() <= 1e-6 && (beta - 0.5).abs() <= 1e-6
}

fn unfused_hard_swish(model: &Model) -> usize {
    let ix = model.index();
    let mut stuck = 0;
    for mul in &model.graph().node {
        if mul.op_type() != "Mul" || mul.input.len() != 2 {
            continue;
        }
        for (i, gate) in mul.input.iter().enumerate() {
            let Some(&g) = ix.producer.get(gate) else { continue };
            let sigmoid = &model.graph().node[g];
            if sigmoid.op_type() != "HardSigmoid" || !hard_swish_gate(sigmoid) {
                continue;
            }
            if sigmoid.input.first() != Some(&mul.input[1 - i]) {
                continue;
            }
            stuck += usize::from(!ix.is_output(gate) && ix.uses(gate).len() == 1);
        }
    }
    stuck
}

/// `FuseSkipLayerNormPass`: a residual `Add` and the `LayerNormalization` reading it as
/// `com.microsoft::SkipLayerNormalization`, the sum off its fourth output where others read it too.
pub fn fuse_skip_layer_norm(model: &mut Model) -> anyhow::Result<bool> {
    let count = sweep(model, |model, ix, n, taken, edit| {
        let norm = node(model, n).clone();
        if !is_op(&norm, "LayerNormalization") || norm.input.len() != 3 || norm.output.len() != 1 {
            return Ok(None);
        }
        let total = norm.input[0].clone();
        let Some(a) = producer(model, ix, &total, "Add") else { return Ok(None) };
        let add = node(model, a).clone();
        if add.input.len() != 2 || add.output.len() != 1 {
            return Ok(None);
        }
        let normed = norm.output[0].clone();
        if ix.is_output(&normed) || ix.is_output(&total) {
            return Ok(None);
        }
        let shared = ix.uses(&total).iter().any(|(reader, _)| *reader != n);
        if attr_int(&norm, "stash_type").unwrap_or(1) != 1 {
            return Ok(None);
        }
        let axis = attr_int(&norm, "axis").unwrap_or(-1);
        let dtype = ix.dtype(&total);
        if !matches!(axis, -1 | 2) || !matches!(dtype, Some(FLOAT | FLOAT16)) {
            return Ok(None);
        }
        let (x, skip) = (&add.input[0], &add.input[1]);
        let rank3 = |v: &str| ix.ty(v).is_some_and(|t| t.rank() == Some(3) && Some(t.dtype) == dtype);
        if !(rank3(x) && rank3(skip) && rank3(&total)) {
            return Ok(None);
        }
        let rank1 = |v: &str| ix.ty(v).is_some_and(|t| t.rank() == Some(1));
        if !(rank1(&norm.input[1]) && rank1(&norm.input[2])) {
            return Ok(None);
        }
        let matched = [a, n];
        let outputs: Vec<&str> = if shared { vec![&total, &normed] } else { vec![&normed] };
        if !valid(model, ix, &matched, &outputs) || overlaps(&matched, taken) {
            return Ok(None);
        }
        let epsilon = attr_float(&norm, "epsilon").unwrap_or(1e-5);
        let inputs = [x.as_str(), skip, &norm.input[1], &norm.input[2]];
        let mut b = Builder::new(model, if shared { "FuseSkipLayerNorm(shared)" } else { "FuseSkipLayerNorm" });
        let attributes = vec![model::float_attr("epsilon", epsilon)];
        if shared {
            b.emit("SkipLayerNormalization", MS_DOMAIN, &inputs, &[&normed, "", "", &total], attributes);
        } else {
            b.emit("SkipLayerNormalization", MS_DOMAIN, &inputs, &[&normed], attributes);
        }
        b.finish(edit, &matched, n);
        Ok(Some(matched.to_vec()))
    })?;
    if count > 0 {
        model.ensure_opset(MS_DOMAIN, 1);
    }
    Ok(count > 0)
}

/// `FuseGreedyCtcTopKPass`: the `ArgMax` and `ReduceMax` a greedy ctc head takes over the vocabulary
/// axis as one `TopK(k=1)`.
pub fn fuse_greedy_ctc_topk(model: &mut Model) -> anyhow::Result<bool> {
    let count = sweep(model, |model, ix, n, taken, edit| {
        let argmax = node(model, n).clone();
        if !is_op(&argmax, "ArgMax") || argmax.input.len() != 1 || argmax.output.len() != 1 {
            return Ok(None);
        }
        if !int_is(&argmax, "axis", 2) || !int_is(&argmax, "keepdims", 0) {
            return Ok(None);
        }
        let logits = argmax.input[0].clone();
        let found = ix.readers(&logits).into_iter().find(|&r| {
            let reduce = node(model, r);
            is_op(reduce, "ReduceMax")
                && reduce.input.len() == 2
                && reduce.input[0] == logits
                && reduce.output.len() == 1
                && int_is(reduce, "keepdims", 1)
        });
        let Some(r) = found else { return Ok(None) };
        let reduce = node(model, r).clone();
        if model.const_ints(ix, &reduce.input[1]) != Some(vec![2]) {
            return Ok(None);
        }
        let matched = [n, r];
        if overlaps(&matched, taken) {
            return Ok(None);
        }
        let mut b = Builder::new(model, "FuseGreedyCtcTopK");
        let k = b.ints(&[1]);
        let indices = b.model.fresh("imora");
        let attributes = vec![model::int_attr("axis", 2), model::int_attr("largest", 1), model::int_attr("sorted", 1)];
        b.emit("TopK", "", &[&logits, &k], &[&reduce.output[0], &indices], attributes);
        let axes = b.ints(&[2]);
        b.emit("Squeeze", "", &[&indices, &axes], &[&argmax.output[0]], vec![]);
        b.finish(edit, &matched, n.max(r));
        Ok(Some(matched.to_vec()))
    })?;
    Ok(count > 0)
}

/// `PatchEmbedToMatMulPass(batch_dynamic=True, crop_ragged)`: a vit patch embedding conv, kernel equal
/// to stride, as im2col reshapes and a `MatMul` plus the bias.
pub fn patch_embed_to_matmul(model: &mut Model, crop_ragged: bool) -> anyhow::Result<bool> {
    let count = sweep(model, |model, ix, n, taken, edit| {
        let root = node(model, n).clone();
        if !is_op(&root, "Transpose") || root.input.len() != 1 || !ints_are(&root, "perm", &[0, 2, 1]) {
            return Ok(None);
        }
        let Some(r) = producer(model, ix, &root.input[0], "Reshape") else { return Ok(None) };
        let reshape = node(model, r).clone();
        if reshape.input.len() != 2 {
            return Ok(None);
        }
        let Some(c) = producer(model, ix, &reshape.input[0], "Conv") else { return Ok(None) };
        let conv = node(model, c).clone();
        if conv.input.len() < 2 || conv.output.len() != 1 {
            return Ok(None);
        }
        let image = conv.input[0].clone();
        let layout = producer(model, ix, &image, "Transpose").filter(|&t| {
            let t = node(model, t);
            t.input.len() == 1 && ints_are(t, "perm", &[0, 3, 1, 2])
        });
        let (nhwc, nchw) = match layout {
            Some(t) => (Some(node(model, t).input[0].clone()), None),
            None => (None, Some(image.clone())),
        };
        let mut matched = vec![c, r, n];
        if let Some(t) = layout {
            matched.insert(0, t);
        }

        let Some(dims) =
            model.initializer_dims(ix, &conv.input[1]).or_else(|| model.constant(ix, &conv.input[1]).map(|v| v.dims))
        else {
            return Ok(None);
        };
        if dims.len() != 4 || dims[2] != dims[3] || dims[2] < 8 {
            return Ok(None);
        }
        let kernel = dims[2];
        if attr_ints(&conv, "strides") != Some(vec![kernel, kernel]) {
            return Ok(None);
        }
        if attr_ints(&conv, "pads").is_some_and(|p| p.iter().any(|v| *v != 0))
            || attr_string(&conv, "auto_pad").is_some_and(|p| p != "NOTSET")
            || attr_ints(&conv, "dilations").is_some_and(|d| d.iter().any(|v| *v != 1))
            || attr_int(&conv, "group").unwrap_or(1) != 1
        {
            return Ok(None);
        }
        let bias = conv.input.get(2).filter(|b| !b.is_empty()).cloned();
        if let Some(bias) = &bias
            && !model.is_constant(ix, bias)
        {
            return Ok(None);
        }
        let image_ty = ix.ty(nhwc.as_ref().unwrap_or_else(|| nchw.as_ref().unwrap()));
        let Some(shape) = image_ty.and_then(|t| t.shape.clone()).filter(|s| s.len() == 4) else { return Ok(None) };
        let spatial =
            if nhwc.is_some() { [&shape[1], &shape[2], &shape[3]] } else { [&shape[2], &shape[3], &shape[1]] };
        let (Some(height), Some(width), Some(channels)) = (spatial[0].value(), spatial[1].value(), spatial[2].value())
        else {
            return Ok(None);
        };
        if channels != dims[1] || (height % kernel != 0 || width % kernel != 0) != crop_ragged {
            return Ok(None);
        }
        if !valid(model, ix, &matched, &[&root.output[0]]) || overlaps(&matched, taken) {
            return Ok(None);
        }

        let weight = model.constant(ix, &conv.input[1]).ok_or_else(|| anyhow!("unreadable patch weight"))?;
        let (embed, channels, k) = (dims[0] as usize, dims[1] as usize, kernel as usize);
        let item = tensor::item_size(weight.dtype).ok_or_else(|| anyhow!("unsupported patch weight type"))?;
        // `w.transpose(2, 3, 1, 0).reshape(k * k * c, embed)`.
        let mut patch = vec![0u8; weight.raw.len()];
        for o in 0..embed {
            for ci in 0..channels {
                for y in 0..k {
                    for x in 0..k {
                        let from = ((o * channels + ci) * k + y) * k + x;
                        let to = ((y * k + x) * channels + ci) * embed + o;
                        patch[to * item..(to + 1) * item].copy_from_slice(&weight.raw[from * item..(from + 1) * item]);
                    }
                }
            }
        }
        let bias_raw = match &bias {
            Some(bias) => {
                let values = model.constant(ix, bias).ok_or_else(|| anyhow!("unreadable patch bias"))?;
                cast_raw(&values, weight.dtype)?
            }
            None => vec![0u8; embed * item],
        };
        let (height, width) = (height - height % kernel, width - width % kernel);
        let patches = (height / kernel) * (width / kernel);
        let depth = kernel * kernel * channels as i64;

        let mut b = Builder::new(model, "PatchEmbedToMatMul");
        let mut x = match (&nhwc, &nchw) {
            (Some(nhwc), _) => nhwc.clone(),
            (None, Some(nchw)) => b.op("Transpose", &[nchw], vec![model::ints_attr("perm", &[0, 2, 3, 1])]),
            _ => unreachable!(),
        };
        if crop_ragged {
            let start = b.ints(&[0, 0]);
            let end = b.ints(&[height, width]);
            let axes = b.ints(&[1, 2]);
            x = b.op("Slice", &[&x, &start, &end, &axes], vec![]);
        }
        let shape1 = b.ints(&[-1, kernel, width / kernel, kernel * channels as i64]);
        let grid = b.op("Reshape", &[&x, &shape1], vec![]);
        let grouped = b.op("Transpose", &[&grid], vec![model::ints_attr("perm", &[0, 2, 1, 3])]);
        let shape2 = b.ints(&[-1, patches, depth]);
        let cols = b.op("Reshape", &[&grouped, &shape2], vec![]);
        b.typed(
            &cols,
            ValueType { dtype: weight.dtype, shape: Some(vec![Dim::Unknown, Dim::Value(patches), Dim::Value(depth)]) },
        );
        let w = b.constant(tensor::tensor("", weight.dtype, &[depth, embed as i64], patch));
        let proj = b.op("MatMul", &[&cols, &w], vec![]);
        b.typed(
            &proj,
            ValueType {
                dtype: weight.dtype,
                shape: Some(vec![Dim::Unknown, Dim::Value(patches), Dim::Value(embed as i64)]),
            },
        );
        let bias = b.constant(tensor::tensor("", weight.dtype, &[1, 1, embed as i64], bias_raw));
        b.emit("Add", "", &[&proj, &bias], &[&root.output[0]], vec![]);
        b.finish(edit, &matched, n);
        Ok(Some(matched))
    })?;
    Ok(count > 0)
}

/// a constant's values as another float type, `astype`.
fn cast_raw(values: &Values, dtype: i32) -> anyhow::Result<Vec<u8>> {
    if values.dtype == dtype {
        return Ok(values.raw.clone());
    }
    let floats = values.floats().ok_or_else(|| anyhow!("not a number constant"))?;
    Ok(match dtype {
        FLOAT16 => floats.iter().flat_map(|v| half::f16::from_f64(*v).to_bits().to_le_bytes()).collect(),
        FLOAT => floats.iter().flat_map(|v| (*v as f32).to_le_bytes()).collect(),
        other => bail!("cannot cast to {other}"),
    })
}

/// `SymmetrizeConvPadsPass`: an even kernel, stride one, `SAME_UPPER` conv widened to the next odd
/// kernel with symmetric pads, the weights zero extended in front.
pub fn symmetrize_conv_pads(model: &mut Model) -> anyhow::Result<bool> {
    let count = sweep(model, |model, ix, n, taken, edit| {
        let conv = node(model, n).clone();
        if !is_op(&conv, "Conv") || conv.input.len() < 2 || conv.output.len() != 1 {
            return Ok(None);
        }
        if attr_string(&conv, "auto_pad").as_deref() != Some("SAME_UPPER") {
            return Ok(None);
        }
        let kernel = attr_ints(&conv, "kernel_shape").unwrap_or_default();
        let steps: Vec<i64> =
            ["strides", "dilations"].iter().flat_map(|a| attr_ints(&conv, a).unwrap_or_default()).collect();
        if kernel.is_empty() || kernel.iter().any(|k| k % 2 != 0) || steps.iter().any(|s| *s != 1) {
            return Ok(None);
        }
        let weight = &conv.input[1];
        if !model.is_constant(ix, weight) || ix.uses(weight).len() != 1 || overlaps(&[n], taken) {
            return Ok(None);
        }
        let values = model.constant(ix, weight).ok_or_else(|| anyhow!("unreadable conv weight"))?;
        let widened = pad_front(&values, kernel.len())?;
        let mut attributes: Vec<AttributeProto> = conv
            .attribute
            .iter()
            .filter(|a| !matches!(a.name(), "auto_pad" | "kernel_shape" | "pads"))
            .cloned()
            .collect();
        attributes.push(model::ints_attr("kernel_shape", &kernel.iter().map(|k| k + 1).collect::<Vec<_>>()));
        let half: Vec<i64> = kernel.iter().map(|k| k / 2).collect();
        attributes.push(model::ints_attr("pads", &[half.clone(), half].concat()));
        let mut b = Builder::new(model, "SymmetrizeConvPads");
        let odd = b.model.fresh(&format!("{weight}_symmetric"));
        let mut t = tensor::tensor(&odd, widened.dtype, &widened.dims, widened.raw);
        t.name = Some(odd.clone());
        b.initializers.push(t);
        let mut inputs: Vec<&str> = vec![&conv.input[0], &odd];
        inputs.extend(conv.input[2..].iter().map(String::as_str));
        b.emit("Conv", "", &inputs, &[&conv.output[0]], attributes);
        if let Some(last) = b.nodes.last_mut() {
            last.name = conv.name.clone();
        }
        b.finish(edit, &[n], n);
        Ok(Some(vec![n]))
    })?;
    let stuck = asymmetric_pads(model);
    if stuck > 0 {
        bail!("{stuck} asymmetrically padded conv(s) survived the widening");
    }
    Ok(count > 0)
}

/// `np.pad(weight, [(0, 0), (0, 0)] + [(1, 0)] * spatial)`.
fn pad_front(values: &Values, spatial: usize) -> anyhow::Result<Values> {
    let item = tensor::item_size(values.dtype).ok_or_else(|| anyhow!("unsupported weight type"))?;
    let dims: Vec<usize> = values.dims.iter().map(|d| *d as usize).collect();
    if dims.len() != spatial + 2 {
        bail!("the weight has {} dims for {spatial} spatial ones", dims.len());
    }
    let new: Vec<usize> = dims.iter().enumerate().map(|(i, d)| if i >= 2 { d + 1 } else { *d }).collect();
    let total: usize = new.iter().product();
    let mut out = vec![0u8; total * item];
    let count: usize = dims.iter().product();
    let mut index = vec![0usize; dims.len()];
    for flat in 0..count {
        let mut rem = flat;
        for axis in (0..dims.len()).rev() {
            index[axis] = rem % dims[axis];
            rem /= dims[axis];
        }
        let mut to = 0;
        for axis in 0..dims.len() {
            to = to * new[axis] + index[axis] + usize::from(axis >= 2);
        }
        out[to * item..(to + 1) * item].copy_from_slice(&values.raw[flat * item..(flat + 1) * item]);
    }
    Ok(Values { dtype: values.dtype, dims: new.iter().map(|d| *d as i64).collect(), raw: out })
}

fn asymmetric_pads(model: &Model) -> usize {
    let ix = model.index();
    let mut stuck = 0;
    for conv in &model.graph().node {
        if conv.op_type() != "Conv" || conv.input.len() < 2 {
            continue;
        }
        let weight = &conv.input[1];
        let Some(shape) = ix.ty(weight).and_then(|t| t.shape.clone()) else { continue };
        if shape.len() < 3 || !model.is_constant(&ix, weight) {
            continue;
        }
        let kernel: Vec<i64> = shape[2..].iter().filter_map(Dim::value).collect();
        if kernel.len() != shape.len() - 2 || kernel.is_empty() || kernel.iter().any(|k| k % 2 != 0) {
            continue;
        }
        let steps: Vec<i64> =
            ["strides", "dilations"].iter().flat_map(|a| attr_ints(conv, a).unwrap_or_default()).collect();
        if steps.iter().any(|s| *s != 1) || ix.uses(weight).len() != 1 {
            continue;
        }
        let auto_pad = attr_string(conv, "auto_pad").unwrap_or_else(|| "NOTSET".into());
        if auto_pad == "SAME_UPPER" || auto_pad == "SAME_LOWER" {
            stuck += 1;
            continue;
        }
        let pads = attr_ints(conv, "pads").unwrap_or_else(|| vec![0; 2 * kernel.len()]);
        stuck += usize::from(pads[..pads.len() / 2] != pads[pads.len() / 2..]);
    }
    stuck
}

/// `UnpackScrfdHeads`: the merged scrfd head cut into its score, box and landmark branches while the
/// channels are still an axis.
pub fn unpack_scrfd_heads(model: &mut Model) -> anyhow::Result<bool> {
    const ANCHORS: i64 = 2;
    const CHANNELS: [i64; 3] = [1, 4, 10];
    let cell: i64 = CHANNELS.iter().sum();
    let count = sweep(model, |model, ix, n, taken, edit| {
        let split = node(model, n).clone();
        if !is_op(&split, "Split") || split.input.len() != 2 || split.output.len() != 3 || !int_is(&split, "axis", 2) {
            return Ok(None);
        }
        let Some(r) = producer(model, ix, &split.input[0], "Reshape") else { return Ok(None) };
        let reshape = node(model, r).clone();
        if reshape.input.len() != 2 {
            return Ok(None);
        }
        let Some(t) = producer(model, ix, &reshape.input[0], "Transpose") else { return Ok(None) };
        let transpose = node(model, t).clone();
        if transpose.input.len() != 1 || !ints_are(&transpose, "perm", &[0, 2, 3, 1]) {
            return Ok(None);
        }
        if model.const_ints(ix, &split.input[1]).as_deref() != Some(&CHANNELS[..])
            || model.const_ints(ix, &reshape.input[1]) != Some(vec![0, -1, cell])
        {
            return Ok(None);
        }
        let x = transpose.input[0].clone();
        let shape = ix.ty(&x).and_then(|t| t.shape.clone());
        if shape.as_ref().is_none_or(|s| s.len() != 4 || s[1] != Dim::Value(ANCHORS * cell)) {
            return Ok(None);
        }
        let matched = [t, r, n];
        let outputs: Vec<&str> = split.output.iter().map(String::as_str).collect();
        if !valid(model, ix, &matched, &outputs) || overlaps(&matched, taken) {
            return Ok(None);
        }
        let mut b = Builder::new(model, "UnpackScrfdHeads");
        let target = b.ints(&[0, ANCHORS, cell, -1]);
        let grouped = b.op("Reshape", &[&x, &target], vec![]);
        let branches: Vec<String> = (0..3).map(|_| b.model.fresh("imora")).collect();
        let names: Vec<&str> = branches.iter().map(String::as_str).collect();
        b.emit("Split", "", &[&grouped, &split.input[1]], &names, vec![model::int_attr("axis", 2)]);
        for (i, (branch, channels)) in branches.iter().zip(CHANNELS).enumerate() {
            let moved = b.op("Transpose", &[branch], vec![model::ints_attr("perm", &[0, 3, 1, 2])]);
            let rows = b.ints(&[0, -1, channels]);
            b.emit("Reshape", "", &[&moved, &rows], &[&split.output[i]], vec![]);
        }
        b.finish(edit, &matched, n);
        Ok(Some(matched.to_vec()))
    })?;
    Ok(count > 0)
}

/// `SplitLargeReduction(threshold_bytes, subtile_bytes)`: a `MatMul` whose weight column outgrows the
/// threshold as channel parallel sub-`MatMul`s summed.
pub fn split_large_reduction(model: &mut Model, threshold: i64, subtile: i64) -> anyhow::Result<bool> {
    const ELEM: i64 = 2;
    let count = sweep(model, |model, ix, n, taken, edit| {
        let matmul = node(model, n).clone();
        if !is_op(&matmul, "MatMul") || matmul.input.len() != 2 || matmul.output.len() != 1 || overlaps(&[n], taken) {
            return Ok(None);
        }
        let (x, w) = (&matmul.input[0], &matmul.input[1]);
        if !model.is_constant(ix, w) {
            return Ok(None);
        }
        let Some(dims) = model.initializer_dims(ix, w).or_else(|| model.constant(ix, w).map(|v| v.dims)) else {
            return Ok(None);
        };
        if dims.len() != 2 || dims[0] * ELEM <= threshold {
            return Ok(None);
        }
        let Some(rank) = ix.ty(x).and_then(ValueType::rank) else { return Ok(None) };
        let weight = model.constant(ix, w).ok_or_else(|| anyhow!("unreadable weight"))?;
        let item = tensor::item_size(weight.dtype).ok_or_else(|| anyhow!("unsupported weight type"))?;
        let (c_in, columns) = (dims[0], dims[1]);
        let splits = (c_in * ELEM + subtile - 1) / subtile;
        let axis = rank as i64 - 1;
        // python's `round`, ties to even.
        let bounds: Vec<i64> =
            (0..=splits).map(|i| (i as f64 * c_in as f64 / splits as f64).round_ties_even() as i64).collect();
        let base = if w.is_empty() { matmul.output[0].clone() } else { w.clone() };
        let mut b = Builder::new(model, "SplitLargeReduction");
        let mut total: Option<String> = None;
        for i in 0..splits as usize {
            let (lo, hi) = (bounds[i], bounds[i + 1]);
            let stride = columns as usize * item;
            let rows = weight.raw[lo as usize * stride..hi as usize * stride].to_vec();
            let start = b.constant(tensor::from_i64("", &[1], &[lo]));
            let end = b.constant(tensor::from_i64("", &[1], &[hi]));
            let axes = b.constant(tensor::from_i64("", &[1], &[axis]));
            let slice = b.op("Slice", &[x, &start, &end, &axes], vec![]);
            let name = b.model.fresh(&format!("{base}_split{i}"));
            b.initializers.push(tensor::tensor(&name, weight.dtype, &[hi - lo, columns], rows));
            let last = i + 1 == splits as usize;
            let piece = if last && total.is_none() {
                let out = matmul.output[0].clone();
                b.emit("MatMul", "", &[&slice, &name], &[&out], vec![]);
                out
            } else {
                b.op("MatMul", &[&slice, &name], vec![])
            };
            total = Some(match total {
                None => piece,
                Some(sum) if last => {
                    b.emit("Add", "", &[&sum, &piece], &[&matmul.output[0]], vec![]);
                    matmul.output[0].clone()
                }
                Some(sum) => b.op("Add", &[&sum, &piece], vec![]),
            });
        }
        b.finish(edit, &[n], n);
        Ok(Some(vec![n]))
    })?;
    Ok(count > 0)
}

/// `NchwImageInputPass`: the uint8 nhwc image input retyped nchw and the layout transpose deleted.
/// the caller then feeds nchw.
pub fn nchw_image_input(model: &mut Model) -> anyhow::Result<bool> {
    let ix = model.index();
    let Some(image) = model.graph().input.first().cloned() else { return Ok(false) };
    let Some(ty) = model::read_type(&image) else { return Ok(false) };
    let Some(dims) = ty.shape.clone().filter(|s| s.len() == 4) else { return Ok(false) };
    if ty.dtype != tensor::UINT8 {
        return Ok(false);
    }
    let Some(channels) = dims[3].value().filter(|c| (1..=4).contains(c)) else { return Ok(false) };
    let uses = ix.uses(image.name());
    if uses.len() != 1 || !is_op(node(model, uses[0].0), "Cast") {
        return Ok(false);
    }
    let cast = uses[0].0;
    let mut nhwc = vec![cast];
    let shift = channel_shift(model, &ix, &node(model, cast).output[0], channels);
    if let Some(s) = shift {
        nhwc.push(s);
    }
    let head = node(model, *nhwc.last().unwrap()).output[0].clone();
    let readers = ix.readers(&head);
    let transposes: Vec<usize> = readers
        .iter()
        .copied()
        .filter(|&r| is_op(node(model, r), "Transpose") && ints_are(node(model, r), "perm", &[0, 3, 1, 2]))
        .collect();
    if transposes.len() != 1 || readers.iter().any(|&r| r != transposes[0] && !corner_slice(model, &ix, r, 4)) {
        return Ok(false);
    }
    let transpose = transposes[0];
    let moved = node(model, transpose).output[0].clone();
    if ix.is_output(&moved) || ix.is_output(&head) {
        return Ok(false);
    }

    let nchw = vec![dims[0].clone(), Dim::Value(channels), dims[1].clone(), dims[2].clone()];
    let retype = |name: &str, dtype: i32| model::value_info(name, &ValueType { dtype, shape: Some(nchw.clone()) });
    let mut infos = vec![(image.name().to_string(), retype(image.name(), tensor::UINT8))];
    for &n in &nhwc {
        let out = node(model, n).output[0].clone();
        let dtype = ix.dtype(&out).unwrap_or(FLOAT);
        infos.push((out.clone(), retype(&out, dtype)));
    }
    if let Some(s) = shift {
        let constant = node(model, s).input[1].clone();
        let values = model.constant(&ix, &constant).ok_or_else(|| anyhow!("unreadable channel shift"))?;
        let len = values.len() as i64;
        let replaced = tensor::tensor(&constant, values.dtype, &[len, 1, 1], values.raw);
        let graph = model.graph_mut();
        match graph.initializer.iter_mut().find(|t| t.name() == constant) {
            Some(t) => *t = replaced,
            None => {
                if let Some(c) = graph.node.iter_mut().find(|c| c.output.first() == Some(&constant)) {
                    c.attribute = vec![model::tensor_attr("value", replaced)];
                }
            }
        }
    }
    let graph = model.graph_mut();
    for (name, info) in infos {
        if let Some(input) = graph.input.iter_mut().find(|i| i.name() == name) {
            *input = info;
        } else if let Some(v) = graph.value_info.iter_mut().find(|v| v.name() == name) {
            *v = info;
        } else {
            graph.value_info.push(info);
        }
    }
    for n in &mut graph.node {
        for i in &mut n.input {
            if *i == moved {
                *i = head.clone();
            }
        }
    }
    graph.node.remove(transpose);
    graph.value_info.retain(|v| v.name() != moved);
    Ok(true)
}

/// `_channel_shift`: a sole consumer `Add`, `Sub`, `Mul` or `Div` over a private constant on the
/// channel axis, between the cast and the layout transpose.
fn channel_shift(model: &Model, ix: &Index, value: &str, channels: i64) -> Option<usize> {
    let uses = ix.uses(value);
    if uses.len() != 1 {
        return None;
    }
    let n = uses[0].0;
    let shift = node(model, n);
    if !["Add", "Sub", "Mul", "Div"].iter().any(|op| is_op(shift, op)) || shift.input.len() != 2 {
        return None;
    }
    if shift.input[0] != value || shift.output.len() != 1 {
        return None;
    }
    let constant = &shift.input[1];
    let values = model.constant(ix, constant)?;
    if values.dims.len() > 1 || ix.uses(constant).len() != 1 {
        return None;
    }
    matches!(values.len() as i64, 1).then_some(n).or_else(|| (values.len() as i64 == channels).then_some(n))
}

/// `_corner_slice`: `x[:, 0:1, 0:1, ...]` off every axis past the batch.
fn corner_slice(model: &Model, ix: &Index, n: usize, rank: i64) -> bool {
    let slice = node(model, n);
    if !is_op(slice, "Slice") || slice.input.len() != 4 {
        return false;
    }
    let read = |i: usize| model.const_ints(ix, &slice.input[i]);
    let (Some(starts), Some(ends), Some(axes)) = (read(1), read(2), read(3)) else { return false };
    let r = (rank - 1) as usize;
    starts == vec![0; r] && ends == vec![1; r] && axes == (1..rank).collect::<Vec<_>>()
}

/// `HostCtcDecodePass`: the recognizer's greedy ctc head retired for a softmax over the classes, the
/// host taking the argmax. two outputs become one, `logits_softmax`.
pub fn host_ctc_decode(model: &mut Model) -> anyhow::Result<bool> {
    let ix = model.index();
    let graph = model.graph();
    if graph.output.len() != 2 {
        return Ok(false);
    }
    let (indices, probs) = (graph.output[0].name().to_string(), graph.output[1].name().to_string());
    if ix.dtype(&indices) != Some(INT32) || !matches!(ix.dtype(&probs), Some(FLOAT | FLOAT16)) {
        return Ok(false);
    }
    let casts_probs = producer(model, &ix, &probs, "Cast").is_some();
    let Some((logits, index_nodes)) = walk_back(model, &ix, &indices, &["Cast", "ArgMax"]) else { return Ok(false) };
    let chain: &[&str] = if casts_probs {
        &["Cast", "Reciprocal", "ReduceSum", "Exp", "Sub"]
    } else {
        &["Reciprocal", "ReduceSum", "Exp", "Sub"]
    };
    let Some((shifted, prob_nodes)) = walk_back(model, &ix, &probs, chain) else { return Ok(false) };
    let argmax = node(model, index_nodes[1]);
    let reduce_sum = node(model, prob_nodes[prob_nodes.len() - 3]);
    let sub = node(model, prob_nodes[prob_nodes.len() - 1]);
    let Some(max_logits) = sub.input.get(1).cloned() else { return Ok(false) };
    let Some(&rm) = ix.producer.get(&max_logits) else { return Ok(false) };
    let reduce_max = node(model, rm);
    let axes = |n: &NodeProto| n.input.get(1).and_then(|a| model.const_ints(&ix, a));
    let logits_ty = ix.ty(&logits);
    let ok = logits == shifted
        && matches!(logits_ty.map(|t| t.dtype), Some(FLOAT | FLOAT16))
        && logits_ty.and_then(ValueType::rank) == Some(3)
        && attr_int(argmax, "axis").unwrap_or(0) == 2
        && attr_int(argmax, "keepdims").unwrap_or(1) == 0
        && attr_int(argmax, "select_last_index").unwrap_or(0) == 0
        && axes(reduce_sum) == Some(vec![2])
        && attr_int(reduce_sum, "keepdims").unwrap_or(1) == 0
        && reduce_max.op_type() == "ReduceMax"
        && reduce_max.input.first() == Some(&logits)
        && axes(reduce_max) == Some(vec![2])
        && attr_int(reduce_max, "keepdims").unwrap_or(1) == 1
        && !ix.is_output(&max_logits)
        && ix.uses(&max_logits).len() == 1;
    if !ok {
        return Ok(false);
    }
    let logits_ty = logits_ty.cloned().unwrap();
    let mut removed: Vec<usize> = index_nodes.iter().chain(&prob_nodes).copied().collect();
    removed.push(rm);
    let output = "logits_softmax".to_string();
    let softmax = model::node("Softmax", "", &[&logits], &[&output], vec![model::int_attr("axis", 2)]);
    let graph = model.graph_mut();
    let removed: HashSet<usize> = removed.into_iter().collect();
    let mut i = 0;
    graph.node.retain(|_| {
        i += 1;
        !removed.contains(&(i - 1))
    });
    graph.node.push(softmax);
    graph.output.clear();
    graph.output.push(model::value_info(&output, &logits_ty));
    Ok(true)
}

/// `_walk_back`: from a value through the given ops, consumer first, every step read only by the next.
fn walk_back(model: &Model, ix: &Index, value: &str, ops: &[&str]) -> Option<(String, Vec<usize>)> {
    let mut value = value.to_string();
    let mut nodes = Vec::new();
    for (depth, op) in ops.iter().enumerate() {
        if depth > 0 && (ix.is_output(&value) || ix.uses(&value).len() != 1) {
            return None;
        }
        let &n = ix.producer.get(&value)?;
        let found = node(model, n);
        if found.op_type() != *op || found.output.len() != 1 {
            return None;
        }
        value = found.input.first().filter(|i| !i.is_empty())?.clone();
        nodes.push(n);
    }
    Some((value, nodes))
}

/// `BroadcastShapeWorkaroundPass`: `ElideMaskQueryAxis` and `KeepdimsMeanPool`, for migraphx.
pub fn broadcast_shape_workaround(model: &mut Model) -> anyhow::Result<bool> {
    let fused = model.graph().node.iter().filter(|n| n.op_type() == "Attention").count();
    if fused > 0 {
        bail!("{fused} fused Attention op(s) are still to be decomposed");
    }
    let count = sweep(model, |model, ix, n, taken, edit| {
        if let Some(found) = elide_mask_query_axis(model, ix, n, taken, edit)? {
            return Ok(Some(found));
        }
        keepdims_mean_pool(model, ix, n, taken, edit)
    })?;
    if count > 0 {
        model.remove_unused();
    }
    let stuck = unkept_mean_pools(model) + live_zero_mask_adds(model);
    if stuck > 0 {
        bail!("{stuck} broadcast-shape site(s) survived the workaround");
    }
    Ok(count > 0)
}

/// `ElideMaskQueryAxis`: the zero `Add` stretching a padding mask over the query axis dropped, the
/// score `Add` broadcasting it itself. it leaves the nodes it matched, the unused ones go after.
fn elide_mask_query_axis(
    model: &mut Model,
    ix: &Index,
    n: usize,
    taken: &HashSet<usize>,
    edit: &mut Edit,
) -> anyhow::Result<Option<Vec<usize>>> {
    let add = node(model, n).clone();
    if !is_op(&add, "Add") || add.input.len() != 2 || add.output.len() != 1 {
        return Ok(None);
    }
    let Some(m) = producer(model, ix, &add.input[0], "MatMul") else { return Ok(None) };
    if node(model, m).input.len() != 2 {
        return Ok(None);
    }
    let Some(z) = producer(model, ix, &add.input[1], "Add") else { return Ok(None) };
    let inner = node(model, z).clone();
    if inner.input.len() != 2 {
        return Ok(None);
    }
    let (mask, zeros) = (&inner.input[0], &inner.input[1]);
    let Some(fill) = model.constant(ix, zeros) else { return Ok(None) };
    if !fill.all_zero() {
        return Ok(None);
    }
    let Some(dims) = ix.ty(mask).and_then(|t| t.shape.clone()).filter(|d| d.len() == 4) else { return Ok(None) };
    let (Some(1), Some(keys)) = (dims[2].value(), dims[3].value()) else { return Ok(None) };
    if fill.dims.len() > 4 {
        return Ok(None);
    }
    let mut stretch = vec![1i64; 4 - fill.dims.len()];
    stretch.extend(&fill.dims);
    if stretch != [1, 1, keys, 1] || overlaps(&[n], taken) {
        return Ok(None);
    }
    let mut b = Builder::new(model, "ElideMaskQueryAxis");
    b.emit("Add", "", &[&add.input[0], mask], &[&add.output[0]], vec![]);
    b.finish(edit, &[n], n);
    Ok(Some(vec![n]))
}

/// `KeepdimsMeanPool`: the masked mean pool's reductions keep their axis, squeezed after the `Div`.
fn keepdims_mean_pool(
    model: &mut Model,
    ix: &Index,
    n: usize,
    taken: &HashSet<usize>,
    edit: &mut Edit,
) -> anyhow::Result<Option<Vec<usize>>> {
    let div = node(model, n).clone();
    if !is_op(&div, "Div") || div.input.len() != 2 || div.output.len() != 1 {
        return Ok(None);
    }
    let (summed, count) = (&div.input[0], &div.input[1]);
    let Some(s) = producer(model, ix, summed, "ReduceSum") else { return Ok(None) };
    let sum_reduce = node(model, s).clone();
    if sum_reduce.input.len() != 2 || sum_reduce.output.len() != 1 {
        return Ok(None);
    }
    // the unsqueezed arm first, as `OrValue` tries it.
    let unsqueezed = producer(model, ix, count, "Unsqueeze").and_then(|u| {
        let unsq = node(model, u);
        let inner = producer(model, ix, unsq.input.first()?, "ReduceSum")?;
        (unsq.input.len() == 2 && node(model, inner).input.len() == 2).then_some((u, inner))
    });
    let (arm, c, unsq_axes) = match unsqueezed {
        Some((u, inner)) => (Some(u), inner, Some(node(model, u).input[1].clone())),
        None => match producer(model, ix, count, "ReduceSum").filter(|&r| node(model, r).input.len() == 2) {
            Some(r) => (None, r, None),
            None => return Ok(None),
        },
    };
    let count_reduce = node(model, c).clone();
    let (weighted, sum_axes) = (&sum_reduce.input[0], &sum_reduce.input[1]);
    let (mask, count_axes) = (&count_reduce.input[0], &count_reduce.input[1]);
    let pooled = &div.output[0];
    if ix.is_output(summed) || ix.is_output(count) {
        return Ok(None);
    }
    let axis = |axes: Option<Vec<i64>>, rank: i64| {
        axes.filter(|a| a.len() == 1).map(|a| if a[0] < 0 { a[0] + rank } else { a[0] })
    };
    if let Some(u) = &unsq_axes
        && axis(model.const_ints(ix, u), 2) != Some(1)
    {
        return Ok(None);
    }
    if axis(model.const_ints(ix, sum_axes), 3) != Some(1) || axis(model.const_ints(ix, count_axes), 2) != Some(1) {
        return Ok(None);
    }
    if attr_int(&sum_reduce, "keepdims").unwrap_or(1) != 0 {
        return Ok(None);
    }
    if attr_int(&count_reduce, "keepdims").unwrap_or(1) != if arm.is_some() { 0 } else { 1 } {
        return Ok(None);
    }
    if ix.ty(weighted).and_then(ValueType::rank) != Some(3) || ix.ty(mask).and_then(ValueType::rank) != Some(2) {
        return Ok(None);
    }
    let Some(pooled_ty) = ix.ty(pooled).cloned().filter(|t| t.rank() == Some(2)) else { return Ok(None) };
    if ix.is_output(pooled) {
        return Ok(None);
    }
    let mut matched = vec![s, c, n];
    if let Some(u) = arm {
        matched.push(u);
    }
    let counted = count_reduce.output[0].clone();
    if !valid(model, ix, &matched, &[pooled]) || overlaps(&matched, taken) {
        return Ok(None);
    }
    let shape = pooled_ty.shape.clone().unwrap();
    let (batch, width) = (shape[0].clone(), shape[1].clone());
    let like =
        |template: &str, dims: Vec<Dim>| ValueType { dtype: ix.dtype(template).unwrap_or(FLOAT), shape: Some(dims) };
    let keeping = |node: &NodeProto| {
        let mut attributes: Vec<AttributeProto> =
            node.attribute.iter().filter(|a| a.name() != "keepdims").cloned().collect();
        attributes.push(model::int_attr("keepdims", 1));
        attributes
    };
    let mut b = Builder::new(model, "KeepdimsMeanPool");
    let total = b.op("ReduceSum", &[weighted, sum_axes], keeping(&sum_reduce));
    b.typed(&total, like(summed, vec![batch.clone(), Dim::Value(1), width.clone()]));
    let kept = b.op("ReduceSum", &[mask, count_axes], keeping(&count_reduce));
    b.typed(&kept, like(&counted, vec![batch.clone(), Dim::Value(1)]));
    let axes = unsq_axes.clone().unwrap_or_else(|| sum_axes.clone());
    let column = b.op("Unsqueeze", &[&kept, &axes], vec![]);
    b.typed(&column, like(count, vec![batch.clone(), Dim::Value(1), Dim::Value(1)]));
    let quotient = b.op("Div", &[&total, &column], vec![]);
    b.typed(&quotient, ValueType { dtype: pooled_ty.dtype, shape: Some(vec![batch, Dim::Value(1), width]) });
    b.emit("Squeeze", "", &[&quotient, sum_axes], &[pooled], vec![]);
    b.finish(edit, &matched, n);
    Ok(Some(matched))
}

fn unkept_mean_pools(model: &Model) -> usize {
    let ix = model.index();
    model
        .graph()
        .node
        .iter()
        .filter(|div| div.op_type() == "Div" && div.input.len() == 2)
        .filter_map(|div| ix.producer.get(&div.input[0]).map(|&r| &model.graph().node[r]))
        .filter(|reduce| reduce.op_type() == "ReduceSum" && !reduce.input.is_empty())
        .filter(|reduce| ix.ty(&reduce.input[0]).and_then(ValueType::rank) == Some(3))
        .filter(|reduce| {
            let axes = reduce.input.get(1).and_then(|a| model.const_ints(&ix, a)).filter(|a| a.len() == 1);
            axes.map(|a| if a[0] < 0 { a[0] + 3 } else { a[0] }) == Some(1)
                && attr_int(reduce, "keepdims").unwrap_or(1) == 0
        })
        .count()
}

fn live_zero_mask_adds(model: &Model) -> usize {
    let ix = model.index();
    let mut stuck = 0;
    for add in &model.graph().node {
        if add.op_type() != "Add" || add.input.len() != 2 {
            continue;
        }
        let producers: Vec<&NodeProto> =
            add.input.iter().filter_map(|i| ix.producer.get(i)).map(|&p| &model.graph().node[p]).collect();
        if !producers.iter().any(|p| p.op_type() == "MatMul") {
            continue;
        }
        for adder in producers.iter().filter(|p| p.op_type() == "Add") {
            let zero = adder.input.iter().any(|i| model.constant(&ix, i).is_some_and(|v| v.all_zero()));
            stuck += usize::from(zero);
        }
    }
    stuck
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_weights_in_front() {
        let values = Values {
            dtype: tensor::FLOAT,
            dims: vec![1, 1, 2, 2],
            raw: tensor::from_f32("", &[4], &[1.0, 2.0, 3.0, 4.0]).raw_data.unwrap(),
        };
        let padded = pad_front(&values, 2).unwrap();
        assert_eq!(padded.dims, vec![1, 1, 3, 3]);
        assert_eq!(padded.floats().unwrap(), vec![0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 0.0, 3.0, 4.0]);
    }

    #[test]
    fn rounds_split_bounds_like_python() {
        let (c_in, splits) = (5i64, 2i64);
        let bounds: Vec<i64> =
            (0..=splits).map(|i| (i as f64 * c_in as f64 / splits as f64).round_ties_even() as i64).collect();
        assert_eq!(bounds, vec![0, 2, 5]);
    }
}
