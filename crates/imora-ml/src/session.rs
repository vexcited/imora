// `OrtSession`: onnx runtime loaded at run time, the execution providers in gallery's order with its
// options, and one lock per session.

use std::{
    path::Path,
    sync::{Mutex, OnceLock},
};

use anyhow::{Context, anyhow};
use ort::{
    ep::{self, ExecutionProvider},
    session::Session as OrtInner,
    value::{DynValue, Tensor, TensorElementType, ValueType},
};

use super::Settings;

static RUNTIME: OnceLock<Result<(), String>> = OnceLock::new();

/// loads `libonnxruntime` once for the whole process.
pub fn init(settings: &Settings) -> anyhow::Result<()> {
    RUNTIME
        .get_or_init(|| {
            ort::init_from(&settings.onnxruntime)
                .map_err(|e| format!("could not load onnx runtime from {}: {e}", settings.onnxruntime))
                .map(|builder| {
                    builder.with_name("imora-ml").commit();
                })
        })
        .clone()
        .map_err(|e| anyhow!(e))
}

/// `SUPPORTED_PROVIDERS` that this onnx runtime has, in gallery's order of preference.
pub fn providers() -> Vec<&'static str> {
    let mut found = Vec::new();
    if ep::CUDA::default().is_available().unwrap_or(false) {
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

/// an input tensor.
pub enum Input {
    F32(Vec<usize>, Vec<f32>),
    I32(Vec<usize>, Vec<i32>),
}

/// an output tensor as floats, with its shape. integer outputs are converted.
#[derive(Clone, Debug)]
pub struct Output {
    pub shape: Vec<usize>,
    pub data: Vec<f32>,
    /// integer outputs keep their exact values here.
    pub ints: Option<Vec<i64>>,
}

pub struct Session {
    inner: Mutex<OrtInner>,
    pub input_names: Vec<String>,
    /// declared input shapes, `-1` for symbolic dimensions.
    pub input_shapes: Vec<Vec<i64>>,
    pub providers: Vec<&'static str>,
}

impl Session {
    /// `OrtSession(model_path)` with gallery's default providers and options.
    pub fn open(path: &Path, settings: &Settings) -> anyhow::Result<Self> {
        init(settings)?;
        let providers = providers();
        let mut builder = OrtInner::builder()?;
        let mut dispatch = Vec::new();
        for provider in &providers {
            match *provider {
                "CUDAExecutionProvider" => {
                    dispatch.push(ep::CUDA::default().with_device_id(settings.device_id.parse().unwrap_or(0)).build())
                }
                "OpenVINOExecutionProvider" => {
                    let gpu = openvino_devices(settings).iter().any(|d| d.starts_with("GPU"));
                    let device = if gpu { format!("GPU.{}", settings.device_id) } else { "CPU".into() };
                    let cache = path.parent().unwrap_or(Path::new(".")).join("openvino");
                    dispatch.push(
                        ep::OpenVINO::default()
                            .with_device_type(device)
                            .with_precision(&settings.openvino_precision)
                            .with_cache_dir(cache.to_string_lossy())
                            .build(),
                    );
                }
                "CPUExecutionProvider" => {
                    dispatch.push(ep::CPU::default().with_arena_allocator(settings.model_arena).build())
                }
                _ => {}
            }
        }
        builder = builder.with_execution_providers(dispatch).map_err(|e| anyhow!("{e}"))?;
        let cpu_only = providers == ["CPUExecutionProvider"];
        let inter = if settings.model_inter_op_threads > 0 {
            Some(settings.model_inter_op_threads)
        } else if cpu_only {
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
        } else if cpu_only {
            Some(2)
        } else {
            // onnx runtime's default pins one thread per cpu it counts on the host, which fails with einval
            // in a container limited to some of them. the same count as an explicit number leaves them unpinned.
            std::thread::available_parallelism().ok().map(|n| n.get())
        };
        if let Some(threads) = intra {
            builder = builder.with_intra_threads(threads).map_err(|e| anyhow!("{e}"))?;
        }
        let inner = builder.commit_from_file(path).with_context(|| format!("loading {}", path.display()))?;
        let input_names = inner.inputs().iter().map(|i| i.name().to_string()).collect();
        let input_shapes = inner
            .inputs()
            .iter()
            .map(|i| i.dtype().tensor_shape().map(|s| s.iter().copied().collect()).unwrap_or_default())
            .collect();
        Ok(Self { inner: Mutex::new(inner), input_names, input_shapes, providers })
    }

    pub fn has_openvino(&self) -> bool {
        self.providers.contains(&"OpenVINOExecutionProvider") || self.providers.contains(&"MIGraphXExecutionProvider")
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
            };
            values.push((name, value));
        }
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
}
