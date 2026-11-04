// `OrtSession`: onnx runtime loaded at run time, the execution providers in immich's order with its
// options, and one graph per input shape the model feeds, each behind its own lock, tensorrt rtx's
// all behind one. the cpu takes
// any shape in one graph, the other providers get a graph pinned to each shape.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

use anyhow::{Context, anyhow};
use ort::{
    environment::Environment,
    ep::{self, ExecutionProvider},
    session::Session as OrtInner,
    value::{DynValue, Tensor, TensorElementType, ValueType},
};

use super::Settings;

static RUNTIME: OnceLock<Result<(), String>> = OnceLock::new();

/// loads `libonnxruntime` once for the whole process, and the tensorrt rtx plugin when it is there.
pub fn init(settings: &Settings) -> anyhow::Result<()> {
    RUNTIME
        .get_or_init(|| {
            ort::init_from(&settings.onnxruntime)
                .map_err(|e| format!("could not load onnx runtime from {}: {e}", settings.onnxruntime))
                .map(|builder| {
                    builder.with_name("imora-ml").commit();
                    register_tensorrt_rtx(settings);
                })
        })
        .clone()
        .map_err(|e| anyhow!(e))
}

/// the tensorrt rtx plugin's provider name.
const TENSORRT_RTX: &str = "nv_tensorrt_rtx";
/// tensorrt rtx records cuda graphs in global capture mode, which fails any other thread's synchronizing
/// call, and as its context memory can move between runs, any run may record: so its graphs build and
/// run one at a time.
static TENSORRT_RTX_LOCK: Mutex<()> = Mutex::new(());
static TENSORRT_RTX_LIBRARY: OnceLock<Option<ort::ep::ExecutionProviderLibrary>> = OnceLock::new();

/// `register_execution_provider_library` for the `onnxruntime-ep-nv-tensorrt-rtx` plugin, found at
/// `IMORA_TENSORRT_RTX_PATH`, next to onnx runtime, or where its wheel installs beside onnx runtime's.
fn register_tensorrt_rtx(settings: &Settings) {
    TENSORRT_RTX_LIBRARY.get_or_init(|| {
        let name = "libonnxruntime_providers_nv_tensorrt_rtx.so";
        let dir = Path::new(&settings.onnxruntime).parent().map(Path::to_path_buf).unwrap_or_default();
        let path = std::env::var("IMORA_TENSORRT_RTX_PATH").map(PathBuf::from).ok().or_else(|| {
            let wheel =
                dir.parent().and_then(Path::parent).map(|site| site.join("onnxruntime_ep_nv_tensorrt_rtx").join(name));
            [Some(dir.join(name)), Some(dir.join("onnxruntime_ep_nv_tensorrt_rtx").join(name)), wheel]
                .into_iter()
                .flatten()
                .find(|p| p.is_file())
        })?;
        // the plugin links tensorrt rtx by soname, the wheel ships it beside without the links.
        for base in ["libtensorrt_rtx.so", "libtensorrt_onnxparser_rtx.so"] {
            let found = std::fs::read_dir(path.parent()?)
                .ok()?
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(base)))
                .max_by_key(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))?;
            let library = unsafe { libloading::os::unix::Library::open(Some(&found), libc_global()) };
            match library {
                Ok(library) => std::mem::forget(library),
                Err(error) => {
                    tracing::info!("TensorRT-RTX is unavailable: {error}");
                    return None;
                }
            }
        }
        let library = Environment::current().and_then(|env| env.register_ep_library(TENSORRT_RTX, &path));
        match library {
            Ok(library) => Some(library),
            Err(error) => {
                tracing::info!("TensorRT-RTX is unavailable: {error}");
                None
            }
        }
    });
}

fn libc_global() -> i32 {
    libloading::os::unix::RTLD_NOW | libloading::os::unix::RTLD_GLOBAL
}

/// the tensorrt rtx devices the plugin offers, it lists only the gpus it supports.
fn tensorrt_rtx_devices(device_id: u32) -> Vec<ort::device::Device<'static>> {
    let Some(Some(_)) = TENSORRT_RTX_LIBRARY.get() else { return Vec::new() };
    let Ok(env) = Environment::current() else { return Vec::new() };
    // the environment lives for the whole process.
    let env: &'static Arc<Environment> = Box::leak(Box::new(env));
    let devices = env.devices().filter(|d| d.ep().is_ok_and(|ep| ep == TENSORRT_RTX));
    devices.skip(device_id as usize).take(1).collect()
}

