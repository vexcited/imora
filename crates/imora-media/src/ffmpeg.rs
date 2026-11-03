//! gallery's `utils/media.ts`: the ffmpeg arguments for video thumbnails and transcodes, and the
//! `fluent-ffmpeg` call that runs them.

use std::path::Path;

use imora_js as js;
use serde::Deserialize;
use serde_json::Value;

/// `ConfigFFmpegDto`, read from the system config.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegConfig {
    pub crf: i64,
    pub threads: i64,
    pub preset: String,
    pub target_video_codec: String,
    pub accepted_video_codecs: Vec<String>,
    pub target_audio_codec: String,
    pub accepted_audio_codecs: Vec<String>,
    pub accepted_containers: Vec<String>,
    pub target_resolution: String,
    pub max_bitrate: String,
    pub bframes: i64,
    pub refs: i64,
    pub gop_size: i64,
    #[serde(rename = "temporalAQ")]
    pub temporal_aq: bool,
    pub cq_mode: String,
    pub two_pass: bool,
    pub preferred_hw_device: String,
    pub transcode: String,
    pub accel: String,
    pub accel_decode: bool,
    pub tonemap: String,
}

impl FfmpegConfig {
    pub fn from_config(config: &Value) -> anyhow::Result<Self> {
        Ok(serde_json::from_value(config["ffmpeg"].clone())?)
    }
}

/// `VideoStreamInfo`, as gallery's queries build it from `asset_video` and `asset_exif`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoStream {
    pub index: i64,
    #[serde(default)]
    pub height: i64,
    #[serde(default)]
    pub width: i64,
    pub codec_name: Option<String>,
    #[serde(default)]
    pub rotation: i64,
    #[serde(default)]
    pub bitrate: i64,
    #[serde(default = "yuv420p")]
    pub pixel_format: String,
    #[serde(default = "unknown")]
    pub color_primaries: i64,
    #[serde(default = "unknown")]
    pub color_matrix: i64,
    #[serde(default = "unknown")]
    pub color_transfer: i64,
}

fn yuv420p() -> String {
    "yuv420p".into()
}

fn unknown() -> i64 {
    2
}

/// `VideoFormat`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoFormat {
    pub format_name: Option<String>,
    pub format_long_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    None,
    Audio,
    Video,
    All,
}

/// `HlsCommandOptions`.
#[derive(Debug, Clone)]
pub struct HlsOptions {
    pub init_filename: String,
    pub input_path: String,
    pub packet_count: i64,
    pub playlist_filename: String,
    pub seek_seconds: f64,
    pub segment_duration: f64,
    pub segment_filename: String,
    pub start_segment: i64,
    pub target: Target,
    pub time_base: f64,
    pub total_duration: f64,
}

/// `TranscodeCommand`.
#[derive(Debug, Clone)]
pub struct Command {
    pub input_options: Vec<String>,
    pub output_options: Vec<String>,
    pub two_pass: bool,
}

const COLOR_RESERVED: i64 = 0;
const MATRIX_RESERVED: i64 = 3;
const TRANSFER_SMPTE2084: i64 = 16;
const TRANSFER_ARIB_STD_B67: i64 = 18;
const PRESETS: [&str; 9] =
    ["veryslow", "slower", "slow", "medium", "fast", "faster", "veryfast", "superfast", "ultrafast"];

/// tonemap_opencl applies the dolby vision 8.4 rpu iphones attach to hlg clips and blows the picture out,
/// while the hlg base layer alone maps like tonemapx does. tonemap_cuda gets it right and goes dark without it.
fn opencl_dovi_option(video: &VideoStream) -> &'static str {
    if video.color_transfer == TRANSFER_ARIB_STD_B67 { ":apply_dovi=0" } else { "" }
}

pub fn is_video_rotated(video: &VideoStream) -> bool {
    video.rotation.abs() == 90
}

/// whether the video is portrait once its rotation is applied.
pub fn is_video_vertical(video: &VideoStream) -> bool {
    (video.height > video.width) != is_video_rotated(video)
}

/// the kind of encoder behind a config: gallery's class hierarchy as a tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Thumbnail,
    H264,
    Hevc,
    Vp9,
    Av1,
    NvencSw,
    NvencHw,
    QsvSw,
    QsvHw,
    VaapiSw,
    VaapiHw,
    RkmppSw,
    RkmppHw,
}

impl Kind {
    fn hardware(self) -> bool {
        !matches!(self, Kind::Thumbnail | Kind::H264 | Kind::Hevc | Kind::Vp9 | Kind::Av1)
    }
    fn nvenc(self) -> bool {
        matches!(self, Kind::NvencSw | Kind::NvencHw)
    }
    fn qsv(self) -> bool {
        matches!(self, Kind::QsvSw | Kind::QsvHw)
    }
    fn vaapi(self) -> bool {
        matches!(self, Kind::VaapiSw | Kind::VaapiHw)
    }
    fn rkmpp(self) -> bool {
        matches!(self, Kind::RkmppSw | Kind::RkmppHw)
    }
}

/// `getOutputSize`: the even long side for `target` on the short side.
pub fn output_size(video: &VideoStream, target: i64) -> (i64, i64) {
    let (w, h) = (video.width as f64, video.height as f64);
    let factor = w.max(h) / w.min(h);
    let mut larger = (target as f64 * factor + 0.5).floor() as i64;
    if larger % 2 != 0 {
        larger -= 1;
    }
    if is_video_vertical(video) { (target, larger) } else { (larger, target) }
}

