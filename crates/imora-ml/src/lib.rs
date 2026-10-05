//! gallery's machine learning service (`immich_ml`), run by the `imora-ml` binary: the same
//! `/predict` api over clip, faces, ocr and pets, on the same onnx runtime and models.

pub mod constants;
pub mod contours;
pub mod cv;
mod download;
pub mod json;
mod models;
pub mod np;
pub mod pil;
mod prepare;
mod server;
mod session;

use std::path::PathBuf;

pub use server::{flush_denormals, serve};
pub use session::prepare_child;

/// `imora-ml debug <step> <image>`: a preprocessing step's bytes on stdout, compared with gallery's.
pub fn debug(args: &[String]) -> anyhow::Result<()> {
    use std::io::Write;
    let (Some(step), Some(file)) = (args.first(), args.get(1)) else {
        anyhow::bail!("usage: imora-ml debug <decode|clip|letterbox|pet> <image>");
    };
    let rgb = decode(&std::fs::read(file)?)?;
    let bytes: Vec<u8> = match step.as_str() {
        "decode" => rgb.data.clone(),
        "clip" => {
            let size = 224;
            let resized = if rgb.width < rgb.height {
                pil::resize(
                    &rgb,
                    size,
                    ((rgb.height as f64 / rgb.width as f64) * size as f64) as usize,
                    pil::Filter::Bicubic,
                )
            } else {
                pil::resize(
                    &rgb,
                    ((rgb.width as f64 / rgb.height as f64) * size as f64) as usize,
                    size,
                    pil::Filter::Bicubic,
                )
            };
            resized.data
        }
        "letterbox" => {
            let (h, w) = (rgb.height, rgb.width);
            let (nh, nw) = if h > w {
                (640, (640.0 * w as f64 / h as f64) as usize)
            } else {
                ((640.0 * h as f64 / w as f64) as usize, 640)
            };
            cv::resize(
                &cv::View { width: w, height: h, channels: 3, data: &rgb.data },
                nw,
                nh,
                cv::Interpolation::Linear,
            )
            .data
        }
        "pet" => {
            cv::resize(
                &cv::View { width: rgb.width, height: rgb.height, channels: 3, data: &rgb.data },
                384,
                384,
                cv::Interpolation::Linear,
            )
            .data
        }
        other => anyhow::bail!("unknown step {other}"),
    };
    std::io::stdout().write_all(&bytes)?;
    Ok(())
}

/// `ModelTask`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Task {
    FacialRecognition,
    PetDetection,
    Clip,
    Ocr,
}

impl Task {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "facial-recognition" => Task::FacialRecognition,
            "pet-detection" => Task::PetDetection,
            "clip" => Task::Clip,
            "ocr" => Task::Ocr,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Task::FacialRecognition => "facial-recognition",
            Task::PetDetection => "pet-detection",
            Task::Clip => "clip",
            Task::Ocr => "ocr",
        }
    }
}

/// `ModelType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Detection,
    Recognition,
    Textual,
    Visual,
}

impl Kind {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "detection" => Kind::Detection,
            "recognition" => Kind::Recognition,
            "textual" => Kind::Textual,
            "visual" => Kind::Visual,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Detection => "detection",
            Kind::Recognition => "recognition",
            Kind::Textual => "textual",
            Kind::Visual => "visual",
        }
    }
}

pub mod schemas {
    /// `ModelSource`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Source {
        Insightface,
        Mclip,
        Openclip,
        Paddle,
        PetRecognition,
        Rfdetr,
    }
}

/// `clean_name`: the last path part, `:` `\` `/` as `_` and dots dropped.
pub fn clean_name(name: &str) -> String {
    let last = name.rsplit('/').next().unwrap_or(name);
    last.chars().filter(|c| *c != '.').map(|c| if matches!(c, ':' | '\\' | '/') { '_' } else { c }).collect()
}

/// gallery's `Settings`, `MACHINE_LEARNING_*` variables with pydantic's parsing.
#[derive(Clone, Debug)]
pub struct Settings {
    pub cache_folder: PathBuf,
    pub model_ttl: u64,
    pub model_ttl_poll_s: u64,
    pub request_threads: usize,
    pub model_inter_op_threads: usize,
    pub model_intra_op_threads: usize,
    pub model_arena: bool,
    /// `MACHINE_LEARNING_OPENVINO_PRECISION`, imora's own. unset, an fp32 graph runs at fp32 and an fp16
    /// one at the device's own precision, like immich.
    pub openvino_precision: Option<String>,
    pub device_id: String,
    pub preload: Vec<(String, Kind, Task)>,
    pub max_batch_facial_recognition: usize,
    pub max_batch_ocr: usize,
    pub max_batch_pet_recognition: Option<usize>,
    /// `MACHINE_LEARNING_PRELOAD__OCR__MAX_RESOLUTION`, the resolution the preloaded detector is built for.
    pub preload_ocr_max_resolution: u32,
    /// `MACHINE_LEARNING_MODEL_ORGANIZATION`, the hugging face organization models come from.
    pub model_organization: String,
    /// `MACHINE_LEARNING_MODEL_REVISION`: `main` for the exports gallery runs, `v2` for the newer ones.
    pub model_revision: String,
    pub host: String,
    pub port: u16,
    /// imora's own: where `libonnxruntime` is, gallery's python package ships one.
    pub onnxruntime: String,
}