/// `SUPPORTED_PROVIDERS` that this onnx runtime has, in immich's order of preference.
pub fn providers(settings: &Settings) -> Vec<&'static str> {
    let mut found = Vec::new();
    if !tensorrt_rtx_devices(settings.device_id.parse().unwrap_or(0)).is_empty() {
        found.push(TENSORRT_RTX);
    }
    // cuda syncs the legacy stream on each run, which a tensorrt rtx recording fails.
    if !found.contains(&TENSORRT_RTX) && ep::CUDA::default().is_available().unwrap_or(false) {
        found.push("CUDAExecutionProvider");
    }
    if ep::MIGraphX::default().is_available().unwrap_or(false) {
        found.push("MIGraphXExecutionProvider");
    }
    if ep::OpenVINO::default().is_available().unwrap_or(false) {
        found.push("OpenVINOExecutionProvider");
    }
    if ep::CoreML::default().is_available().unwrap_or(false) {
        found.push("CoreMLExecutionProvider");
    }
    found.push("CPUExecutionProvider");
    // `IMORA_ML_PROVIDERS`, a comma separated list, keeps only those: the cpu alone for benchmarks,
    // or to leave out an accelerator that misbehaves on a machine.
    if let Ok(only) = std::env::var("IMORA_ML_PROVIDERS") {
        found.retain(|p| only.split(',').any(|o| o.trim() == *p));
    }
    found
}

/// `get_available_openvino_device_ids`, through openvino's c api next to onnx runtime.
fn openvino_devices(settings: &Settings) -> Vec<String> {
    type Create = unsafe extern "C" fn(*mut *mut std::ffi::c_void) -> i32;
    type Devices = unsafe extern "C" fn(*const std::ffi::c_void, *mut OvDevices) -> i32;
    type FreeDevices = unsafe extern "C" fn(*mut OvDevices);
    type Free = unsafe extern "C" fn(*mut std::ffi::c_void);
    #[repr(C)]
    struct OvDevices {
        devices: *mut *mut std::ffi::c_char,
        size: usize,
    }
    let dir = Path::new(&settings.onnxruntime).parent().map(Path::to_path_buf).unwrap_or_default();
    let names = ["libopenvino_c.so", "libopenvino_c.dylib"];
    for name in names {
        let path = dir.join(name);
        let Ok(library) = (unsafe { libloading::Library::new(&path) }) else {
            continue;
        };
        unsafe {
            let (Ok(create), Ok(devices), Ok(free_devices), Ok(free)) = (
                library.get::<Create>(b"ov_core_create"),
                library.get::<Devices>(b"ov_core_get_available_devices"),
                library.get::<FreeDevices>(b"ov_available_devices_free"),
                library.get::<Free>(b"ov_core_free"),
            ) else {
                continue;
            };
            let mut core = std::ptr::null_mut();
            if create(&mut core) != 0 || core.is_null() {
                continue;
            }
            let mut list = OvDevices { devices: std::ptr::null_mut(), size: 0 };
            let mut out = Vec::new();
            if devices(core, &mut list) == 0 {
                for i in 0..list.size {
                    let name = std::ffi::CStr::from_ptr(*list.devices.add(i));
                    out.push(name.to_string_lossy().into_owned());
                }
                free_devices(&mut list);
            }
            free(core);
            return out;
        }
    }
    Vec::new()
}

/// the openvino device, a gpu when there is one.
/// the precision openvino is asked for: the gpu would otherwise run an fp32 graph at fp16.
fn openvino_precision(settings: &Settings, half: bool) -> Option<&str> {
    settings.openvino_precision.as_deref().or(if half { None } else { Some("FP32") })
}

fn openvino_device(settings: &Settings) -> String {
    static DEVICE: OnceLock<String> = OnceLock::new();
    DEVICE
        .get_or_init(|| {
            let gpu = openvino_devices(settings).iter().any(|d| d.starts_with("GPU"));
            if gpu { format!("GPU.{}", settings.device_id) } else { "CPU".into() }
        })
        .clone()
}

/// `Shape`: the batch, and the height and width when a model pins them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shape {
    pub batch: usize,
    pub height: Option<usize>,
    pub width: Option<usize>,
}

impl Shape {
    pub const fn batch(batch: usize) -> Self {
        Self { batch, height: None, width: None }
    }