type Level = (f64, f64, &'static str);

const H264_LEVELS: [Level; 11] = [
    (1620.0, 40_500.0, "1e"),
    (3600.0, 108_000.0, "1f"),
    (5120.0, 216_000.0, "20"),
    (8192.0, 245_760.0, "28"),
    (8704.0, 522_240.0, "2a"),
    (22_080.0, 589_824.0, "32"),
    (36_864.0, 983_040.0, "33"),
    (36_864.0, 2_073_600.0, "34"),
    (139_264.0, 4_177_920.0, "3c"),
    (139_264.0, 8_355_840.0, "3d"),
    (139_264.0, 16_711_680.0, "3e"),
];

const HEVC_LEVELS: [Level; 10] = [
    (552_960.0, 16_588_800.0, "L90"),
    (983_040.0, 33_177_600.0, "L93"),
    (2_228_224.0, 66_846_720.0, "L120"),
    (2_228_224.0, 133_693_440.0, "L123"),
    (8_912_896.0, 267_386_880.0, "L150"),
    (8_912_896.0, 534_773_760.0, "L153"),
    (8_912_896.0, 1_069_547_520.0, "L156"),
    (35_651_584.0, 1_069_547_520.0, "L180"),
    (35_651_584.0, 2_139_095_040.0, "L183"),
    (35_651_584.0, 4_278_190_080.0, "L186"),
];

const AV1_LEVELS: [Level; 10] = [
    (665_856.0, 19_975_168.0, "04M"),
    (1_065_024.0, 31_950_336.0, "05M"),
    (2_359_296.0, 70_778_880.0, "08M"),
    (2_359_296.0, 141_557_760.0, "09M"),
    (8_912_896.0, 267_386_880.0, "12M"),
    (8_912_896.0, 534_773_760.0, "13M"),
    (8_912_896.0, 1_069_547_520.0, "14M"),
    (35_651_584.0, 1_069_547_520.0, "16M"),
    (35_651_584.0, 2_139_095_040.0, "17M"),
    (35_651_584.0, 4_278_190_080.0, "18M"),
];

fn pick_level(levels: &[Level], frame: f64, rate: f64) -> &'static str {
    levels
        .iter()
        .find(|(max_frame, max_rate, _)| frame <= *max_frame && rate <= *max_rate)
        .unwrap_or(&levels[levels.len() - 1])
        .2
}

/// `getCodecString`: the rfc 6381 codec for an hls variant.
pub fn codec_string(codec: &str, width: i64, height: i64, fps: f64) -> anyhow::Result<String> {
    match codec {
        "h264" => {
            let macroblocks = (width as f64 / 16.0).ceil() * (height as f64 / 16.0).ceil();
            Ok(format!("avc1.6400{}", pick_level(&H264_LEVELS, macroblocks, macroblocks * fps)))
        }
        "hevc" => {
            let samples = (width * height) as f64;
            Ok(format!("hvc1.1.6.{}.B0", pick_level(&HEVC_LEVELS, samples, samples * fps)))
        }
        "av1" => {
            let samples = (width * height) as f64;
            Ok(format!("av01.0.{}.08", pick_level(&AV1_LEVELS, samples, samples * fps)))
        }
        other => anyhow::bail!("Codec '{other}' does not support HLS codec strings"),
    }
}

/// `VideoInterfaces`: the `/dev/dri` entries and whether mali opencl is usable.
#[derive(Debug, Clone, Default)]
pub struct VideoInterfaces {
    pub dri: Vec<String>,
    pub mali: bool,
}

impl VideoInterfaces {
    /// `StorageCore.getVideoInterfaces`.
    pub fn detect() -> Self {
        let dri = std::fs::read_dir("/dev/dri")
            .map(|entries| {
                entries.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect()
            })
            .unwrap_or_default();
        let mali = std::fs::metadata("/etc/OpenCL/vendors/mali.icd").is_ok_and(|m| m.is_file())
            && std::fs::metadata("/dev/mali0").is_ok_and(|m| {
                use std::os::unix::fs::FileTypeExt;
                m.file_type().is_char_device()
            });
        Self { dri, mali }
    }
}

/// `VideoTuning`: gallery's hls transcodes ask for a fixed gop and low latency.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tune {
    pub strict_gop: bool,
    pub low_latency: bool,
}

pub struct Config {
    config: FfmpegConfig,
    kind: Kind,
    device: String,
    mali: bool,
    tune: Tune,
}

impl Config {
    /// `ThumbnailConfig.create`.
    pub fn thumbnail(mut config: FfmpegConfig, target_resolution: i64) -> Self {
        config.target_resolution = target_resolution.to_string();
        Self { config, kind: Kind::Thumbnail, device: String::new(), mali: false, tune: Tune::default() }
    }

    /// `BaseConfig.create` for software encoding.
    pub fn software(config: FfmpegConfig) -> anyhow::Result<Self> {
        let kind = match config.target_video_codec.as_str() {
            "h264" => Kind::H264,
            "hevc" => Kind::Hevc,
            "vp9" => Kind::Vp9,
            "av1" => Kind::Av1,
            other => anyhow::bail!("Codec '{other}' is unsupported"),
        };
        Ok(Self { config, kind, device: String::new(), mali: false, tune: Tune::default() })
    }

    /// `BaseConfig.create`: software when acceleration is off, else the accelerated encoder.
    pub fn create(config: FfmpegConfig, interfaces: &VideoInterfaces) -> anyhow::Result<Self> {
        if config.accel == "disabled" {
            return Self::software(config);
        }
        let supported: &[&str] = match config.accel.as_str() {
            "nvenc" => &["h264", "hevc", "av1"],
            "qsv" | "vaapi" => &["h264", "hevc", "vp9", "av1"],
            "rkmpp" => &["h264", "hevc"],
            _ => &[],
        };
        if !supported.contains(&config.target_video_codec.as_str()) {
            anyhow::bail!(
                "{} acceleration does not support codec '{}'. Supported codecs: {}",
                config.accel.to_uppercase(),
                config.target_video_codec.to_uppercase(),
                supported.join(",")
            );
        }
        let kind = match (config.accel.as_str(), config.accel_decode) {
            ("nvenc", true) => Kind::NvencHw,
            ("nvenc", false) => Kind::NvencSw,
            ("qsv", true) => Kind::QsvHw,
            ("qsv", false) => Kind::QsvSw,
            ("vaapi", true) => Kind::VaapiHw,
            ("vaapi", false) => Kind::VaapiSw,
            ("rkmpp", true) => Kind::RkmppHw,
            ("rkmpp", false) => Kind::RkmppSw,
            (other, _) => anyhow::bail!("{} acceleration is unsupported", other.to_uppercase()),
        };
        let device = if kind.nvenc() { "0".to_string() } else { Self::device(&config, interfaces)? };
        Ok(Self { config, kind, device, mali: interfaces.mali, tune: Tune::default() })
    }

    /// `BaseConfig.create` with a `VideoTuning`.
    pub fn create_tuned(config: FfmpegConfig, interfaces: &VideoInterfaces, tune: Tune) -> anyhow::Result<Self> {
        let mut created = Self::create(config, interfaces)?;
        created.tune = tune;
        Ok(created)
    }

