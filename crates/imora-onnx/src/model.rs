// a loaded onnx model and the graph surgery the passes share: who produces and reads each value,
// constants, fresh names, replacing nodes, and writing the model back with its weights.

use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, anyhow, bail};
use protobuf::Message;

use crate::{
    proto::onnx::{
        AttributeProto, GraphProto, ModelProto, NodeProto, TensorProto, TypeProto, ValueInfoProto,
        attribute_proto::AttributeType, tensor_shape_proto::Dimension,
    },
    tensor::{self, Values},
};

/// one dimension of a declared shape.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Dim {
    Value(i64),
    Param(String),
    Unknown,
}

impl Dim {
    pub fn value(&self) -> Option<i64> {
        match self {
            Dim::Value(v) => Some(*v),
            _ => None,
        }
    }
}

/// a value's declared element type and shape.
#[derive(Clone, Debug, Default)]
pub struct ValueType {
    pub dtype: i32,
    pub shape: Option<Vec<Dim>>,
}

impl ValueType {
    pub fn rank(&self) -> Option<usize> {
        self.shape.as_ref().map(Vec::len)
    }

    /// the dimension at an axis, negative counting from the end.
    pub fn dim(&self, axis: isize) -> Option<&Dim> {
        let shape = self.shape.as_ref()?;
        let index = if axis < 0 { shape.len() as isize + axis } else { axis };
        shape.get(usize::try_from(index).ok()?)
    }
}

pub fn read_type(info: &ValueInfoProto) -> Option<ValueType> {
    let tensor = info.type_.as_ref()?.tensor_type();
    let shape = tensor.shape.as_ref().map(|shape| {
        shape
            .dim
            .iter()
            .map(|d| {
                if d.has_dim_value() {
                    Dim::Value(d.dim_value())
                } else if d.has_dim_param() && !d.dim_param().is_empty() {
                    Dim::Param(d.dim_param().to_string())
                } else {
                    Dim::Unknown
                }
            })
            .collect()
    });
    Some(ValueType { dtype: tensor.elem_type(), shape })
}

pub fn value_info(name: &str, value: &ValueType) -> ValueInfoProto {
    let mut info = ValueInfoProto::new();
    info.name = Some(name.to_string());
    let mut ty = TypeProto::new();
    let tensor = ty.mut_tensor_type();
    tensor.elem_type = Some(value.dtype);
    if let Some(shape) = &value.shape {
        let proto = tensor.shape.mut_or_insert_default();
        for dim in shape {
            let mut d = Dimension::new();
            match dim {
                Dim::Value(v) => d.set_dim_value(*v),
                Dim::Param(p) => d.set_dim_param(p.clone()),
                Dim::Unknown => {}
            }
            proto.dim.push(d);
        }
    }
    info.type_ = Some(ty).into();
    info
}

/// sets the element type a declaration carries, keeping its shape.
pub fn set_dtype(info: &mut ValueInfoProto, dtype: i32) {
    info.type_.mut_or_insert_default().mut_tensor_type().elem_type = Some(dtype);
}

/// who produces and who reads each value of the graph.
pub struct Index {
    pub producer: HashMap<String, usize>,
    /// the nodes reading a value, once per input slot it fills.
    pub uses: HashMap<String, Vec<(usize, usize)>>,
    pub outputs: HashSet<String>,
    pub inputs: HashSet<String>,
    pub initializers: HashMap<String, usize>,
    pub types: HashMap<String, ValueType>,
}