    /// `pins`: the sizes set, by name, in field order.
    fn pins(&self) -> Vec<(&'static str, usize)> {
        let mut pins = vec![("batch", self.batch)];
        pins.extend(self.height.map(|h| ("height", h)));
        pins.extend(self.width.map(|w| ("width", w)));
        pins
    }

    /// `_label`, the folder a compiled graph for this shape goes in.
    fn label(&self) -> String {
        self.pins().iter().map(|(name, size)| format!("{name}{size}")).collect::<Vec<_>>().join("_")
    }
}

/// `ShapePolicy`: the shapes a model feeds, which pick what the providers may pin.
#[derive(Clone, Debug)]
pub struct Policy {
    pub dims: Vec<Shape>,
    /// coreml on the neural engine and the cpu, without the gpu: depth on all three holds over
    /// 4 GB per canvas, on the neural engine 2.7 GB at the same speed and output.
    pub neural_engine: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self { dims: vec![Shape::batch(1)], neural_engine: false }
    }
}

impl Policy {
    /// `pinned`: one row, with a height or width only when every shape agrees on it.
    fn pinned(&self) -> Shape {
        let first = self.dims[0];
        let same = |get: fn(&Shape) -> Option<usize>| {
            let value = get(&first);
            self.dims.iter().all(|shape| get(shape) == value).then_some(value).flatten()
        };
        Shape { batch: 1, height: same(|s| s.height), width: same(|s| s.width) }
    }
}

/// `batches`: one, and the maximum when it is more.
pub fn batches(maximum: usize) -> Vec<usize> {
    if maximum > 1 { vec![1, maximum] } else { vec![1] }
}

/// `runs`: the batch sizes covering `total`, the largest that fits each time.
pub fn runs(mut total: usize, batches: &[usize]) -> Vec<usize> {
    let mut runs = Vec::new();
    while total > 0 {
        let size = batches.iter().copied().filter(|size| *size <= total).max().unwrap_or(1);
        runs.push(size);
        total -= size;
    }
    runs
}

/// `_overrides`: each pinned size under every name an exporter gives a free dimension.
fn overrides(policy: &Policy, shape: &Shape) -> Vec<(String, usize)> {
    let order: Vec<&str> = policy.dims[0].pins().iter().map(|(name, _)| *name).collect();
    let mut named = Vec::new();
    for (name, size) in shape.pins() {
        let position = order.iter().position(|n| *n == name).unwrap_or(0);
        named.push((name.to_string(), size));
        named.push((format!("DynamicDimension.{position}"), size));
        named.push((if position == 0 { "None" } else { "?" }.to_string(), size));
    }
    named
}

/// an input tensor.
pub enum Input {
    F32(Vec<usize>, Vec<f32>),
    I32(Vec<usize>, Vec<i32>),
    U8(Vec<usize>, Vec<u8>),
}

/// an output tensor as floats, with its shape. integer outputs are converted.
#[derive(Clone, Debug)]
pub struct Output {
    pub shape: Vec<usize>,
    pub data: Vec<f32>,
    /// integer outputs keep their exact values here.
    pub ints: Option<Vec<i64>>,
}

/// `OrtGraph`: one onnx runtime session for one shape.
pub struct Graph {
    inner: Mutex<OrtInner>,
    pub input_names: Vec<String>,
    /// declared input shapes, `-1` for symbolic dimensions.
    pub input_shapes: Vec<Vec<i64>>,
    input_symbols: Vec<Vec<String>>,
    input_types: Vec<Option<TensorElementType>>,
    /// whether the graph scales and shifts the image itself, so it is handed raw pixels.
    pub normalizes_input: bool,
    /// coreml's rewrite moves the layout change out of the graph, so the image is fed channels first.
    channels_first: bool,
    /// whether it runs behind [`TENSORRT_RTX_LOCK`].
    serialized: bool,
}