    /// `BaseHWConfig.getDevice`.
    fn device(config: &FfmpegConfig, interfaces: &VideoInterfaces) -> anyhow::Result<String> {
        if config.preferred_hw_device == "auto" {
            if interfaces.dri.is_empty() {
                anyhow::bail!(
                    "No /dev/dri devices found. If using Docker, make sure at least one /dev/dri device is mounted"
                );
            }
            let best = interfaces
                .dri
                .iter()
                .filter(|d| d.starts_with("renderD") || d.starts_with("card"))
                .fold(None::<&String>, |a, b| match a {
                    Some(a) if a.to_lowercase() >= b.to_lowercase() => Some(a),
                    _ => Some(b),
                })
                .ok_or_else(|| anyhow::anyhow!("Reduce of empty array with no initial value"))?;
            return Ok(format!("/dev/dri/{best}"));
        }
        let name = config.preferred_hw_device.replace("/dev/dri/", "");
        if !interfaces.dri.contains(&name) {
            anyhow::bail!("Device '{name}' does not exist. If using Docker, make sure this device is mounted");
        }
        Ok(format!("/dev/dri/{name}"))
    }

    pub fn command(
        &self,
        target: Target,
        video: &VideoStream,
        audio_index: Option<i64>,
        format: Option<&VideoFormat>,
    ) -> Command {
        let mut output_options = self.base_output_options(target, video, audio_index);
        output_options.extend(self.preset_options());
        output_options.extend(self.bitrate_options());
        output_options.extend(self.encoder_options());
        output_options
            .extend(["-movflags", "faststart", "-fps_mode", "passthrough", "-v", "verbose"].map(String::from));
        if matches!(target, Target::All | Target::Video) {
            let filters = self.filter_options(video);
            if !filters.is_empty() {
                output_options.push("-vf".into());
                output_options.push(filters.join(","));
            }
        }
        Command {
            input_options: self.base_input_options(video, format),
            output_options,
            two_pass: self.eligible_for_two_pass(),
        }
    }

    /// `getHlsCommand`: ffmpeg writing fmp4 hls segments from `seek_seconds` on.
    pub fn hls_command(&self, options: &HlsOptions, video: &VideoStream, audio_index: Option<i64>) -> Vec<String> {
        let mut args = self.base_input_options(video, None);
        if options.seek_seconds != 0.0 {
            args.push("-ss".into());
            args.push(js::number_to_string(options.seek_seconds));
        }
        args.extend(["-nostdin", "-nostats", "-i"].map(String::from));
        args.push(options.input_path.clone());
        args.extend(self.base_output_options(options.target, video, audio_index));
        args.extend(self.preset_options());
        args.extend(self.bitrate_options());
        args.extend(self.encoder_options());
        args.extend(["-copyts", "-r"].map(String::from));
        args.push(format!(
            "{}/{}",
            js::number_to_string(options.packet_count as f64 * options.time_base),
            js::number_to_string(options.total_duration)
        ));
        args.extend(["-avoid_negative_ts", "disabled", "-f", "hls", "-hls_time"].map(String::from));
        args.push(js::number_to_string(options.segment_duration));
        args.extend(["-hls_list_size", "0", "-hls_segment_type", "fmp4", "-hls_fmp4_init_filename"].map(String::from));
        args.push(options.init_filename.clone());
        args.extend(
            ["-hls_segment_options", "movflags=+frag_discont", "-hls_flags", "temp_file", "-hls_segment_filename"]
                .map(String::from),
        );
        args.push(options.segment_filename.clone());
        args.push("-start_number".into());
        args.push(options.start_segment.to_string());
        if matches!(options.target, Target::All | Target::Video) {
            let filters = self.filter_options(video);
            if !filters.is_empty() {
                args.push("-vf".into());
                args.push(filters.join(","));
            }
        }
        args.push(options.playlist_filename.clone());
        args
    }

    fn base_input_options(&self, video: &VideoStream, format: Option<&VideoFormat>) -> Vec<String> {
        let strings = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        match self.kind {
            Kind::Thumbnail => {}
            Kind::NvencSw => {
                return strings(&[
                    "-init_hw_device",
                    &format!("cuda=cuda:{}", self.device),
                    "-filter_hw_device",
                    "cuda",
                ]);
            }
            Kind::NvencHw => {
                return strings(&[
                    "-hwaccel",
                    "cuda",
                    "-hwaccel_output_format",
                    "cuda",
                    "-noautorotate",
                    "-threads",
                    "1",
                ]);
            }
            Kind::QsvSw => {
                return strings(&[
                    "-init_hw_device",
                    &format!("qsv=hw,child_device={}", self.device),
                    "-filter_hw_device",
                    "hw",
                ]);
            }
            Kind::QsvHw => {
                return strings(&[
                    "-hwaccel",
                    "qsv",
                    "-hwaccel_output_format",
                    "qsv",
                    "-async_depth",
                    "4",
                    "-noautorotate",
                    "-qsv_device",
                    &self.device,
                    "-threads",
                    "1",
                ]);
            }
            Kind::VaapiSw => {
                return strings(&[
                    "-init_hw_device",
                    &format!("vaapi=accel:{}", self.device),
                    "-filter_hw_device",
                    "accel",
                ]);
            }
            Kind::VaapiHw => {
                return strings(&[
                    "-hwaccel",
                    "vaapi",
                    "-hwaccel_output_format",
                    "vaapi",
                    "-noautorotate",
                    "-hwaccel_device",
                    &self.device,
                    "-threads",
                    "1",
                ]);
            }
            Kind::RkmppHw => {
                return strings(&[
                    "-hwaccel",
                    "rkmpp",
                    "-hwaccel_output_format",
                    "drm_prime",
                    "-afbc",
                    "rga",
                    "-noautorotate",
                ]);
            }
            _ => return Vec::new(),
        }
        let mut options: Vec<String> = if format.and_then(|f| f.format_name.as_deref()) == Some("mpegts") {
            vec!["-sws_flags".into(), "accurate_rnd+full_chroma_int".into()]
        } else {
            ["-skip_frame", "nointra", "-sws_flags", "accurate_rnd+full_chroma_int"].map(String::from).to_vec()
        };
        let mut overrides = Vec::new();
        if video.color_primaries == COLOR_RESERVED {
            overrides.push("colour_primaries=1");
        }
        if video.color_matrix == MATRIX_RESERVED {
            overrides.push("matrix_coefficients=1");
        }
        if video.color_transfer == COLOR_RESERVED {
            overrides.push("transfer_characteristics=1");
        }
        if !overrides.is_empty() {
            options.push(format!("-bsf:{}", video.index));
            options.push(format!("{}_metadata={}", video.codec_name.as_deref().unwrap_or("null"), overrides.join(":")));
        }
        options
    }

