//! gallery's `MediaRepository.probe` over fluent-ffmpeg's ffprobe parsing, and the fork's
//! `probePackets` keyframe scan.

use std::{collections::HashMap, path::Path, sync::LazyLock};

use regex::Regex;

use super::ffmpeg::ffprobe_path;
use imora_js as js;

/// a value of fluent-ffmpeg's parsed output: unsigned numbers become numbers, the rest stays text.
#[derive(Clone, Debug)]
enum Field {
    Number(f64),
    Text(String),
}

impl Field {
    fn text(&self) -> String {
        match self {
            Field::Number(n) => js::number_to_string(*n),
            Field::Text(s) => s.clone(),
        }
    }
}

type Block = HashMap<String, Field>;

static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9]+(\.[0-9]+)?$").unwrap());
static KEY_VALUE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([^=]+)=(.*)$").unwrap());

struct Parsed {
    streams: Vec<(Block, Block)>,
    format: Block,
}

/// `parseFfprobeOutput`: nested sections like side data flatten into their stream, later keys win.
fn parse_output(out: &str) -> Parsed {
    let mut lines = out.split(['\r', '\n']).filter(|line| !line.is_empty());
    let parse_block = |lines: &mut dyn Iterator<Item = &str>, name: &str| {
        let mut data = Block::new();
        for line in &mut *lines {
            if line.to_lowercase() == format!("[/{name}]") {
                break;
            }
            if line.starts_with('[') {
                continue;
            }
            if let Some(caps) = KEY_VALUE.captures(line) {
                let (key, value) = (caps[1].to_string(), caps[2].to_string());
                let field = if !key.starts_with("TAG:") && NUMBER.is_match(&value) {
                    Field::Number(value.parse().unwrap_or(f64::NAN))
                } else {
                    Field::Text(value)
                };
                data.insert(key, field);
            }
        }
        data
    };
    let mut parsed = Parsed { streams: Vec::new(), format: Block::new() };
    while let Some(line) = lines.next() {
        let lower = line.to_lowercase();
        if lower.starts_with("[stream") {
            let mut stream = parse_block(&mut lines, "stream");
            // legacy `DISPOSITION:x` keys move to `disposition`.
            let mut disposition = Block::new();
            for key in stream.keys().filter(|k| k.starts_with("DISPOSITION:")).cloned().collect::<Vec<_>>() {
                let value = stream.remove(&key).expect("key");
                disposition.insert(key["DISPOSITION:".len()..].to_string(), value);
            }
            parsed.streams.push((stream, disposition));
        } else if lower.starts_with("[chapter") {
            parse_block(&mut lines, "chapter");
        } else if lower == "[format]" {
            parsed.format = parse_block(&mut lines, "format");
        }
    }
    parsed
}

/// javascript `Number.parseInt(String(value))`.
fn js_parse_int(value: Option<&Field>) -> Option<i64> {
    let text = value?.text();
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let digits: String = digits.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<i64>().ok().map(|n| sign * n)
}

/// `this.parseInt`, 0 for anything unparsable.
fn parse_int(value: Option<&Field>) -> i64 {
    js_parse_int(value).unwrap_or(0)
}

/// javascript `Number.parseFloat(String(value)) || 0`.
fn parse_float(value: Option<&Field>) -> f64 {
    let Some(value) = value else { return 0.0 };
    if let Field::Number(n) = value {
        return *n;
    }
    static FLOAT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?").unwrap());
    let text = value.text();
    let n = FLOAT.find(text.trim_start()).and_then(|m| m.as_str().parse::<f64>().ok()).unwrap_or(0.0);
    if n.is_nan() { 0.0 } else { n }
}