impl Graph {
    /// with `save`, onnx runtime also writes the model prepacked there, for [`crate::prepare`].
    fn open(path: &Path, spec: &Spec, settings: &Settings, save: Option<&Path>) -> anyhow::Result<Self> {
        let first = spec.providers[0];
        let device_id: u32 = settings.device_id.parse().unwrap_or(0);
        let mut builder = OrtInner::builder()?;
        if first == TENSORRT_RTX {
            let cache = spec.directory.join(TENSORRT_RTX);
            std::fs::create_dir_all(&cache)?;
            let options = [
                (format!("{TENSORRT_RTX}.device_id"), device_id.to_string()),
                (format!("{TENSORRT_RTX}.nv_runtime_cache_path"), cache.to_string_lossy().into_owned()),
            ];
            builder =
                builder.with_devices(tensorrt_rtx_devices(device_id), Some(&options)).map_err(|e| anyhow!("{e}"))?;
        }
        let mut dispatch = Vec::new();
        for provider in &spec.providers {
            match *provider {
                "CUDAExecutionProvider" => dispatch.push(
                    ep::CUDA::default()
                        .with_device_id(device_id as i32)
                        .with_arena_extend_strategy(ep::ArenaExtendStrategy::SameAsRequested)
                        .build(),
                ),
                "MIGraphXExecutionProvider" => {
                    dispatch.push(ep::MIGraphX::default().with_device_id(device_id as i32).build())
                }
                "OpenVINOExecutionProvider" => {
                    let device = openvino_device(settings);
                    let cache = spec.directory.join("openvino").join(device.to_ascii_lowercase());
                    let mut openvino =
                        ep::OpenVINO::default().with_device_type(&device).with_cache_dir(cache.to_string_lossy());
                    if let Some(precision) = openvino_precision(settings, spec.half) {
                        openvino = openvino.with_precision(precision);
                    }
                    dispatch.push(openvino.build());
                }
                // mlprogram covers the transformer ops neuralnetwork leaves to the cpu. each shape has its own
                // folder, so its compiled model is kept there without sharing a cache key. onnx runtime
                // 1.24's coreml reads external weights from `<model.onnx>/model.data`, so a graph with a
                // sidecar stays on the cpu.
                "CoreMLExecutionProvider" if !path.with_file_name("model.data").exists() => {
                    let cache = spec.directory.join("coreml");
                    std::fs::create_dir_all(&cache)?;
                    dispatch.push(
                        ep::CoreML::default()
                            .with_model_format(ep::coreml::ModelFormat::MLProgram)
                            .with_compute_units(if spec.neural_engine {
                                ep::coreml::ComputeUnits::CPUAndNeuralEngine
                            } else {
                                ep::coreml::ComputeUnits::All
                            })
                            .with_model_cache_dir(cache.to_string_lossy())
                            .build(),
                    )
                }
                "CPUExecutionProvider" => {
                    dispatch.push(ep::CPU::default().with_arena_allocator(settings.model_arena).build())
                }
                _ => {}
            }
        }
        builder = builder.with_execution_providers(dispatch).map_err(|e| anyhow!("{e}"))?;
        // some cpus slow down many times over on subnormal operands, and onnx runtime clears the flush
        // in its threads otherwise.
        builder = builder.with_flush_to_zero().map_err(|e| anyhow!("{e}"))?;
        if !spec.disabled_optimizers.is_empty() {
            builder =
                builder.with_disabled_optimizers(spec.disabled_optimizers.join(",")).map_err(|e| anyhow!("{e}"))?;
        }
        let cpu = first == "CPUExecutionProvider";
        let inter = if settings.model_inter_op_threads > 0 {
            Some(settings.model_inter_op_threads)
        } else if cpu {
            Some(1)
        } else {
            None
        };
        if let Some(threads) = inter {
            builder = builder.with_inter_threads(threads).map_err(|e| anyhow!("{e}"))?;
            if threads > 1 {
                builder = builder.with_parallel_execution(true).map_err(|e| anyhow!("{e}"))?;
            }
        }
        let intra = if settings.model_intra_op_threads > 0 {
            Some(settings.model_intra_op_threads)
        } else if cpu {
            Some(spec.threads)
        } else {
            // onnx runtime's default pins one thread per cpu it counts on the host, which fails with einval
            // in a container limited to some of them. the same count as an explicit number leaves them unpinned.
            std::thread::available_parallelism().ok().map(|n| n.get())
        };
        if let Some(threads) = intra {
            builder = builder.with_intra_threads(threads).map_err(|e| anyhow!("{e}"))?;
        }
        for (name, size) in &spec.overrides {
            builder = builder.with_dimension_override(name, *size as i64).map_err(|e| anyhow!("{e}"))?;
        }
        if let Some(save) = save {
            builder = builder.with_optimized_model_path(save).map_err(|e| anyhow!("{e}"))?;
            for (key, value) in crate::prepare::SAVE_ENTRIES {
                builder = builder.with_config_entry(key, value).map_err(|e| anyhow!("{e}"))?;
            }
        }
        let serialized = first == TENSORRT_RTX;
        let inner = {
            let _global = serialized.then(|| TENSORRT_RTX_LOCK.lock().unwrap_or_else(|e| e.into_inner()));
            builder.commit_from_file(path).with_context(|| format!("loading {}", path.display()))?
        };
        let input_names = inner.inputs().iter().map(|i| i.name().to_string()).collect();
        let input_shapes: Vec<Vec<i64>> = inner
            .inputs()
            .iter()
            .map(|i| i.dtype().tensor_shape().map(|s| s.iter().copied().collect()).unwrap_or_default())
            .collect();
        let input_symbols = inner
            .inputs()
            .iter()
            .map(|i| match i.dtype() {
                ValueType::Tensor { dimension_symbols, .. } => dimension_symbols.iter().cloned().collect(),
                _ => Vec::new(),
            })
            .collect();
        let input_types: Vec<_> = inner.inputs().iter().map(|i| i.dtype().tensor_type()).collect();
        let normalizes_input = input_types.first() == Some(&Some(TensorElementType::Uint8));
        let channels_first: bool = normalizes_input && input_shapes.first().is_some_and(|s| s.len() == 4 && s[1] == 3);
        Ok(Self {
            inner: Mutex::new(inner),
            input_names,
            input_shapes,
            input_symbols,
            input_types,
            normalizes_input,
            channels_first,
            serialized,
        })
    }