    fn base_output_options(&self, target: Target, video: &VideoStream, audio_index: Option<i64>) -> Vec<String> {
        if self.kind == Kind::Thumbnail {
            return ["-fps_mode", "vfr", "-frames:v", "1", "-update", "1"].map(String::from).to_vec();
        }
        let video_codec =
            if matches!(target, Target::All | Target::Video) { self.video_codec() } else { "copy".into() };
        let audio_codec =
            if matches!(target, Target::All | Target::Audio) { self.audio_encoder().into() } else { "copy".into() };
        let mut options = vec![
            "-c:v".into(),
            video_codec.clone(),
            "-c:a".into(),
            audio_codec,
            "-map".into(),
            format!("0:{}", video.index),
            "-map_metadata".into(),
            "-1".into(),
        ];
        if let Some(audio) = audio_index {
            options.push("-map".into());
            options.push(format!("0:{audio}"));
            if matches!(target, Target::All | Target::Audio) {
                options.push("-ac".into());
                options.push("2".into());
            }
        }
        if self.bframes() > -1 {
            options.push("-bf".into());
            options.push(self.bframes().to_string());
        }
        if self.refs() > 0 {
            options.push("-refs".into());
            options.push(self.refs().to_string());
        }
        if self.gop_size() > 0 {
            options.push("-g".into());
            options.push(self.gop_size().to_string());
            if self.tune.strict_gop {
                options.push("-keyint_min".into());
                options.push(self.gop_size().to_string());
            }
        }
        let is_hvc = self.config.target_video_codec == "hevc"
            && (video_codec != "copy" || video.codec_name.as_deref() == Some("hevc"));
        if is_hvc {
            options.push("-tag:v".into());
            options.push("hvc1".into());
        }
        if self.kind.nvenc() {
            let mut prefixed: Vec<String> =
                ["-tune", "hq", "-qmin", "0", "-rc-lookahead", "20", "-i_qfactor", "0.75"].map(String::from).to_vec();
            prefixed.extend(options);
            if self.bframes() > 0 {
                prefixed.extend(["-b_ref_mode", "middle", "-b_qfactor", "1.1"].map(String::from));
            }
            if self.config.temporal_aq {
                prefixed.extend(["-temporal-aq", "1"].map(String::from));
            }
            return prefixed;
        }
        if self.kind.qsv() && self.config.target_video_codec == "vp9" {
            options.extend(["-low_power", "1"].map(String::from));
        }
        options
    }

    fn bframes(&self) -> i64 {
        if self.kind.qsv() && self.config.bframes < 0 { 7 } else { self.config.bframes }
    }

    fn refs(&self) -> i64 {
        if self.kind.nvenc() {
            let bframes = self.bframes();
            if bframes > 0 && bframes < 3 && self.config.refs < 3 {
                return 0;
            }
        }
        if self.kind.qsv() && self.config.refs <= 0 {
            return 5;
        }
        self.config.refs
    }

    fn gop_size(&self) -> i64 {
        if self.kind.hardware() && self.config.gop_size <= 0 { 256 } else { self.config.gop_size }
    }

    fn use_cqp(&self) -> bool {
        if self.kind.qsv() {
            return self.config.cq_mode == "cqp" || self.config.target_video_codec == "vp9";
        }
        if self.kind.vaapi() {
            return self.config.cq_mode != "icq" || self.config.target_video_codec == "vp9";
        }
        self.config.cq_mode == "cqp"
    }

    fn filter_options(&self, video: &VideoStream) -> Vec<String> {
        let is_420 = video.pixel_format.ends_with("420p");
        match self.kind {
            Kind::NvencSw | Kind::QsvSw | Kind::VaapiSw => {
                let mut options = self.tone_mapping(video);
                options.push(if self.kind.nvenc() {
                    "hwupload_cuda".into()
                } else {
                    "hwupload=extra_hw_frames=64".into()
                });
                if self.should_scale(video) {
                    let scaling = self.scaling(video);
                    options.push(match self.kind {
                        Kind::NvencSw => format!("scale_cuda={scaling}:format=nv12"),
                        Kind::QsvSw => format!("scale_qsv={scaling}:mode=hq:format=nv12"),
                        _ => format!("scale_vaapi={scaling}:mode=hq:out_range=pc:format=nv12"),
                    });
                }
                return options;
            }
            Kind::NvencHw => {
                let mut options = Vec::new();
                let tonemap = self.tone_mapping(video);
                if self.should_scale(video) || (tonemap.is_empty() && !is_420) {
                    options.push(format!("scale_cuda={}", self.scaling(video)));
                }
                options.extend(tonemap);
                if let Some(last) = options.last_mut() {
                    last.push_str(":format=nv12");
                }
                return options;
            }
            Kind::QsvHw | Kind::VaapiHw => {
                let mut options = Vec::new();
                let tonemap = self.tone_mapping(video);
                let scaling = self.scaling(video);
                // expanding hdr frames to full range before the tone mapper stretches the levels a second time,
                // and the tone mapper already outputs full range.
                let (name, extra) = if self.kind.qsv() {
                    ("scale_qsv", ":async_depth=4:mode=hq")
                } else if tonemap.is_empty() {
                    ("scale_vaapi", ":mode=hq:out_range=pc")
                } else {
                    ("scale_vaapi", ":mode=hq")
                };
                if tonemap.is_empty() && !is_420 {
                    options.push(format!("{name}={scaling}{extra}:format=nv12"));
                } else if self.should_scale(video) {
                    options.push(format!("{name}={scaling}{extra}"));
                }
                options.extend(tonemap);
                return options;
            }
            Kind::RkmppHw => {
                let scaling = self.scaling(video);
                if self.should_tone_map(video) {
                    let tonemap = &self.config.tonemap;
                    if self.mali {
                        let dovi = opencl_dovi_option(video);
                        return vec![
                            format!("scale_rkrga={scaling}:format=p010:afbc=1:async_depth=4"),
                            "hwmap=derive_device=opencl:mode=read".into(),
                            format!(
                                "tonemap_opencl=format=nv12:r=pc:p=bt709:t=bt709:m=bt709:tonemap={tonemap}:desat=0:tonemap_mode=lum:peak=100{dovi}"
                            ),
                            "hwmap=derive_device=rkmpp:mode=write:reverse=1".into(),
                            "format=drm_prime".into(),
                        ];
                    }
                    return vec![
                        format!("scale_rkrga={scaling}:format=p010:afbc=1:async_depth=4"),
                        "hwdownload".into(),
                        "format=p010".into(),
                        format!(
                            "tonemapx=tonemap={tonemap}:desat=0:p=bt709:t=bt709:m=bt709:r=pc:peak=100:format=yuv420p"
                        ),
                        "hwupload".into(),
                    ];
                }
                if self.should_scale(video) {
                    return vec![format!("scale_rkrga={scaling}:format=nv12:afbc=1:async_depth=4")];
                }
                return Vec::new();
            }
            _ => {}
        }
        let mut options: Vec<String> = Vec::new();
        if self.kind == Kind::Thumbnail {
            options.extend(
                [
                    "fps=12:start_time=0:eof_action=pass:round=down",
                    "thumbnail=12",
                    r"select=gt(scene\,0.1)-eq(prev_selected_n\,n)+isnan(prev_selected_n)+gt(n\,20)",
                    "trim=end_frame=2",
                    "reverse",
                ]
                .map(String::from),
            );
        }
        if self.should_scale(video) {
            options.push(format!("scale={}", self.scaling(video)));
        }
        let tonemap = self.tone_mapping(video);
        if !tonemap.is_empty() {
            options.extend(tonemap);
        } else if !video.pixel_format.ends_with("420p") {
            options.push("format=yuv420p".into());
        }
        options
    }