impl Index {
    pub fn new(graph: &GraphProto) -> Self {
        let mut producer = HashMap::new();
        let mut uses: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        for (i, node) in graph.node.iter().enumerate() {
            for output in node.output.iter().filter(|o| !o.is_empty()) {
                producer.insert(output.clone(), i);
            }
            for (slot, input) in node.input.iter().enumerate().filter(|(_, n)| !n.is_empty()) {
                uses.entry(input.clone()).or_default().push((i, slot));
            }
        }
        let mut types = HashMap::new();
        for info in graph.value_info.iter().chain(&graph.input).chain(&graph.output) {
            if let Some(value) = read_type(info) {
                types.insert(info.name().to_string(), value);
            }
        }
        for t in &graph.initializer {
            types.insert(
                t.name().to_string(),
                ValueType { dtype: t.data_type(), shape: Some(t.dims.iter().map(|d| Dim::Value(*d)).collect()) },
            );
        }
        Self {
            producer,
            uses,
            outputs: graph.output.iter().map(|o| o.name().to_string()).collect(),
            inputs: graph.input.iter().map(|i| i.name().to_string()).collect(),
            initializers: graph.initializer.iter().enumerate().map(|(i, t)| (t.name().to_string(), i)).collect(),
            types,
        }
    }

    pub fn uses(&self, value: &str) -> &[(usize, usize)] {
        self.uses.get(value).map_or(&[], Vec::as_slice)
    }

    /// the distinct nodes reading a value.
    pub fn readers(&self, value: &str) -> Vec<usize> {
        let mut nodes: Vec<usize> = self.uses(value).iter().map(|(n, _)| *n).collect();
        nodes.dedup();
        nodes
    }

    pub fn is_output(&self, value: &str) -> bool {
        self.outputs.contains(value)
    }

    pub fn single_use(&self, value: &str) -> bool {
        self.uses(value).len() == 1 && !self.is_output(value)
    }

    pub fn ty(&self, value: &str) -> Option<&ValueType> {
        self.types.get(value)
    }

    pub fn dtype(&self, value: &str) -> Option<i32> {
        self.types.get(value).map(|t| t.dtype)
    }
}

/// a node's attribute lookups.
pub fn attr<'a>(node: &'a NodeProto, name: &str) -> Option<&'a AttributeProto> {
    node.attribute.iter().find(|a| a.name() == name)
}

pub fn attr_int(node: &NodeProto, name: &str) -> Option<i64> {
    attr(node, name).map(AttributeProto::i)
}

pub fn attr_float(node: &NodeProto, name: &str) -> Option<f32> {
    attr(node, name).map(AttributeProto::f)
}

pub fn attr_ints(node: &NodeProto, name: &str) -> Option<Vec<i64>> {
    attr(node, name).map(|a| a.ints.clone())
}

pub fn attr_string(node: &NodeProto, name: &str) -> Option<String> {
    attr(node, name).map(|a| String::from_utf8_lossy(a.s()).into_owned())
}

pub fn int_attr(name: &str, value: i64) -> AttributeProto {
    let mut a = AttributeProto::new();
    a.name = Some(name.into());
    a.type_ = Some(AttributeType::INT.into());
    a.i = Some(value);
    a
}

pub fn float_attr(name: &str, value: f32) -> AttributeProto {
    let mut a = AttributeProto::new();
    a.name = Some(name.into());
    a.type_ = Some(AttributeType::FLOAT.into());
    a.f = Some(value);
    a
}

pub fn ints_attr(name: &str, values: &[i64]) -> AttributeProto {
    let mut a = AttributeProto::new();
    a.name = Some(name.into());
    a.type_ = Some(AttributeType::INTS.into());
    a.ints = values.to_vec();
    a
}

pub fn tensor_attr(name: &str, value: TensorProto) -> AttributeProto {
    let mut a = AttributeProto::new();
    a.name = Some(name.into());
    a.type_ = Some(AttributeType::TENSOR.into());
    a.t = Some(value).into();
    a
}

pub fn set_attr(node: &mut NodeProto, attribute: AttributeProto) {
    match node.attribute.iter_mut().find(|a| a.name() == attribute.name()) {
        Some(existing) => *existing = attribute,
        None => node.attribute.push(attribute),
    }
}

pub fn node(op: &str, domain: &str, inputs: &[&str], outputs: &[&str], attributes: Vec<AttributeProto>) -> NodeProto {
    let mut n = NodeProto::new();
    n.op_type = Some(op.into());
    if !domain.is_empty() {
        n.domain = Some(domain.into());
    }
    n.input = inputs.iter().map(|s| s.to_string()).collect();
    n.output = outputs.iter().map(|s| s.to_string()).collect();
    n.attribute = attributes;
    n
}