fn env(name: &str) -> Option<String> {
    // pydantic settings are case insensitive.
    let wanted = name.to_ascii_lowercase();
    std::env::vars().find(|(key, _)| key.to_ascii_lowercase() == wanted).map(|(_, value)| value)
}

fn env_bool(name: &str, default: bool) -> bool {
    match env(name).map(|v| v.trim().to_ascii_lowercase()) {
        Some(v) if matches!(v.as_str(), "1" | "true" | "t" | "yes" | "y" | "on") => true,
        Some(v) if matches!(v.as_str(), "0" | "false" | "f" | "no" | "n" | "off") => false,
        _ => default,
    }
}

fn env_number<T: std::str::FromStr>(name: &str) -> Option<T> {
    env(name).and_then(|v| v.trim().parse().ok())
}

impl Settings {
    /// `legacy_models`: the exports from before the `v2` revision.
    pub fn legacy_models(&self) -> bool {
        self.model_revision == "main"
    }

    pub fn from_env() -> Self {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        let mut preload = Vec::new();
        for (variable, kind, task) in [
            ("MACHINE_LEARNING_PRELOAD__CLIP__TEXTUAL", Kind::Textual, Task::Clip),
            ("MACHINE_LEARNING_PRELOAD__CLIP__VISUAL", Kind::Visual, Task::Clip),
            ("MACHINE_LEARNING_PRELOAD__FACIAL_RECOGNITION__DETECTION", Kind::Detection, Task::FacialRecognition),
            ("MACHINE_LEARNING_PRELOAD__FACIAL_RECOGNITION__RECOGNITION", Kind::Recognition, Task::FacialRecognition),
            ("MACHINE_LEARNING_PRELOAD__OCR__DETECTION", Kind::Detection, Task::Ocr),
            ("MACHINE_LEARNING_PRELOAD__OCR__RECOGNITION", Kind::Recognition, Task::Ocr),
        ] {
            for name in env(variable).unwrap_or_default().split(',') {
                let name = name.trim();
                if !name.is_empty() {
                    preload.push((name.to_string(), kind, task));
                }
            }
        }
        let default_library = if cfg!(target_os = "macos") { "libonnxruntime.dylib" } else { "libonnxruntime.so" };
        Self {
            cache_folder: env("MACHINE_LEARNING_CACHE_FOLDER")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(home).join(".cache").join("immich_ml")),
            model_ttl: env_number("MACHINE_LEARNING_MODEL_TTL").unwrap_or(300),
            model_ttl_poll_s: env_number("MACHINE_LEARNING_MODEL_TTL_POLL_S").unwrap_or(10),
            request_threads: env_number("MACHINE_LEARNING_REQUEST_THREADS")
                .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get())),
            model_inter_op_threads: env_number("MACHINE_LEARNING_MODEL_INTER_OP_THREADS").unwrap_or(0),
            model_intra_op_threads: env_number("MACHINE_LEARNING_MODEL_INTRA_OP_THREADS").unwrap_or(0),
            model_arena: env_bool("MACHINE_LEARNING_MODEL_ARENA", true),
            openvino_precision: env("MACHINE_LEARNING_OPENVINO_PRECISION"),
            device_id: env("MACHINE_LEARNING_DEVICE_ID").unwrap_or_else(|| "0".into()),
            preload,
            max_batch_facial_recognition: env_number("MACHINE_LEARNING_MAX_BATCH_SIZE__FACIAL_RECOGNITION")
                .unwrap_or(4),
            max_batch_ocr: env_number("MACHINE_LEARNING_MAX_BATCH_SIZE__OCR").unwrap_or(6),
            max_batch_pet_recognition: env_number("MACHINE_LEARNING_MAX_BATCH_SIZE__PET_RECOGNITION"),
            preload_ocr_max_resolution: env_number("MACHINE_LEARNING_PRELOAD__OCR__MAX_RESOLUTION").unwrap_or(736),
            model_organization: env("MACHINE_LEARNING_MODEL_ORGANIZATION").unwrap_or_else(|| "immich-app".into()),
            model_revision: env("MACHINE_LEARNING_MODEL_REVISION").unwrap_or_else(|| "main".into()),
            host: env("IMORA_ML_HOST").unwrap_or_else(|| "[::]".into()),
            port: env_number("IMORA_ML_PORT").unwrap_or(3003),
            onnxruntime: env("IMORA_ONNXRUNTIME_PATH").unwrap_or_else(|| default_library.into()),
        }
    }
}