    fn preset_options(&self) -> Vec<String> {
        match self.kind {
            Kind::Thumbnail => Vec::new(),
            Kind::Vp9 => {
                let speed = self.preset_index().min(5);
                if speed >= 0 { vec!["-cpu-used".into(), speed.to_string()] } else { Vec::new() }
            }
            Kind::Av1 => {
                let speed = self.preset_index() + 4;
                if speed >= 0 { vec!["-preset".into(), speed.to_string()] } else { Vec::new() }
            }
            Kind::NvencSw | Kind::NvencHw => {
                let index = self.preset_index();
                if index < 0 { Vec::new() } else { vec!["-preset".into(), format!("p{}", 7 - index.min(6))] }
            }
            Kind::QsvSw | Kind::QsvHw => {
                let index = self.preset_index();
                if index < 0 { Vec::new() } else { vec!["-preset".into(), (index.min(6) + 1).to_string()] }
            }
            Kind::VaapiSw | Kind::VaapiHw => {
                let index = self.preset_index();
                if index < 0 { Vec::new() } else { vec!["-compression_level".into(), (index.min(6) + 1).to_string()] }
            }
            // only h264 and hevc reach rkmpp, `create` refuses the rest.
            Kind::RkmppSw | Kind::RkmppHw => match self.config.target_video_codec.as_str() {
                "h264" => vec!["-level".into(), "51".into()],
                _ => vec!["-level".into(), "153".into()],
            },
            _ => vec!["-preset".into(), self.config.preset.clone()],
        }
    }

    fn bitrate_options(&self) -> Vec<String> {
        let (max, target, min, unit) = self.bitrate_distribution();
        let quality_flag = if self.use_cqp() { "-q:v" } else { "-crf" };
        let crf = self.config.crf.to_string();
        match self.kind {
            Kind::Thumbnail => Vec::new(),
            Kind::NvencSw | Kind::NvencHw => {
                if max > 0 && self.config.two_pass {
                    return vec![
                        "-b:v".into(),
                        format!("{target}{unit}"),
                        "-maxrate".into(),
                        format!("{max}{unit}"),
                        "-bufsize".into(),
                        format!("{target}{unit}"),
                        "-multipass".into(),
                        "2".into(),
                    ];
                }
                if max > 0 {
                    return vec![
                        "-cq:v".into(),
                        crf,
                        "-maxrate".into(),
                        format!("{max}{unit}"),
                        "-bufsize".into(),
                        format!("{target}{unit}"),
                    ];
                }
                vec!["-cq:v".into(), crf]
            }
            Kind::QsvSw | Kind::QsvHw => {
                let mut options = vec![if self.use_cqp() { "-q:v".into() } else { "-global_quality:v".into() }, crf];
                if max > 0 {
                    if !self.use_cqp() {
                        options.extend(["-b:v".into(), format!("{target}{unit}")]);
                    }
                    options.extend([
                        "-maxrate".into(),
                        format!("{max}{unit}"),
                        "-bufsize".into(),
                        format!("{}{unit}", max * 2),
                    ]);
                }
                options
            }
            Kind::VaapiSw | Kind::VaapiHw => {
                let mut options: Vec<String> = Vec::new();
                if self.config.target_video_codec == "vp9" {
                    options.extend(["-bsf:v".into(), "vp9_raw_reorder,vp9_superframe".into()]);
                }
                if max > 0 {
                    options.extend([
                        "-b:v".into(),
                        format!("{target}{unit}"),
                        "-maxrate".into(),
                        format!("{max}{unit}"),
                        "-minrate".into(),
                        format!("{}{unit}", js_number(min)),
                        "-rc_mode".into(),
                        "3".into(),
                    ]);
                } else if self.use_cqp() {
                    options.extend([
                        "-qp:v".into(),
                        crf.clone(),
                        "-global_quality:v".into(),
                        crf,
                        "-rc_mode".into(),
                        "1".into(),
                    ]);
                } else {
                    options.extend(["-global_quality:v".into(), crf, "-rc_mode".into(), "4".into()]);
                }
                options
            }
            Kind::RkmppSw | Kind::RkmppHw => {
                if max > 0 {
                    return vec!["-rc_mode".into(), "AVBR".into(), "-b:v".into(), format!("{max}{unit}")];
                }
                vec!["-rc_mode".into(), "CQP".into(), "-qp_init".into(), crf]
            }
            Kind::Av1 => vec!["-crf".into(), self.config.crf.to_string()],
            Kind::Vp9 => {
                if max > 0 && self.eligible_for_two_pass() {
                    return vec![
                        "-b:v".into(),
                        format!("{target}{unit}"),
                        "-minrate".into(),
                        format!("{}{unit}", js_number(min)),
                        "-maxrate".into(),
                        format!("{max}{unit}"),
                    ];
                }
                vec![quality_flag.into(), self.config.crf.to_string(), "-b:v".into(), format!("{max}{unit}")]
            }
            _ => {
                if self.eligible_for_two_pass() {
                    return vec![
                        "-b:v".into(),
                        format!("{target}{unit}"),
                        "-minrate".into(),
                        format!("{}{unit}", js_number(min)),
                        "-maxrate".into(),
                        format!("{max}{unit}"),
                    ];
                }
                if max > 0 {
                    return vec![
                        quality_flag.into(),
                        self.config.crf.to_string(),
                        "-maxrate".into(),
                        format!("{max}{unit}"),
                        "-bufsize".into(),
                        format!("{}{unit}", max * 2),
                    ];
                }
                vec![quality_flag.into(), self.config.crf.to_string()]
            }
        }
    }

