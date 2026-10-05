// `onnx.f16.derive`: an fp32 graph narrowed to fp16, every value but the slots the operator schemas
// pin. float inputs stay fp32 behind a cast, outputs come back fp16.

use std::collections::{HashMap, HashSet};

use anyhow::anyhow;

use crate::{
    model::{self, Model},
    schema,
    tensor::{self, BOOL, FLOAT, FLOAT16, INT64},
};

/// the element type of every value, inferred node by node from the graph inputs and initializers,
/// as `ReinferPass` would. an op it has no rule for keeps what the graph declared.
pub fn infer_dtypes(model: &Model) -> anyhow::Result<HashMap<String, i32>> {
    let graph = model.graph();
    let index = model.index();
    let mut types: HashMap<String, i32> = HashMap::new();
    for info in &graph.input {
        if let Some(value) = model::read_type(info) {
            types.insert(info.name().to_string(), value.dtype);
        }
    }
    for t in &graph.initializer {
        types.insert(t.name().to_string(), t.data_type());
    }
    for node in &graph.node {
        let inputs: Vec<Option<i32>> =
            node.input.iter().map(|i| if i.is_empty() { None } else { types.get(i).copied() }).collect();
        let inferred = output_dtypes(node, &inputs);
        for (slot, output) in node.output.iter().enumerate().filter(|(_, o)| !o.is_empty()) {
            let dtype = inferred
                .get(slot)
                .copied()
                .flatten()
                .or_else(|| index.dtype(output))
                .ok_or_else(|| anyhow!("no type for {output}, an output of {}", node.op_type()))?;
            types.insert(output.clone(), dtype);
        }
    }
    Ok(types)
}

/// what each output of a node holds, given what its inputs hold.
fn output_dtypes(node: &crate::proto::onnx::NodeProto, inputs: &[Option<i32>]) -> Vec<Option<i32>> {
    let first = inputs.first().copied().flatten();
    let count = node.output.len().max(1);
    let all = |dtype: Option<i32>| vec![dtype; count];
    if !node.domain().is_empty() && node.domain() != "ai.onnx" {
        return match (node.domain(), node.op_type()) {
            ("com.microsoft", "SkipLayerNormalization") => {
                let mut out = all(first);
                for slot in [1, 2] {
                    if let Some(o) = out.get_mut(slot) {
                        *o = Some(FLOAT);
                    }
                }
                out
            }
            _ => all(None),
        };
    }
    match node.op_type() {
        "Cast" => all(model::attr_int(node, "to").map(|t| t as i32)),
        "CastLike" => all(inputs.get(1).copied().flatten()),
        "Shape" | "Size" | "ArgMax" | "ArgMin" | "NonZero" | "NonMaxSuppression" => all(Some(INT64)),
        "Equal" | "Less" | "Greater" | "LessOrEqual" | "GreaterOrEqual" | "Not" | "And" | "Or" | "Xor" | "IsNaN"
        | "IsInf" => all(Some(BOOL)),
        "Constant" => all(model::constant_node_values(node, std::path::Path::new(".")).map(|values| values.dtype)),
        "ConstantOfShape" => {
            all(Some(model::attr(node, "value").and_then(|a| a.t.as_ref()).map_or(FLOAT, |t| t.data_type())))
        }
        "Where" => all(inputs.get(1).copied().flatten()),
        "TopK" => vec![first, Some(INT64)],
        "MaxPool" => vec![first, Some(INT64)],
        "Dropout" => vec![first, Some(BOOL)],
        "LayerNormalization" => {
            let stash = model::attr_int(node, "stash_type").unwrap_or(1) as i32;
            let mut out = all(first);
            for slot in [1, 2] {
                if let Some(o) = out.get_mut(slot) {
                    *o = Some(stash);
                }
            }
            out
        }
        _ => all(first),
    }
}

/// the shapes `ReinferPass` finds that the exports leave out, which are only ever a `Gather`'s:
/// the data's dims around the axis, the indices' in its place.
fn infer_missing_shapes(model: &mut Model) {
    let index = model.index();
    let mut found = Vec::new();
    for node in &model.graph().node {
        let Some(output) = node.output.first() else { continue };
        if node.op_type() != "Gather" || node.input.len() != 2 || index.ty(output).is_some_and(|t| t.shape.is_some()) {
            continue;
        }
        let (Some(data), Some(indices)) = (index.ty(&node.input[0]), index.ty(&node.input[1])) else { continue };
        let (Some(data_shape), Some(indices_shape)) = (&data.shape, &indices.shape) else { continue };
        let rank = data_shape.len() as i64;
        let axis = model::attr_int(node, "axis").unwrap_or(0);
        let axis = if axis < 0 { axis + rank } else { axis };
        if !(0..rank).contains(&axis) {
            continue;
        }
        let axis = axis as usize;
        let shape = [&data_shape[..axis], &indices_shape[..], &data_shape[axis + 1..]].concat();
        found.push((output.clone(), model::ValueType { dtype: data.dtype, shape: Some(shape) }));
    }
    let graph = model.graph_mut();
    for (name, value) in found {
        graph.value_info.retain(|v| v.name() != name);
        graph.value_info.push(model::value_info(&name, &value));
    }
}