    /// a model metadata entry, the ocr charset lives there.
    pub fn metadata(&self, key: &str) -> Option<String> {
        let inner = self.inner.lock().ok()?;
        inner.metadata().ok()?.custom(key)
    }

    /// `session.run(None, feed)`, every output in order.
    pub fn run(&self, feed: Vec<(String, Input)>) -> anyhow::Result<Vec<Output>> {
        let mut values: Vec<(String, DynValue)> = Vec::with_capacity(feed.len());
        for (name, input) in feed {
            let value = match input {
                Input::F32(shape, data) => Tensor::from_array((shape, data))?.into_dyn(),
                Input::I32(shape, data) => Tensor::from_array((shape, data))?.into_dyn(),
                Input::U8(shape, data) if self.channels_first && shape.len() == 4 => {
                    let (b, h, w, c) = (shape[0], shape[1], shape[2], shape[3]);
                    let mut planar = vec![0u8; data.len()];
                    for n in 0..b {
                        for (i, pixel) in data[n * h * w * c..(n + 1) * h * w * c].chunks_exact(c).enumerate() {
                            for (channel, v) in pixel.iter().enumerate() {
                                planar[(n * c + channel) * h * w + i] = *v;
                            }
                        }
                    }
                    Tensor::from_array((vec![b, c, h, w], planar))?.into_dyn()
                }
                Input::U8(shape, data) => Tensor::from_array((shape, data))?.into_dyn(),
            };
            values.push((name, value));
        }
        let _global = self.serialized.then(|| TENSORRT_RTX_LOCK.lock().unwrap_or_else(|e| e.into_inner()));
        let mut inner = self.inner.lock().map_err(|_| anyhow!("session lock poisoned"))?;
        let outputs = inner.run(values)?;
        let mut out = Vec::with_capacity(outputs.len());
        for (_, value) in outputs.iter() {
            let ty = match value.dtype() {
                ValueType::Tensor { ty, .. } => *ty,
                _ => return Err(anyhow!("non tensor output")),
            };
            let output = match ty {
                TensorElementType::Float32 => {
                    let (shape, data) = value.try_extract_tensor::<f32>()?;
                    Output { shape: shape.iter().map(|d| *d as usize).collect(), data: data.to_vec(), ints: None }
                }
                // an fp16 graph hands its outputs back in fp16, widened here exactly.
                TensorElementType::Float16 => {
                    let (shape, data) = value.try_extract_tensor::<half::f16>()?;
                    let mut wide = vec![0f32; data.len()];
                    half::slice::HalfFloatSliceExt::convert_to_f32_slice(data, &mut wide);
                    Output { shape: shape.iter().map(|d| *d as usize).collect(), data: wide, ints: None }
                }
                TensorElementType::Int64 => {
                    let (shape, data) = value.try_extract_tensor::<i64>()?;
                    Output {
                        shape: shape.iter().map(|d| *d as usize).collect(),
                        data: data.iter().map(|v| *v as f32).collect(),
                        ints: Some(data.to_vec()),
                    }
                }
                TensorElementType::Int32 => {
                    let (shape, data) = value.try_extract_tensor::<i32>()?;
                    Output {
                        shape: shape.iter().map(|d| *d as usize).collect(),
                        data: data.iter().map(|v| *v as f32).collect(),
                        ints: Some(data.iter().map(|v| *v as i64).collect()),
                    }
                }
                other => return Err(anyhow!("unsupported output type {other:?}")),
            };
            out.push(output);
        }
        Ok(out)
    }