    fn encoder_options(&self) -> Vec<String> {
        let threads = self.output_thread_options();
        let strict = self.tune.strict_gop;
        let with = |mut out: Vec<String>, flag: &str, value: &str| {
            if strict {
                out.push(flag.into());
                out.push(value.into());
            }
            out
        };
        match self.kind {
            Kind::Thumbnail | Kind::RkmppSw | Kind::RkmppHw => Vec::new(),
            Kind::NvencHw => with(Vec::new(), "-forced-idr", "1"),
            Kind::NvencSw => with(threads, "-forced-idr", "1"),
            Kind::QsvSw | Kind::QsvHw | Kind::VaapiSw | Kind::VaapiHw => with(threads, "-idr_interval", "0"),
            Kind::H264 => {
                let mut out = with(threads, "-sc_threshold:v", "0");
                if self.config.threads == 1 {
                    out.push("-x264-params".into());
                    out.push("frame-threads=1:pools=none".into());
                }
                out
            }
            Kind::Hevc => {
                let mut out = threads;
                let mut params = Vec::new();
                if strict {
                    params.extend(["no-scenecut=1", "no-open-gop=1"]);
                }
                if self.config.threads == 1 {
                    params.extend(["frame-threads=1", "pools=none"]);
                }
                if !params.is_empty() {
                    out.push("-x265-params".into());
                    out.push(params.join(":"));
                }
                out
            }
            Kind::Vp9 => {
                let mut out = vec!["-row-mt".into(), "1".into()];
                out.extend(threads);
                out
            }
            Kind::Av1 => {
                let mut params = Vec::new();
                if self.tune.low_latency {
                    params.extend(["hierarchical-levels=3".to_string(), "lookahead=0".into(), "enable-tf=0".into()]);
                }
                if self.config.threads > 0 {
                    params.push(format!("lp={}", self.config.threads));
                }
                let (max, _, _, unit) = self.bitrate_distribution();
                if max > 0 {
                    params.push(format!("mbr={max}{unit}"));
                }
                if params.is_empty() { Vec::new() } else { vec!["-svtav1-params".into(), params.join(":")] }
            }
        }
    }

    fn output_thread_options(&self) -> Vec<String> {
        if self.config.threads <= 0 { Vec::new() } else { vec!["-threads".into(), self.config.threads.to_string()] }
    }

    fn eligible_for_two_pass(&self) -> bool {
        match self.kind {
            Kind::Thumbnail | Kind::RkmppSw | Kind::RkmppHw => false,
            Kind::Vp9 | Kind::Av1 => self.config.two_pass,
            _ => self.config.two_pass && self.config.accel == "disabled" && self.max_bitrate() > 0,
        }
    }

    fn bitrate_distribution(&self) -> (i64, i64, f64, String) {
        let max = self.max_bitrate();
        let target = (max as f64 / 1.45).ceil() as i64;
        let min = target as f64 / 2.0;
        (max, target, min, self.bitrate_unit())
    }

    /// `Number.parseInt(maxBitrate) || 0`.
    fn max_bitrate(&self) -> i64 {
        parse_int(&self.config.max_bitrate).unwrap_or(0)
    }

    fn bitrate_unit(&self) -> String {
        let max = self.max_bitrate().to_string();
        let trimmed = self.config.max_bitrate.trim();
        let unit: String = trimmed.chars().skip(max.chars().count()).collect();
        if unit.is_empty() { "k".into() } else { unit }
    }

    fn preset_index(&self) -> i64 {
        PRESETS.iter().position(|p| *p == self.config.preset).map_or(-1, |i| i as i64)
    }

    pub fn target_resolution(&self, video: &VideoStream) -> i64 {
        let mut target = if self.config.target_resolution == "original" {
            video.height.min(video.width)
        } else {
            parse_int(&self.config.target_resolution).unwrap_or(0)
        };
        if target % 2 != 0 {
            target -= 1;
        }
        target
    }

    fn should_scale(&self, video: &VideoStream) -> bool {
        let odd = video.height % 2 != 0 || video.width % 2 != 0;
        odd || video.height.min(video.width) > self.target_resolution(video)
    }

    /// `isFrameVertical`: frames reach the filters already rotated, unless hardware decoding with
    /// `-noautorotate` keeps them in their stored orientation.
    fn is_frame_vertical(&self, video: &VideoStream) -> bool {
        match self.kind {
            Kind::NvencHw | Kind::QsvHw | Kind::VaapiHw | Kind::RkmppHw => video.height > video.width,
            _ => is_video_vertical(video),
        }
    }

    fn scaling(&self, video: &VideoStream) -> String {
        let target = self.target_resolution(video);
        let mult = if self.kind.qsv() { 1 } else { 2 };
        let base =
            if self.is_frame_vertical(video) { format!("{target}:-{mult}") } else { format!("-{mult}:{target}") };
        if self.kind == Kind::Thumbnail {
            format!("{base}:flags=lanczos+accurate_rnd+full_chroma_int:out_range=pc")
        } else {
            base
        }
    }

    fn should_tone_map(&self, video: &VideoStream) -> bool {
        let hdr = video.color_transfer == TRANSFER_SMPTE2084 || video.color_transfer == TRANSFER_ARIB_STD_B67;
        self.config.tonemap != "disabled" && hdr
    }

    fn tone_mapping(&self, video: &VideoStream) -> Vec<String> {
        // some vaapi drivers, mesa's radeonsi among them, reject yuv420p surfaces and ffmpeg doesn't convert them.
        let format = if matches!(self.kind, Kind::QsvSw | Kind::VaapiSw) { "nv12" } else { "yuv420p" };
        if !self.should_tone_map(video) {
            if format == "nv12" && video.pixel_format != "nv12" {
                return vec!["format=nv12".into()];
            }
            return Vec::new();
        }
        let tonemap = &self.config.tonemap;
        match self.kind {
            Kind::NvencHw => {
                return vec![format!(
                    "tonemap_cuda=desat=0:matrix=bt709:primaries=bt709:range=pc:tonemap={tonemap}:tonemap_mode=lum:transfer=bt709:peak=100"
                )];
            }
            Kind::QsvHw | Kind::VaapiHw => {
                let dovi = opencl_dovi_option(video);
                let device = if self.kind.qsv() { "qsv" } else { "vaapi" };
                return vec![
                    "hwmap=derive_device=opencl".into(),
                    format!(
                        "tonemap_opencl=desat=0:format=nv12:matrix=bt709:primaries=bt709:transfer=bt709:range=pc:tonemap={tonemap}:tonemap_mode=lum:peak=100{dovi}"
                    ),
                    format!("hwmap=derive_device={device}:reverse=1,format={device}"),
                ];
            }
            _ => {}
        }
        vec![format!("tonemapx=tonemap={tonemap}:desat=0:p=bt709:t=bt709:m=bt709:r=pc:peak=100:format={format}")]
    }