/// `parseRational`, `{ num, den }` when both are truthy numbers.
fn parse_rational(value: Option<&Field>) -> Option<(f64, f64)> {
    let text = value?.text();
    if text.is_empty() {
        return None;
    }
    let mut parts = text.split('/').map(js_number);
    let num = parts.next().unwrap_or(f64::NAN);
    let den = parts.next().unwrap_or(1.0);
    (num != 0.0 && !num.is_nan() && den != 0.0 && !den.is_nan()).then_some((num, den))
}

/// javascript `Number(text)`.
fn js_number(text: &str) -> f64 {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return 0.0;
    }
    trimmed.parse().unwrap_or(f64::NAN)
}

/// lodash `upperFirst(camelCase(value.toLowerCase()))`, words are runs of letters or digits.
fn pascal_case(value: &str) -> String {
    let lower = value.to_lowercase();
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut digits = false;
    for c in lower.chars() {
        let is_digit = c.is_ascii_digit();
        if c.is_alphanumeric() {
            if !current.is_empty() && is_digit != digits {
                words.push(std::mem::take(&mut current));
            }
            digits = is_digit;
            current.push(c);
        } else if !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
        .iter()
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or(String::new(), |first| first.to_uppercase().chain(chars).collect())
        })
        .collect()
}

fn lookup(table: &[(&str, i64)], value: Option<&Field>) -> Option<i64> {
    let text = value?.text();
    if text.is_empty() {
        return None;
    }
    let key = pascal_case(&text);
    table.iter().find(|(name, _)| *name == key).map(|(_, v)| *v)
}

const COLOR_PRIMARIES: &[(&str, i64)] = &[
    ("Reserved", 0),
    ("Bt709", 1),
    ("Unknown", 2),
    ("Bt470M", 4),
    ("Bt470Bg", 5),
    ("Smpte170M", 6),
    ("Smpte240M", 7),
    ("Film", 8),
    ("Bt2020", 9),
    ("Smpte428", 10),
    ("Smpte431", 11),
    ("Smpte432", 12),
    ("Ebu3213", 22),
];
const COLOR_TRANSFER: &[(&str, i64)] = &[
    ("Reserved", 0),
    ("Bt709", 1),
    ("Unknown", 2),
    ("Bt470M", 4),
    ("Bt470Bg", 5),
    ("Smpte170M", 6),
    ("Smpte240M", 7),
    ("Linear", 8),
    ("Log100", 9),
    ("Log316", 10),
    ("Iec6196624", 11),
    ("Bt1361E", 12),
    ("Iec6196621", 13),
    ("Bt202010", 14),
    ("Bt202012", 15),
    ("Smpte2084", 16),
    ("Smpte428", 17),
    ("AribStdB67", 18),
];
const COLOR_MATRIX: &[(&str, i64)] = &[
    ("Gbr", 0),
    ("Bt709", 1),
    ("Unknown", 2),
    ("Reserved", 3),
    ("Fcc", 4),
    ("Bt470Bg", 5),
    ("Smpte170M", 6),
    ("Smpte240M", 7),
    ("Ycgco", 8),
    ("Bt2020Nc", 9),
    ("Bt2020C", 10),
    ("Smpte2085", 11),
    ("ChromaDerivedNc", 12),
    ("ChromaDerivedC", 13),
    ("Ictcp", 14),
];
const H264_PROFILE: &[(&str, i64)] = &[
    ("ConstrainedBaseline", 66),
    ("Baseline", 66),
    ("Main", 77),
    ("Extended", 88),
    ("ConstrainedHigh", 100),
    ("ProgressiveHigh", 100),
    ("High", 100),
    ("High10", 110),
    ("High422", 122),
    ("High444Predictive", 244),
];
const HEVC_PROFILE: &[(&str, i64)] = &[("Main", 1), ("Main10", 2), ("MainStillPicture", 3), ("Rext", 4)];
const AV1_PROFILE: &[(&str, i64)] = &[("Main", 0), ("High", 1), ("Professional", 2)];
const AAC_PROFILE: &[(&str, i64)] = &[
    ("Main", 1),
    ("Lc", 2),
    ("Ssr", 3),
    ("Ltp", 4),
    ("HeAac", 5),
    ("Ld", 23),
    ("HeAacv2", 29),
    ("Eld", 39),
    ("XheAac", 42),
];