    /// zeros of every input's shape, a free dimension at the size it is pinned to or one.
    fn zeros(&self, sizes: &HashMap<String, usize>) -> Vec<(String, Input)> {
        self.input_names
            .iter()
            .zip(&self.input_shapes)
            .zip(&self.input_symbols)
            .zip(&self.input_types)
            .map(|(((name, shape), symbols), ty)| {
                let dims: Vec<usize> = shape
                    .iter()
                    .zip(symbols)
                    .map(|(d, symbol)| if *d > 0 { *d as usize } else { sizes.get(symbol).copied().unwrap_or(1) })
                    .collect();
                let count = dims.iter().product();
                let input = match ty {
                    Some(TensorElementType::Uint8) => Input::U8(dims, vec![0; count]),
                    Some(TensorElementType::Int32) => Input::I32(dims, vec![0; count]),
                    _ => Input::F32(dims, vec![0.0; count]),
                };
                (name.clone(), input)
            })
            .collect()
    }
}

/// `GraphSpec`: what a graph is built for.
struct Spec {
    providers: Vec<&'static str>,
    overrides: Vec<(String, usize)>,
    disabled_optimizers: Vec<&'static str>,
    threads: usize,
    /// where providers keep what they compile for this shape.
    directory: PathBuf,
    /// whether the graph was narrowed to fp16, which openvino then runs at its own precision.
    half: bool,
    neural_engine: bool,
}

/// `_disabled_optimizers_default`.
fn disabled_optimizers(providers: &[&str]) -> Vec<&'static str> {
    let mut disabled = Vec::new();
    if cfg!(target_arch = "aarch64") {
        disabled.push("ConvAddActivationFusion");
    }
    // the gemm it makes runs slower than the pair it replaces there, and on cuda it also keeps BiasGelu
    // from fusing.
    if providers.iter().any(|p| matches!(*p, "CoreMLExecutionProvider" | "CUDAExecutionProvider")) {
        disabled.push("MatMulAddFusion");
    }
    disabled
}

/// `DYNAMIC_PROVIDERS`: the one provider that handles a free dimension well, the rest get a graph per
/// shape.
fn is_dynamic(provider: &str) -> bool {
    provider == "CPUExecutionProvider"
}

/// `OrtSession`: the graphs of one model file.
pub struct Session {
    path: PathBuf,
    /// the graph opened, the v2 export prepared for the first provider or the file itself.
    source: PathBuf,
    half: bool,
    settings: Settings,
    policy: Policy,
    threads: usize,
    pub providers: Vec<&'static str>,
    dynamic: bool,
    free: bool,
    /// the shapes requests snap onto, where a dimension a shape leaves out takes any size.
    pub shapes: Vec<Shape>,
    /// the batch sizes there are graphs for, largest first.
    pub batches: Vec<usize>,
    graphs: Mutex<HashMap<Shape, Arc<Graph>>>,
    building: Mutex<HashMap<Shape, Arc<Mutex<()>>>>,
}

impl Session {
    /// `OrtSession(model_path, policy, threads=threads)` with immich's default providers and options.
    pub fn open(path: &Path, policy: Policy, threads: usize, settings: &Settings) -> anyhow::Result<Self> {
        Self::build(path, policy, threads, settings, false, providers(settings))
    }

    /// a model of gallery's own with the shapes it feeds, run as it is: gallery prepares only immich's
    /// exports for a provider, so these stay fp32 and unrewritten, pinned to each shape where that applies.
    pub fn open_as_is(path: &Path, policy: Policy, settings: &Settings) -> anyhow::Result<Self> {
        Self::build(path, policy, 2, settings, true, providers(settings))
    }