    fn video_codec(&self) -> String {
        match self.kind {
            Kind::Av1 => "libsvtav1".into(),
            kind if kind.rkmpp() => format!("{}_rkmpp", self.config.target_video_codec),
            kind if kind.hardware() => format!("{}_{}", self.config.target_video_codec, self.config.accel),
            _ => self.config.target_video_codec.clone(),
        }
    }

    fn audio_encoder(&self) -> &'static str {
        match self.config.target_audio_codec.as_str() {
            "mp3" => "mp3",
            "opus" => "libopus",
            "pcm_s16le" => "pcm_s16le",
            _ => "aac",
        }
    }
}

/// `Number.parseInt`: leading whitespace, a sign and digits.
pub fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    digits[..end].parse::<i64>().ok().map(|n| sign * n)
}

/// a number the way javascript prints it in a template string.
fn js_number(value: f64) -> String {
    if value.fract() == 0.0 { format!("{}", value as i64) } else { format!("{value}") }
}

/// `transcode(input, output, command)`: fluent-ffmpeg at niceness 10, overwriting the output.
pub async fn transcode(input: &Path, output: &Path, command: &Command) -> anyhow::Result<()> {
    let partial = super::partial(output);
    let result = match passes(input, &partial, command).await {
        Ok(()) => tokio::fs::rename(&partial, output).await.map_err(Into::into),
        Err(error) => Err(error),
    };
    if result.is_err() {
        let _ = tokio::fs::remove_file(&partial).await;
    }
    result
}

async fn passes(input: &Path, output: &Path, command: &Command) -> anyhow::Result<()> {
    if !command.two_pass {
        return run(input, output, command, &[]).await;
    }
    let log = output.to_string_lossy().to_string();
    run(input, Path::new("/dev/null"), command, &["-pass", "1", "-passlogfile", &log, "-f", "null"]).await?;
    run(input, output, command, &["-pass", "2", "-passlogfile", &log]).await?;
    let _ = tokio::fs::remove_file(format!("{log}-0.log")).await;
    let _ = tokio::fs::remove_file(format!("{log}-0.log.mbtree")).await;
    Ok(())
}

async fn run(input: &Path, output: &Path, command: &Command, extra: &[&str]) -> anyhow::Result<()> {
    let mut process = tokio::process::Command::new("nice");
    process.arg("-n").arg("10").arg(ffmpeg_path()).arg("-y");
    process.args(&command.input_options).arg("-i").arg(input);
    process.args(&command.output_options).args(extra).arg(output);
    tracing::debug!("ffmpeg {:?}", process.as_std().get_args().collect::<Vec<_>>());
    let result = process.output().await?;
    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr);
        let tail: String =
            stderr.lines().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
        anyhow::bail!("ffmpeg exited with {}: {tail}", result.status);
    }
    Ok(())
}

/// fluent-ffmpeg's `FFMPEG_PATH`, else `ffmpeg` on the path.
pub fn ffmpeg_path() -> String {
    std::env::var("FFMPEG_PATH").unwrap_or_else(|_| "ffmpeg".into())
}