/// pillow's `cmyk2rgb`.
fn cmyk_to_rgb(px: &[u8], out: &mut [u8]) {
    let nk = 255 - px[3] as i32;
    for c in 0..3 {
        let v = px[c] as i32 * nk + 128;
        out[c] = (nk - ((v + (v >> 8)) >> 8)).clamp(0, 255) as u8;
    }
}

/// whether a jpeg carries adobe's `APP14` segment, whose cmyk is stored inverted.
fn adobe(bytes: &[u8]) -> bool {
    let mut i = 2;
    while i + 4 <= bytes.len() && bytes[i] == 0xFF {
        let marker = bytes[i + 1];
        if marker == 0xDA {
            break;
        }
        let length = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if marker == 0xEE && bytes.get(i + 4..i + 9) == Some(b"Adobe") {
            return true;
        }
        i += 2 + length;
    }
    false
}

/// jpegs through libjpeg-turbo like pillow's own, the islow idct with fancy upsampling. the
/// container's libvips reads them through jpegli, whose pixels differ.
fn decode_jpeg(bytes: &[u8]) -> anyhow::Result<pil::Rgb> {
    let mut decompressor = turbojpeg::Decompressor::new()?;
    let header = decompressor.read_header(bytes)?;
    let cmyk = matches!(header.colorspace, turbojpeg::Colorspace::CMYK | turbojpeg::Colorspace::YCCK);
    let format = if cmyk { turbojpeg::PixelFormat::CMYK } else { turbojpeg::PixelFormat::RGB };
    let image = turbojpeg::decompress(bytes, format)?;
    if !cmyk && image.pitch == image.width * 3 {
        // already packed rgb, taken as it is.
        return Ok(pil::Rgb { width: image.width, height: image.height, data: image.pixels });
    }
    let mut rgb = pil::Rgb::new(image.width, image.height);
    let size = format.size();
    let inverted = cmyk && adobe(bytes);
    for y in 0..image.height {
        let row = &image.pixels[y * image.pitch..y * image.pitch + image.width * size];
        for x in 0..image.width {
            let out = &mut rgb.data[(y * image.width + x) * 3..(y * image.width + x) * 3 + 3];
            let px = &row[x * size..x * size + size];
            if cmyk {
                // `CMYK;I` for adobe files.
                let px: Vec<u8> = if inverted { px.iter().map(|v| 255 - v).collect() } else { px.to_vec() };
                cmyk_to_rgb(&px, out);
            } else {
                out.copy_from_slice(px);
            }
        }
    }
    Ok(rgb)
}

/// `decode_pil`: any image pillow opens, as 8 bit rgb, without orientation or colour management.
pub fn decode(bytes: &[u8]) -> anyhow::Result<pil::Rgb> {
    use imora_media::vips;
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return decode_jpeg(bytes);
    }
    let image = vips::Image::from_buffer(bytes, true)?;
    let (width, height, bands) = (image.width() as usize, image.height() as usize, image.bands() as usize);
    let format = image.format();
    // 16 bit images keep their high byte, like pillow's `;16` raw modes.
    let raw = if format == vips::FORMAT_UCHAR { image.to_memory()? } else { eight_bit(&image)? };
    let mut rgb = pil::Rgb::new(width, height);
    let cmyk = image.interpretation() == 15;
    for i in 0..width * height {
        let px = &raw[i * bands..(i + 1) * bands];
        let out = &mut rgb.data[i * 3..i * 3 + 3];
        match bands {
            1 | 2 => out.fill(px[0]),
            _ if cmyk && bands >= 4 => cmyk_to_rgb(px, out),
            _ => out.copy_from_slice(&px[..3]),
        }
    }
    Ok(rgb)
}

fn eight_bit(image: &imora_media::vips::Image) -> anyhow::Result<Vec<u8>> {
    let wide = image.cast(imora_media::vips::FORMAT_USHORT)?.to_memory()?;
    Ok(wide.as_chunks::<2>().0.iter().map(|pair| (u16::from_ne_bytes([pair[0], pair[1]]) >> 8) as u8).collect())
}