#[derive(Clone, Debug)]
pub struct ProbedVideo {
    pub index: i64,
    pub height: i64,
    pub width: i64,
    pub codec_name: Option<String>,
    pub profile: Option<i64>,
    pub level: Option<i64>,
    pub frame_count: i64,
    pub frame_rate: Option<f64>,
    pub time_base: Option<f64>,
    pub rotation: i64,
    pub bitrate: i64,
    pub pixel_format: String,
    pub color_primaries: i64,
    pub color_matrix: i64,
    pub color_transfer: i64,
    pub dv_profile: Option<i64>,
    pub dv_level: Option<i64>,
    pub dv_bl_signal_compatibility_id: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct ProbedAudio {
    pub index: i64,
    pub codec_name: Option<String>,
    pub profile: Option<i64>,
    pub bitrate: i64,
}

#[derive(Clone, Debug)]
pub struct ProbedFormat {
    pub format_name: Option<String>,
    pub format_long_name: Option<String>,
    pub duration: f64,
    // gallery's `probe` keeps it, nothing reads it yet.
    #[allow(dead_code)]
    pub bitrate: i64,
}

#[derive(Clone, Debug)]
pub struct VideoInfo {
    pub format: ProbedFormat,
    pub video_streams: Vec<ProbedVideo>,
    pub audio_streams: Vec<ProbedAudio>,
}

fn text_of(block: &Block, key: &str) -> Option<String> {
    block.get(key).map(Field::text)
}

/// javascript truthiness of a parsed value.
fn truthy(field: &Field) -> bool {
    match field {
        Field::Number(n) => *n != 0.0 && !n.is_nan(),
        Field::Text(t) => !t.is_empty(),
    }
}

/// `compareStreams`: default streams first, then higher bitrate.
fn compare(a: &(Block, Block), b: &(Block, Block)) -> std::cmp::Ordering {
    let default = |s: &(Block, Block)| s.1.get("default").map_or(0, |f| parse_int(Some(f)));
    let d = default(b) - default(a);
    if d != 0 {
        return d.cmp(&0);
    }
    (parse_int(b.0.get("bit_rate")) - parse_int(a.0.get("bit_rate"))).cmp(&0)
}

/// `mediaRepository.probe(input)`.
pub async fn probe(input: &Path) -> anyhow::Result<VideoInfo> {
    let output = tokio::process::Command::new(ffprobe_path())
        .args(["-show_streams", "-show_format"])
        .arg(input)
        .kill_on_drop(true)
        .output()
        .await?;
    if !output.status.success() {
        anyhow::bail!(
            "ffprobe exited with code {:?}\n{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let parsed = parse_output(&String::from_utf8_lossy(&output.stdout));
    let format = ProbedFormat {
        format_name: text_of(&parsed.format, "format_name"),
        format_long_name: text_of(&parsed.format, "format_long_name"),
        duration: parse_float(parsed.format.get("duration")),
        bitrate: parse_int(parsed.format.get("bit_rate")),
    };

    let codec_type = |s: &(Block, Block)| text_of(&s.0, "codec_type");
    let mut videos: Vec<_> = parsed
        .streams
        .iter()
        .filter(|s| codec_type(s).as_deref() == Some("video") && !s.1.get("attached_pic").is_some_and(truthy))
        .cloned()
        .collect();
    videos.sort_by(compare);
    let video_streams = videos
        .iter()
        .map(|(stream, _)| {
            let height = parse_int(stream.get("height"));
            let dar = text_of(stream, "display_aspect_ratio").and_then(|dar| {
                let mut parts = dar.split(':').map(js_number);
                let (w, h) = (parts.next()?, parts.next()?);
                (w != 0.0 && !w.is_nan() && h != 0.0 && !h.is_nan()).then(|| w / h)
            });
            let codec = text_of(stream, "codec_name");
            let profile_table = match codec.as_deref() {
                Some("h264") => Some(H264_PROFILE),
                Some("h265" | "hevc") => Some(HEVC_PROFILE),
                Some("av1") => Some(AV1_PROFILE),
                _ => None,
            };
            let frame_rate_field = stream.get("avg_frame_rate").or_else(|| stream.get("r_frame_rate"));
            ProbedVideo {
                index: parse_int(stream.get("index")),
                height,
                width: match dar {
                    Some(dar) => js::round(height as f64 * dar) as i64,
                    None => parse_int(stream.get("width")),
                },
                codec_name: if codec.as_deref() == Some("h265") { Some("hevc".into()) } else { codec.clone() },
                profile: profile_table.and_then(|table| lookup(table, stream.get("profile"))),
                level: js_parse_int(stream.get("level")),
                frame_count: parse_int(stream.get("nb_frames")),
                frame_rate: parse_rational(frame_rate_field).map(|(num, den)| num / den),
                time_base: parse_rational(stream.get("time_base")).map(|(_, den)| den),
                rotation: parse_int(stream.get("rotation")),
                bitrate: parse_int(stream.get("bit_rate")),
                pixel_format: text_of(stream, "pix_fmt").filter(|p| !p.is_empty()).unwrap_or_else(|| "yuv420p".into()),
                color_primaries: lookup(COLOR_PRIMARIES, stream.get("color_primaries")).unwrap_or(2),
                color_matrix: lookup(COLOR_MATRIX, stream.get("color_space")).unwrap_or(2),
                color_transfer: lookup(COLOR_TRANSFER, stream.get("color_transfer")).unwrap_or(2),
                dv_profile: js_parse_int(stream.get("dv_profile")),
                dv_level: js_parse_int(stream.get("dv_level")),
                dv_bl_signal_compatibility_id: js_parse_int(stream.get("dv_bl_signal_compatibility_id")),
            }
        })
        .collect();

    // iphones flag their apac spatial audio as the default stream, ffmpeg can't decode it and the aac one follows.
    let mut audios: Vec<_> = parsed
        .streams
        .iter()
        .filter(|s| {
            codec_type(s).as_deref() == Some("audio") && text_of(&s.0, "codec_name").as_deref() != Some("unknown")
        })
        .cloned()
        .collect();
    audios.sort_by(compare);
    let audio_streams = audios
        .iter()
        .map(|(stream, _)| {
            let codec = text_of(stream, "codec_name");
            ProbedAudio {
                index: parse_int(stream.get("index")),
                profile: if codec.as_deref() == Some("aac") {
                    lookup(AAC_PROFILE, stream.get("profile"))
                } else {
                    None
                },
                codec_name: codec,
                bitrate: parse_int(stream.get("bit_rate")),
            }
        })
        .collect();
    Ok(VideoInfo { format, video_streams, audio_streams })
}

#[derive(Clone, Debug)]
pub struct Packets {
    pub total_duration: i64,
    pub packet_count: i64,
    pub output_frames: i64,
    pub keyframe_pts: Vec<i64>,
    pub keyframe_acc_duration: Vec<i64>,
    pub keyframe_own_duration: Vec<i64>,
}

/// `probePackets(input, streamIndex)`.
pub async fn probe_packets(input: &Path, stream_index: i64) -> anyhow::Result<Option<Packets>> {
    let output = tokio::process::Command::new(ffprobe_path())
        .args([
            "-v",
            "error",
            "-select_streams",
            &stream_index.to_string(),
            "-show_entries",
            "packet=pts,duration,flags",
            "-of",
            "csv=p=0",
        ])
        .arg(input)
        .kill_on_drop(true)
        .output()
        .await?;
    if !output.status.success() {
        anyhow::bail!(
            "ffprobe exited with code {}: {}",
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let mut total = 0i64;
    let (mut pts_list, mut acc, mut own) = (Vec::new(), Vec::new(), Vec::new());
    let mut post_discard: Vec<(i64, i64)> = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).split('\n') {
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(3, ',');
        let pts = js_parse_int(parts.next().map(|s| Field::Text(s.into())).as_ref());
        let duration = js_parse_int(parts.next().map(|s| Field::Text(s.into())).as_ref());
        let flags = parts.next().unwrap_or("");
        let (Some(pts), Some(duration)) = (pts, duration) else { continue };
        if flags.is_empty() {
            continue;
        }
        total += duration;
        let flags: Vec<char> = flags.chars().collect();
        if flags.get(1) != Some(&'D') {
            post_discard.push((pts, duration));
        }
        if flags.first() == Some(&'K') {
            pts_list.push(pts);
            acc.push(total);
            own.push(duration);
        }
    }
    if post_discard.is_empty() {
        return Ok(None);
    }
    let slots_per_tick = post_discard.len() as f64 / total as f64;
    Ok(Some(Packets {
        total_duration: total,
        packet_count: post_discard.len() as i64,
        output_frames: cfr_output_frames(&mut post_discard, slots_per_tick),
        keyframe_pts: pts_list,
        keyframe_acc_duration: acc,
        keyframe_own_duration: own,
    }))
}

/// `cfrOutputFrames`, ffmpeg's constant frame rate output count from packet timing.
fn cfr_output_frames(packets: &mut [(i64, i64)], slots_per_tick: f64) -> i64 {
    packets.sort_by_key(|p| p.0);
    let first = packets[0].0;
    let mut output = 0f64;
    let mut next_pts = 0f64;
    let mut history = [0f64; 3];
    for &(pts, duration) in packets.iter() {
        let sync = (pts - first) as f64 * slots_per_tick;
        let duration = duration as f64 * slots_per_tick;
        let mut delta0 = sync - next_pts;
        let delta = delta0 + duration;
        if delta0 < 0.0 && delta > 0.0 {
            delta0 = 0.0;
        }
        let (mut nb, mut nb_prev) = (1f64, 0f64);
        if delta < -1.1 {
            nb = 0.0;
        } else if delta > 1.1 {
            nb = js::round(delta);
            if delta0 > 1.1 {
                nb_prev = js::round(delta0 - 0.6);
            }
        }
        output += nb;
        next_pts += nb;
        history = [nb_prev, history[0], history[1]];
    }
    history.sort_by(f64::total_cmp);
    (output + history[1]) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pascal_cases_like_lodash() {
        assert_eq!(pascal_case("smpte170m"), "Smpte170M");
        assert_eq!(pascal_case("arib-std-b67"), "AribStdB67");
        assert_eq!(pascal_case("iec61966-2-4"), "Iec6196624");
        assert_eq!(pascal_case("Main 10"), "Main10");
        assert_eq!(pascal_case("HE-AACv2"), "HeAacv2");
        assert_eq!(pascal_case("High 4:4:4 Predictive"), "High444Predictive");
    }

    #[test]
    fn parses_ffprobe_text_like_fluent_ffmpeg() {
        let out = "[STREAM]\nindex=0\ncodec_type=video\nrotation=0\nDISPOSITION:default=1\n[SIDE_DATA]\nrotation=-90\n[/SIDE_DATA]\n[/STREAM]\n[FORMAT]\nduration=1.5\n[/FORMAT]\n";
        let parsed = parse_output(out);
        let (stream, disposition) = &parsed.streams[0];
        assert_eq!(parse_int(stream.get("rotation")), -90);
        assert_eq!(parse_int(disposition.get("default")), 1);
        assert_eq!(parse_float(parsed.format.get("duration")), 1.5);
    }
}