    /// `open_as_is` on the cpu alone, whatever accelerators there are, over every core: the two
    /// threads of the other models would leave the rest idle.
    pub fn open_as_is_on_cpu(path: &Path, policy: Policy, settings: &Settings) -> anyhow::Result<Self> {
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
        Self::build(path, policy, threads, settings, true, vec!["CPUExecutionProvider"])
    }

    fn build(
        path: &Path,
        policy: Policy,
        threads: usize,
        settings: &Settings,
        as_is: bool,
        providers: Vec<&'static str>,
    ) -> anyhow::Result<Self> {
        init(settings)?;
        // no shapes at all is the fork's pet models, one graph that takes any shape on every provider.
        let free = policy.dims.is_empty();
        let as_is = as_is || free;
        let policy = if free { Policy::default() } else { policy };
        let dynamic = free || is_dynamic(providers[0]);
        let shapes = if dynamic { vec![policy.pinned()] } else { policy.dims.clone() };
        // the v2 exports go fp16 everywhere but the cpu, then through the provider's rewrites.
        // gallery's own models are not immich's exports and run as they are.
        let half = !as_is && providers[0] != "CPUExecutionProvider";
        let source = if as_is {
            path.to_path_buf()
        } else {
            let label = providers[0].trim_end_matches("ExecutionProvider").to_ascii_lowercase();
            let directory = path.parent().unwrap_or(Path::new(".")).join("prepared").join(label).join("graph");
            crate::prepare::graph(path, &directory, providers[0], half)?
        };
        let mut batches: Vec<usize> = shapes.iter().map(|s| s.batch).collect();
        batches.sort_unstable_by(|a, b| b.cmp(a));
        batches.dedup();
        let session = Self {
            path: path.to_path_buf(),
            source,
            half,
            settings: settings.clone(),
            policy,
            threads,
            providers,
            dynamic,
            free,
            shapes,
            batches,
            graphs: Mutex::default(),
            building: Mutex::default(),
        };
        // the one graph there is, so nothing waits on a shape.
        if session.dynamic || session.policy.dims.len() == 1 {
            session.for_shape(session.policy.dims[0])?;
        }
        Ok(session)
    }

    /// the graph for a shape, built on first use.
    pub fn for_shape(&self, shape: Shape) -> anyhow::Result<Arc<Graph>> {
        // a batch gains nothing on the cpu, and a graph that knows it has one row optimizes further.
        let shape = if self.dynamic { self.shapes[0] } else { shape };
        if let Some(graph) = self.graphs.lock().map_err(|_| anyhow!("graph lock poisoned"))?.get(&shape) {
            return Ok(graph.clone());
        }
        if !self.dynamic && !self.policy.dims.contains(&shape) {
            return Err(anyhow!("Asked for {shape:?}, which is none of {:?}", self.policy.dims));
        }
        // requests arrive together for a graph none of them has.
        let lock = self.building.lock().map_err(|_| anyhow!("graph lock poisoned"))?.entry(shape).or_default().clone();
        let _guard = lock.lock().map_err(|_| anyhow!("graph lock poisoned"))?;
        if let Some(graph) = self.graphs.lock().map_err(|_| anyhow!("graph lock poisoned"))?.get(&shape) {
            return Ok(graph.clone());
        }
        tracing::debug!("Building a graph for {shape:?}");
        let spec = Spec {
            providers: self.providers.clone(),
            overrides: if self.free { Vec::new() } else { overrides(&self.policy, &shape) },
            disabled_optimizers: disabled_optimizers(&self.providers),
            threads: self.threads,
            directory: self.path.parent().unwrap_or(Path::new(".")).join(shape.label()),
            half: self.half,
            neural_engine: self.policy.neural_engine,
        };
        let path = self.prepared(&spec, &shape);
        let graph = Arc::new(Graph::open(&path, &spec, &self.settings, None)?);
        self.graphs.lock().map_err(|_| anyhow!("graph lock poisoned"))?.insert(shape, graph.clone());
        Ok(graph)
    }