/// what a pass changes: nodes removed and added, the added ones placed before an existing node.
#[derive(Default)]
pub struct Edit {
    pub remove: Vec<usize>,
    pub add: Vec<(usize, NodeProto)>,
    pub initializers: Vec<TensorProto>,
    pub types: Vec<(String, ValueType)>,
}

pub struct Model {
    pub proto: ModelProto,
    /// the folder external data locations are read against.
    pub dir: PathBuf,
    /// external fp32 initializers declared fp16, narrowed as they are written.
    narrowed: HashSet<String>,
    names: Option<HashSet<String>>,
    counter: usize,
}

impl Model {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let proto = ModelProto::parse_from_bytes(&bytes).with_context(|| format!("parsing {}", path.display()))?;
        Ok(Self {
            proto,
            dir: path.parent().unwrap_or(Path::new(".")).to_path_buf(),
            narrowed: HashSet::new(),
            names: None,
            counter: 0,
        })
    }

    pub fn graph(&self) -> &GraphProto {
        &self.proto.graph
    }

    pub fn graph_mut(&mut self) -> &mut GraphProto {
        self.proto.graph.mut_or_insert_default()
    }

    pub fn index(&self) -> Index {
        Index::new(self.graph())
    }

    /// the version of the default domain the model imports.
    pub fn opset(&self) -> i64 {
        self.proto
            .opset_import
            .iter()
            .find(|o| o.domain().is_empty() || o.domain() == "ai.onnx")
            .map_or(0, |o| o.version())
    }

    pub fn ensure_opset(&mut self, domain: &str, version: i64) {
        if !self.proto.opset_import.iter().any(|o| o.domain() == domain) {
            let mut o = crate::proto::onnx::OperatorSetIdProto::new();
            o.domain = Some(domain.into());
            o.version = Some(version);
            self.proto.opset_import.push(o);
        }
    }

    /// a value name no node, value or initializer of the graph has yet.
    pub fn fresh(&mut self, stem: &str) -> String {
        if self.names.is_none() {
            let graph = &self.proto.graph;
            let mut names: HashSet<String> = HashSet::new();
            for n in &graph.node {
                names.extend(n.input.iter().chain(&n.output).cloned());
                names.insert(n.name().to_string());
            }
            names.extend(graph.initializer.iter().map(|t| t.name().to_string()));
            names
                .extend(graph.input.iter().chain(&graph.output).chain(&graph.value_info).map(|v| v.name().to_string()));
            self.names = Some(names);
        }
        let names = self.names.as_mut().unwrap();
        loop {
            self.counter += 1;
            let name = format!("{stem}_{}", self.counter);
            if names.insert(name.clone()) {
                return name;
            }
        }
    }

    /// an initializer's or a `Constant`'s value.
    pub fn constant(&self, index: &Index, value: &str) -> Option<Values> {
        if let Some(&i) = index.initializers.get(value) {
            let t = &self.graph().initializer[i];
            let mut raw = tensor::bytes(t, &self.dir).ok()?;
            let mut dtype = t.data_type();
            if self.narrowed.contains(t.name()) {
                raw = tensor::narrow_bytes(&raw);
                dtype = tensor::FLOAT16;
            }
            return Some(Values { dtype, dims: t.dims.clone(), raw });
        }
        let node = &self.graph().node[*index.producer.get(value)?];
        if node.op_type() != "Constant" || !node.domain().is_empty() {
            return None;
        }
        constant_node_values(node, &self.dir)
    }

    /// the declared dims of an initializer, without reading it.
    pub fn initializer_dims(&self, index: &Index, value: &str) -> Option<Vec<i64>> {
        index.initializers.get(value).map(|&i| self.graph().initializer[i].dims.clone())
    }

    pub fn is_constant(&self, index: &Index, value: &str) -> bool {
        index.initializers.contains_key(value)
            || index.producer.get(value).is_some_and(|&n| {
                let node = &self.graph().node[n];
                node.op_type() == "Constant" && node.domain().is_empty()
            })
    }

    pub fn const_ints(&self, index: &Index, value: &str) -> Option<Vec<i64>> {
        self.constant(index, value)?.ints()
    }

    /// applies an edit: removed nodes dropped, added ones placed, new initializers kept unless one of
    /// their name exists, as onnxscript keeps the first.
    pub fn apply(&mut self, mut edit: Edit) {
        let removed: HashSet<usize> = edit.remove.iter().copied().collect();
        edit.add.sort_by_key(|(at, _)| *at);
        let graph = self.proto.graph.mut_or_insert_default();
        let old = std::mem::take(&mut graph.node);
        let mut added = edit.add.into_iter().peekable();
        for (i, n) in old.into_iter().enumerate() {
            while let Some((_, new)) = added.next_if(|(at, _)| *at <= i) {
                graph.node.push(new);
            }
            if !removed.contains(&i) {
                graph.node.push(n);
            }
        }
        graph.node.extend(added.map(|(_, n)| n));
        let existing: HashSet<String> = graph.initializer.iter().map(|t| t.name().to_string()).collect();
        for t in edit.initializers {
            if !existing.contains(t.name()) {
                graph.initializer.push(t);
            }
        }
        for (name, value) in edit.types {
            let info = value_info(&name, &value);
            if let Some(o) = graph.output.iter_mut().find(|o| o.name() == name) {
                *o = info;
            } else if let Some(v) = graph.value_info.iter_mut().find(|v| v.name() == name) {
                *v = info;
            } else {
                graph.value_info.push(info);
            }
        }
    }

    pub fn mark_narrowed(&mut self, name: &str) {
        self.narrowed.insert(name.to_string());
    }

    /// `RemoveUnusedNodesPass` and the trailing empty inputs it trims: nodes nothing reads, back to
    /// front, then the initializers nothing reads.
    pub fn remove_unused(&mut self) -> bool {
        let graph = self.proto.graph.mut_or_insert_default();
        let outputs: HashSet<String> = graph.output.iter().map(|o| o.name().to_string()).collect();
        let mut used: HashSet<String> = outputs.clone();
        let mut keep = vec![false; graph.node.len()];
        for i in (0..graph.node.len()).rev() {
            let node = &graph.node[i];
            if node.output.iter().any(|o| !o.is_empty() && used.contains(o)) {
                keep[i] = true;
                used.extend(node.input.iter().filter(|s| !s.is_empty()).cloned());
                used.extend(subgraph_reads(node));
            }
        }
        let before = graph.node.len() + graph.initializer.len();
        let mut i = 0;
        graph.node.retain(|_| {
            i += 1;
            keep[i - 1]
        });
        for node in &mut graph.node {
            while node.input.last().is_some_and(String::is_empty) {
                node.input.pop();
            }
            trim_optional_outputs(node, &used);
        }
        let inputs: HashSet<String> = graph.input.iter().map(|o| o.name().to_string()).collect();
        graph.initializer.retain(|t| used.contains(t.name()) || inputs.contains(t.name()));
        before != graph.node.len() + graph.initializer.len()
    }

    /// `TopologicalSortPass`: a stable order where every value is produced before it is read.
    pub fn topological_sort(&mut self) -> anyhow::Result<()> {
        let graph = self.proto.graph.mut_or_insert_default();
        let mut available: HashSet<String> = graph.input.iter().map(|v| v.name().to_string()).collect();
        available.extend(graph.initializer.iter().map(|t| t.name().to_string()));
        available.insert(String::new());
        let mut pending: Vec<NodeProto> = std::mem::take(&mut graph.node);
        let mut sorted = Vec::with_capacity(pending.len());
        while !pending.is_empty() {
            let before = pending.len();
            let mut rest = Vec::new();
            for node in pending {
                let ready = node.input.iter().chain(subgraph_reads(&node).iter()).all(|i| available.contains(i));
                if ready {
                    available.extend(node.output.iter().cloned());
                    sorted.push(node);
                } else {
                    rest.push(node);
                }
            }
            if rest.len() == before {
                graph.node = sorted;
                graph.node.extend(rest);
                bail!("the graph has a cycle or reads a value nothing produces");
            }
            pending = rest;
        }
        graph.node = sorted;
        Ok(())
    }

    /// `LiftConstantsToInitializersPass(lift_all_constants=True, size_limit=0)`: every `Constant`
    /// node becomes an initializer named for its output.
    pub fn lift_constants(&mut self) -> anyhow::Result<()> {
        let dir = self.dir.clone();
        let graph = self.proto.graph.mut_or_insert_default();
        let outputs: HashSet<String> = graph.output.iter().map(|o| o.name().to_string()).collect();
        let mut lifted = Vec::new();
        let mut kept = Vec::with_capacity(graph.node.len());
        for node in std::mem::take(&mut graph.node) {
            let name = node.output.first().cloned().unwrap_or_default();
            if node.op_type() == "Constant"
                && node.domain().is_empty()
                && !outputs.contains(&name)
                && let Some(values) = constant_node_values(&node, &dir)
            {
                lifted.push(tensor::tensor(&name, values.dtype, &values.dims, values.raw));
                continue;
            }
            kept.push(node);
        }
        graph.node = kept;
        graph.initializer.extend(lifted);
        Ok(())
    }

    /// drops declarations of values nothing produces anymore, and of initializers.
    pub fn prune_value_info(&mut self) {
        let graph = self.proto.graph.mut_or_insert_default();
        let produced: HashSet<&String> = graph.node.iter().flat_map(|n| n.output.iter()).collect();
        let produced: HashSet<String> = produced.into_iter().cloned().collect();
        graph.value_info.retain(|v| produced.contains(v.name()));
    }

    /// writes the graph. with `sidecar`, every external or sizeable weight goes into that file beside
    /// it, aligned, otherwise external weights keep pointing where they did, which must then be the
    /// same folder.
    /// the whole graph in one file, every external weight read in and narrowed where it was marked so.
    /// false, and nothing written, when it would outgrow the 2 GiB a protobuf can hold.
    pub fn save_inline(&mut self, path: &Path) -> anyhow::Result<bool> {
        const LIMIT: u64 = 1 << 30 | 1 << 29;
        let narrowed = &self.narrowed;
        let size: u64 = self
            .graph()
            .initializer
            .iter()
            .map(|t| match tensor::external(t) {
                Some(found) => {
                    let length = found.length.unwrap_or(0);
                    if narrowed.contains(t.name()) { length / 2 } else { length }
                }
                None => t.raw_data.as_ref().map_or(0, |r| r.len() as u64),
            })
            .sum();
        if size > LIMIT {
            return Ok(false);
        }
        let source = self.dir.clone();
        let narrowed = std::mem::take(&mut self.narrowed);
        for t in &mut self.proto.graph.mut_or_insert_default().initializer {
            if tensor::external(t).is_none() {
                continue;
            }
            let mut raw = tensor::bytes(t, &source)?;
            if narrowed.contains(t.name()) {
                raw = tensor::narrow_bytes(&raw);
            }
            let dtype = t.data_type();
            tensor::set_raw(t, dtype, raw);
        }
        self.save(path, None)?;
        Ok(true)
    }

    pub fn save(&mut self, path: &Path, sidecar: Option<&str>) -> anyhow::Result<()> {
        let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let source = self.dir.clone();
        let narrowed = std::mem::take(&mut self.narrowed);
        let graph = self.proto.graph.mut_or_insert_default();
        match sidecar {
            Some(name) => {
                let data = dir.join(name);
                let partial = data.with_extension("partial");
                let mut out = BufWriter::new(File::create(&partial)?);
                let mut cursor = 0u64;
                for t in &mut graph.initializer {
                    let external = tensor::external(t).is_some();
                    let inline = t.raw_data.as_ref().map_or(0, Vec::len);
                    if !external && inline <= 1024 {
                        continue;
                    }
                    let mut raw = tensor::bytes(t, &source)?;
                    if narrowed.contains(t.name()) {
                        raw = tensor::narrow_bytes(&raw);
                    }
                    let alignment = if raw.len() > 1 << 20 { 4096 } else { 64 };
                    let pad = (alignment - cursor % alignment) % alignment;
                    out.write_all(&vec![0u8; pad as usize])?;
                    cursor += pad;
                    out.write_all(&raw)?;
                    tensor::set_external(t, name, cursor, raw.len() as u64);
                    cursor += raw.len() as u64;
                }
                out.flush()?;
                drop(out);
                std::fs::rename(&partial, &data)?;
            }
            None => {
                if !narrowed.is_empty() {
                    bail!("narrowed weights need a sidecar to be written to");
                }
                if graph.initializer.iter().any(|t| tensor::external(t).is_some()) && dir != source {
                    bail!("external weights only resolve from {}", source.display());
                }
            }
        }
        let bytes = self.proto.write_to_bytes().map_err(|e| anyhow!("encoding the model: {e}"))?;
        let partial = path.with_extension("partial");
        std::fs::write(&partial, bytes)?;
        std::fs::rename(&partial, path)?;
        self.dir = dir;
        Ok(())
    }
}