pub fn ffprobe_path() -> String {
    std::env::var("FFPROBE_PATH").unwrap_or_else(|_| "ffprobe".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> FfmpegConfig {
        serde_json::from_value(serde_json::json!({
            "crf": 23, "threads": 0, "preset": "ultrafast", "targetVideoCodec": "h264", "acceptedVideoCodecs": ["h264"],
            "targetAudioCodec": "aac", "acceptedAudioCodecs": ["aac", "mp3", "opus"], "acceptedContainers": ["mov", "ogg", "webm"],
            "targetResolution": "720", "maxBitrate": "0", "bframes": -1, "refs": 0, "gopSize": 0, "temporalAQ": false,
            "cqMode": "auto", "twoPass": false, "preferredHwDevice": "auto", "transcode": "required", "accel": "disabled",
            "accelDecode": true, "tonemap": "hable"
        }))
        .unwrap()
    }

    fn stream() -> VideoStream {
        serde_json::from_value(serde_json::json!({
            "index": 0, "height": 1080, "width": 1920, "codecName": "hevc", "frameCount": 100, "rotation": 0,
            "bitrate": 0, "pixelFormat": "yuv420p10le", "colorPrimaries": 9, "colorMatrix": 9, "colorTransfer": 16
        }))
        .unwrap()
    }

    #[test]
    fn builds_gallery_thumbnail_commands() {
        let command = Config::thumbnail(config(), 1440).command(Target::Video, &stream(), None, None);
        assert_eq!(command.input_options, ["-skip_frame", "nointra", "-sws_flags", "accurate_rnd+full_chroma_int"]);
        assert_eq!(
            command.output_options,
            [
                "-fps_mode",
                "vfr",
                "-frames:v",
                "1",
                "-update",
                "1",
                "-movflags",
                "faststart",
                "-fps_mode",
                "passthrough",
                "-v",
                "verbose",
                "-vf",
                r"fps=12:start_time=0:eof_action=pass:round=down,thumbnail=12,select=gt(scene\,0.1)-eq(prev_selected_n\,n)+isnan(prev_selected_n)+gt(n\,20),trim=end_frame=2,reverse,tonemapx=tonemap=hable:desat=0:p=bt709:t=bt709:m=bt709:r=pc:peak=100:format=yuv420p"
            ]
        );
    }

    #[test]
    fn builds_gallery_transcode_commands() {
        let command = Config::software(config()).unwrap().command(Target::All, &stream(), Some(1), None);
        assert_eq!(
            command.output_options,
            [
                "-c:v",
                "h264",
                "-c:a",
                "aac",
                "-map",
                "0:0",
                "-map_metadata",
                "-1",
                "-map",
                "0:1",
                "-ac",
                "2",
                "-preset",
                "ultrafast",
                "-crf",
                "23",
                "-movflags",
                "faststart",
                "-fps_mode",
                "passthrough",
                "-v",
                "verbose",
                "-vf",
                "scale=-2:720,tonemapx=tonemap=hable:desat=0:p=bt709:t=bt709:m=bt709:r=pc:peak=100:format=yuv420p"
            ]
        );
    }

    #[test]
    fn uploads_nv12_with_software_decoding() {
        let interfaces = VideoInterfaces { dri: vec!["renderD128".into()], mali: false };
        let filter = |accel: &str, resolution: &str, video: VideoStream| {
            let mut config = config();
            config.accel = accel.into();
            config.accel_decode = false;
            config.target_resolution = resolution.into();
            let options = Config::create(config, &interfaces).unwrap().command(Target::Video, &video, None, None);
            options.output_options.last().unwrap().clone()
        };
        let mut sdr = stream();
        sdr.pixel_format = "yuv420p".into();
        sdr.color_transfer = 1;
        let tonemap = "tonemapx=tonemap=hable:desat=0:p=bt709:t=bt709:m=bt709:r=pc:peak=100:format=nv12,hwupload=extra_hw_frames=64";
        assert_eq!(filter("vaapi", "original", sdr), "format=nv12,hwupload=extra_hw_frames=64");
        assert!(filter("vaapi", "720", stream()).starts_with(tonemap));
        assert!(filter("qsv", "720", stream()).starts_with(tonemap));
    }

    /// every case gallery's own command builder gave, run over mixed configs with immich
    /// v3.3's scaling of rotated videos and nv12 upload after software decoding, and imora's opencl hdr fixes.
    #[test]
    fn matches_gallery_commands() {
        use std::io::Read;
        let mut text = String::new();
        flate2::read::GzDecoder::new(&include_bytes!("ffmpeg-cases.json.gz")[..]).read_to_string(&mut text).unwrap();
        let cases: Vec<Value> = serde_json::from_str(&text).unwrap();
        let mut failures = Vec::new();
        for (i, case) in cases.iter().enumerate() {
            let config: FfmpegConfig = serde_json::from_value(case["config"].clone()).unwrap();
            let video: VideoStream = serde_json::from_value(case["video"].clone()).unwrap();
            let interfaces = VideoInterfaces {
                dri: serde_json::from_value(case["interfaces"]["dri"].clone()).unwrap(),
                mali: case["interfaces"]["mali"].as_bool().unwrap(),
            };
            let target = match case["target"].as_str().unwrap() {
                "ALL" => Target::All,
                "VIDEO" => Target::Video,
                _ => Target::Audio,
            };
            let got = match Config::create(config, &interfaces) {
                Ok(config) => {
                    let command = config.command(target, &video, case["audioIndex"].as_i64(), None);
                    serde_json::json!({ "inputOptions": command.input_options, "outputOptions": command.output_options, "twoPass": command.two_pass })
                }
                Err(error) => serde_json::json!({ "error": error.to_string() }),
            };
            let expected = case.get("result").cloned().unwrap_or_else(|| serde_json::json!({ "error": case["error"] }));
            if got != expected {
                failures.push(format!("case {i}: {}\n  gallery: {expected}\n  imora:   {got}", case["config"]));
            }
        }
        assert!(
            failures.is_empty(),
            "{} of {} differ, first:\n{}",
            failures.len(),
            cases.len(),
            failures.iter().take(3).cloned().collect::<Vec<_>>().join("\n")
        );
    }

    /// every case gallery's own builder gave for hls: tuned hls commands, output sizes and codec strings, with immich
    /// v3.3's scaling of rotated videos and nv12 upload after software decoding, and imora's opencl hdr fixes.
    #[test]
    fn matches_gallery_hls() {
        use std::io::Read;
        let mut text = String::new();
        flate2::read::GzDecoder::new(&include_bytes!("hls-cases.json.gz")[..]).read_to_string(&mut text).unwrap();
        let cases: Vec<Value> = serde_json::from_str(&text).unwrap();
        let mut failures = Vec::new();
        for (i, case) in cases.iter().enumerate() {
            let config: FfmpegConfig = serde_json::from_value(case["config"].clone()).unwrap();
            let video: VideoStream = serde_json::from_value(case["video"].clone()).unwrap();
            let interfaces = VideoInterfaces {
                dri: serde_json::from_value(case["interfaces"]["dri"].clone()).unwrap(),
                mali: false,
            };
            let tune = Tune {
                strict_gop: case["tune"]["strictGop"].as_bool().unwrap(),
                low_latency: case["tune"]["lowLatency"].as_bool().unwrap(),
            };
            let o = &case["options"];
            let options = HlsOptions {
                init_filename: o["initFilename"].as_str().unwrap().into(),
                input_path: o["inputPath"].as_str().unwrap().into(),
                packet_count: o["packetCount"].as_i64().unwrap(),
                playlist_filename: o["playlistFilename"].as_str().unwrap().into(),
                seek_seconds: o["seekSeconds"].as_f64().unwrap(),
                segment_duration: o["segmentDuration"].as_f64().unwrap(),
                segment_filename: o["segmentFilename"].as_str().unwrap().into(),
                start_segment: o["startSegment"].as_i64().unwrap(),
                target: if o["target"] == "ALL" { Target::All } else { Target::Video },
                time_base: o["timeBase"].as_f64().unwrap(),
                total_duration: o["totalDuration"].as_f64().unwrap(),
            };
            let got = match Config::create_tuned(config.clone(), &interfaces, tune) {
                Ok(built) => {
                    serde_json::json!({ "args": built.hls_command(&options, &video, case["audioIndex"].as_i64()) })
                }
                Err(error) => serde_json::json!({ "error": error.to_string() }),
            };
            let expected = match case.get("args") {
                Some(args) => serde_json::json!({ "args": args }),
                None => serde_json::json!({ "error": case["error"] }),
            };
            if got != expected {
                failures.push(format!("case {i}: {}\n  gallery: {expected}\n  imora:   {got}", case["config"]));
            }
            let size = &case["size"];
            let resolution = size["resolution"].as_i64().unwrap();
            let (width, height) = output_size(&video, resolution);
            let fps = size["fps"].as_f64().unwrap();
            let codec = codec_string(&config.target_video_codec, width, height, fps);
            let got = serde_json::json!({ "width": width, "height": height, "codec": codec.as_ref().ok(), "codecError": codec.as_ref().err().map(|e| e.to_string()) });
            let expected = serde_json::json!({ "width": size["width"], "height": size["height"], "codec": size.get("codec"), "codecError": size.get("codecError") });
            if got != expected {
                failures.push(format!("size {i}:\n  gallery: {expected}\n  imora:   {got}"));
            }
        }
        assert!(
            failures.is_empty(),
            "{} differ, first:\n{}",
            failures.len(),
            failures.iter().take(3).cloned().collect::<Vec<_>>().join("\n")
        );
    }
}