    /// prepares the graph in a child process: on the cpu the model prepacked, whose path it returns,
    /// for the providers that cache what they compile the compiled graph. on failure the model is
    /// opened as it is.
    fn prepared(&self, spec: &Spec, shape: &Shape) -> PathBuf {
        let first = spec.providers[0];
        let prepack = first == "CPUExecutionProvider";
        if !prepack && !matches!(first, TENSORRT_RTX | "OpenVINOExecutionProvider") {
            return self.source.clone();
        }
        let directory = if prepack {
            let label = if self.free { "free".to_string() } else { shape.label() };
            self.path.parent().unwrap_or(Path::new(".")).join("prepared").join("cpu").join(label)
        } else {
            spec.directory.clone()
        };
        let mut facts =
            crate::prepare::facts(&self.source, &spec.providers, &spec.overrides, &spec.disabled_optimizers);
        facts["device_id"] = self.settings.device_id.clone().into();
        if self.half {
            facts["half"] = true.into();
        }
        if first == "OpenVINOExecutionProvider" {
            let precision = openvino_precision(&self.settings, self.half);
            facts["openvino"] =
                serde_json::json!({ "device": openvino_device(&self.settings), "precision": precision });
        }
        let child = serde_json::json!({
            "model": self.source,
            "half": self.half,
            "directory": directory,
            "providers": spec.providers,
            "overrides": spec.overrides,
            "threads": spec.threads,
            "facts": facts,
        });
        match crate::prepare::prepared(&self.source, &directory, &child, &facts) {
            Ok(()) if prepack => directory.join("model.onnx"),
            Ok(()) => self.source.clone(),
            Err(error) => {
                tracing::warn!("{error:#}, loading {} as it is", self.source.display());
                self.source.clone()
            }
        }
    }

    /// a model without shapes, `OrtSession(model_path)` as gallery's pet models open it.
    pub fn open_free(path: &Path, settings: &Settings) -> anyhow::Result<Self> {
        Self::open(path, Policy { dims: Vec::new(), neural_engine: false }, 2, settings)
    }

    pub fn has_openvino(&self) -> bool {
        self.providers.contains(&"OpenVINOExecutionProvider") || self.providers.contains(&"MIGraphXExecutionProvider")
    }

    /// the first graph, which holds what every graph of the file shares, its metadata.
    pub fn first(&self) -> anyhow::Result<Arc<Graph>> {
        self.for_shape(self.policy.dims[0])
    }

    /// `warm`: opens a graph for every shape and runs it once before opening the next.
    pub fn warm(&self) -> anyhow::Result<()> {
        let shapes = if self.dynamic { self.policy.dims[..1].to_vec() } else { self.policy.dims.clone() };
        for shape in shapes {
            let graph = self.for_shape(shape)?;
            let sizes: HashMap<String, usize> = overrides(&self.policy, &shape).into_iter().collect();
            graph.run(graph.zeros(&sizes))?;
        }
        Ok(())
    }
}

/// `imora-ml prepare <spec>`: the child that prepares a graph, see [`crate::prepare`].
pub fn prepare_child(spec: &str) -> anyhow::Result<()> {
    let spec: serde_json::Value = serde_json::from_str(spec)?;
    if spec["kind"] == "graph" {
        return crate::prepare::graph_child(&spec);
    }
    let settings = Settings::from_env();
    init(&settings)?;
    let text = |value: &serde_json::Value| value.as_str().map(PathBuf::from).ok_or_else(|| anyhow!("bad spec"));
    let (model, directory) = (text(&spec["model"])?, text(&spec["directory"])?);
    let overrides = spec["overrides"]
        .as_array()
        .map(|list| {
            list.iter().filter_map(|pair| Some((pair[0].as_str()?.to_string(), pair[1].as_u64()? as usize))).collect()
        })
        .unwrap_or_default();
    // the names as the service knows them, unknown ones left out.
    let known = providers(&settings);
    let wanted: Vec<&'static str> = spec["providers"]
        .as_array()
        .map(|list| list.iter().filter_map(|p| known.iter().find(|k| p.as_str() == Some(**k)).copied()).collect())
        .unwrap_or_default();
    if wanted.is_empty() {
        return Err(anyhow!("no provider to prepare for"));
    }
    let prepack = wanted[0] == "CPUExecutionProvider";
    let graph_spec = Spec {
        disabled_optimizers: disabled_optimizers(&wanted),
        providers: wanted,
        overrides,
        threads: spec["threads"].as_u64().unwrap_or(2) as usize,
        directory: directory.clone(),
        half: spec["half"].as_bool().unwrap_or(false),
        neural_engine: false,
    };
    crate::prepare::prepare(&directory, &spec["facts"], prepack, |save| {
        Graph::open(&model, &graph_spec, &settings, save).map(drop)
    })
}