/// a `Constant` node's value, whichever attribute holds it.
pub fn constant_node_values(node: &NodeProto, dir: &Path) -> Option<Values> {
    let a = node.attribute.first()?;
    match a.name() {
        "value" => {
            let t = a.t.as_ref()?;
            Some(Values { dtype: t.data_type(), dims: t.dims.clone(), raw: tensor::bytes(t, dir).ok()? })
        }
        "value_float" => Some(Values { dtype: tensor::FLOAT, dims: vec![], raw: a.f().to_le_bytes().to_vec() }),
        "value_floats" => Some(Values {
            dtype: tensor::FLOAT,
            dims: vec![a.floats.len() as i64],
            raw: a.floats.iter().flat_map(|v| v.to_le_bytes()).collect(),
        }),
        "value_int" => Some(Values { dtype: tensor::INT64, dims: vec![], raw: a.i().to_le_bytes().to_vec() }),
        "value_ints" => Some(Values {
            dtype: tensor::INT64,
            dims: vec![a.ints.len() as i64],
            raw: a.ints.iter().flat_map(|v| v.to_le_bytes()).collect(),
        }),
        _ => None,
    }
}

/// the outer values a node's subgraphs read, which keep their producers alive.
fn subgraph_reads(node: &NodeProto) -> Vec<String> {
    let mut reads = Vec::new();
    for a in &node.attribute {
        for g in a.g.as_ref().into_iter().chain(&a.graphs) {
            for n in &g.node {
                reads.extend(n.input.iter().cloned());
                reads.extend(subgraph_reads(n));
            }
        }
    }
    reads
}

/// `_remove_unused_optional_outputs` for the ops these graphs have that declare optional outputs.
fn trim_optional_outputs(node: &mut NodeProto, used: &HashSet<String>) {
    if !node.domain().is_empty() {
        return;
    }
    let optional: &[usize] = match node.op_type() {
        "LayerNormalization" => &[1, 2],
        "MaxPool" | "Dropout" => &[1],
        "BatchNormalization" => {
            let unused = |i: usize| node.output.get(i).is_none_or(|o| o.is_empty() || !used.contains(o));
            if unused(1) && unused(2) && node.output.len() > 1 {
                node.output.truncate(1);
                node.attribute.retain(|a| a.name() != "training_mode");
            }
            return;
        }
        _ => return,
    };
    for &i in optional {
        if let Some(o) = node.output.get_mut(i)
            && !used.contains(o.as_str())
        {
            o.clear();
        }
    }
    while node.output.len() > 1 && node.output.last().is_some_and(String::is_empty) {
        node.output.pop();
    }
}