/// `NarrowToFloat16Pass` over the dtypes `infer_dtypes` gives.
pub fn narrow(model: &mut Model) -> anyhow::Result<()> {
    infer_missing_shapes(model);
    let mut dtypes = infer_dtypes(model)?;
    let opset = model.opset();
    let index = model.index();
    let graph = model.graph();
    let pinned: HashSet<String> = graph
        .node
        .iter()
        .flat_map(|node| {
            schema::fp32_only(node.op_type(), node.domain(), opset)
                .iter()
                .filter_map(|&slot| node.input.get(slot).filter(|i| !i.is_empty()).cloned())
        })
        .collect();
    let outputs = index.outputs.clone();

    let mut narrowed = Vec::new();
    for t in &mut model.graph_mut().initializer {
        if t.data_type() != FLOAT || pinned.contains(t.name()) {
            continue;
        }
        if tensor::external(t).is_some() {
            narrowed.push(t.name().to_string());
            t.data_type = Some(FLOAT16);
        } else {
            let raw = tensor::bytes(t, std::path::Path::new("."))?;
            tensor::set_raw(t, FLOAT16, tensor::narrow_bytes(&raw));
        }
        dtypes.insert(t.name().to_string(), FLOAT16);
    }
    for name in &narrowed {
        model.mark_narrowed(name);
    }

    let dir = model.dir.clone();
    for node in &mut model.graph_mut().node {
        let first = node.output.first().cloned().unwrap_or_default();
        let kept = pinned.contains(&first) || outputs.contains(&first);
        // a cast that targeted fp32 now targets fp16, unless it feeds a pinned slot or is an output.
        if node.op_type() == "Cast" && model::attr_int(node, "to") == Some(FLOAT as i64) && !kept {
            model::set_attr(node, model::int_attr("to", FLOAT16 as i64));
        }
        // a constant holds its tensor in an attribute no initializer walk reaches.
        if node.op_type() == "Constant"
            && !kept
            && let Some(a) = node.attribute.iter_mut().find(|a| a.name() == "value")
            && let Some(t) = a.t.as_mut()
            && t.data_type() == FLOAT
        {
            let raw = tensor::bytes(t, &dir)?;
            tensor::set_raw(t, FLOAT16, tensor::narrow_bytes(&raw));
        }
        for value in node.output.iter().filter(|o| !o.is_empty()) {
            if dtypes.get(value) == Some(&FLOAT) && !pinned.contains(value) && !outputs.contains(value) {
                dtypes.insert(value.clone(), FLOAT16);
            }
        }
    }

    let float_inputs: Vec<String> = model
        .graph()
        .input
        .iter()
        .filter(|i| dtypes.get(i.name()) == Some(&FLOAT) && !index.initializers.contains_key(i.name()))
        .map(|i| i.name().to_string())
        .collect();
    for input in float_inputs {
        cast_after_input(model, &input, &mut dtypes);
    }
    for output in &model.graph().output {
        if dtypes.get(output.name()) == Some(&FLOAT) {
            dtypes.insert(output.name().to_string(), FLOAT16);
        }
    }

    // a cast the narrowing retargeted onto its own input type is now a full tensor copy of nothing.
    let mut renames: HashMap<String, String> = HashMap::new();
    model.graph_mut().node.retain(|node| {
        let identity = node.op_type() == "Cast"
            && node.domain().is_empty()
            && node.input.first().and_then(|s| dtypes.get(s)).copied().map(i64::from) == model::attr_int(node, "to")
            && !outputs.contains(&node.output[0]);
        if identity {
            renames.insert(node.output[0].clone(), node.input[0].clone());
        }
        !identity
    });
    if !renames.is_empty() {
        let resolve = |name: &String| {
            let mut name = name.clone();
            while let Some(next) = renames.get(&name) {
                name = next.clone();
            }
            name
        };
        for node in &mut model.graph_mut().node {
            for input in &mut node.input {
                *input = resolve(input);
            }
        }
    }

    write_dtypes(model, &dtypes);
    Ok(())
}

/// keeps a float graph input fp32 and narrows it for everything downstream.
fn cast_after_input(model: &mut Model, input: &str, dtypes: &mut HashMap<String, i32>) {
    let narrowed = model.fresh(&format!("{input}_narrow"));
    for node in &mut model.graph_mut().node {
        for i in &mut node.input {
            if i == input {
                *i = narrowed.clone();
            }
        }
    }
    let mut cast = model::node("Cast", "", &[input], &[&narrowed], vec![model::int_attr("to", FLOAT16 as i64)]);
    cast.name = Some(format!("{input}/narrow"));
    model.graph_mut().node.insert(0, cast);
    let shape = model.index().ty(input).and_then(|t| t.shape.clone());
    model.graph_mut().value_info.push(model::value_info(&narrowed, &model::ValueType { dtype: FLOAT16, shape }));
    dtypes.insert(narrowed, FLOAT16);
}

/// writes the narrowed types into the graph's declarations, a declaration added where a value had none.
fn write_dtypes(model: &mut Model, dtypes: &HashMap<String, i32>) {
    let graph = model.graph_mut();
    let produced: HashSet<String> = graph.node.iter().flat_map(|n| n.output.iter().cloned()).collect();
    let mut declared: HashSet<String> = HashSet::new();
    for info in graph.value_info.iter_mut().chain(graph.output.iter_mut()) {
        if let Some(dtype) = dtypes.get(info.name()) {
            model::set_dtype(info, *dtype);
        }
        declared.insert(info.name().to_string());
    }
    graph.value_info.retain(|v| produced.contains(v.name()));
    let initializers: HashSet<String> = graph.initializer.iter().map(|t| t.name().to_string()).collect();
    let mut missing: Vec<&String> = produced
        .iter()
        .filter(|name| !name.is_empty() && !declared.contains(*name) && !initializers.contains(*name))
        .collect();
    missing.sort();
    for name in missing {
        if let Some(dtype) = dtypes.get(name) {
            graph.value_info.push(model::value_info(name, &model::ValueType { dtype: *dtype, shape: None }));
        }
    }
}
