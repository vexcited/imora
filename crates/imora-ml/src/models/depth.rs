// the fork's `DepthEstimator` for spatial scene: a depth anything v2 network's disparity, normalised
// per photo into an 8 bit png, and the metrics the server decides from.

use anyhow::anyhow;
use base64::Engine;

use super::{Payload, Produced};
use crate::{
    Settings,
    json::Raw,
    np,
    pil::{self, Filter, Rgb},
    session::{self, Input, Policy, Session, Shape},
};

const PATCH: usize = 14;
const SHORT_SIDE: usize = 518;
const MAX_PATCHES: f64 = 160.0;
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];

/// `CANVASES` as height and width, in the order python's sets hand them out.
const CANVASES: [(usize, usize); 7] =
    [(518, 518), (686, 518), (518, 686), (770, 518), (518, 770), (518, 924), (924, 518)];

/// the canvases `compact` keeps, square and 4:3 both ways as most photos come: each one an
/// accelerator compiles holds its own memory, over a gigabyte on an integrated gpu.
const COMPACT: [(usize, usize); 3] = [(518, 518), (686, 518), (518, 686)];

/// a disparity step per pixel, on the normalised map, that counts as an occlusion edge.
const EDGE_STEP: f32 = 0.04;

pub const INT8_FILE: &str = "model_int8.onnx";
/// the models whose int8 copy runs on the cpu. the large one keeps fp32 everywhere.
const INT8_MODELS: [&str; 2] = ["depth-anything-v2-small", "distill-any-depth-small"];

/// the bits of a request's options the depth estimator is keyed by: `cpu`, then `canvases` compact.
pub const ON_CPU: u32 = 1;
pub const COMPACT_CANVASES: u32 = 2;

/// the accelerators `cpu` may leave: openvino builds a graph per canvas, each one taking gigabytes
/// while it compiles, where the int8 copy needs a few hundred. a gpu keeps its own.
const CPU_OVER: [&str; 2] = ["OpenVINOExecutionProvider", "CoreMLExecutionProvider"];

/// whether the int8 copy is the one loaded and downloaded, always on the cpu: a small model, as named
/// in the request, with the cpu as the first provider or asked for over an accelerator.
pub fn int8(name: &str, cpu: bool, settings: &Settings) -> anyhow::Result<bool> {
    session::init(settings)?;
    let first = session::providers(settings).first().copied().unwrap_or("CPUExecutionProvider");
    Ok(INT8_MODELS.contains(&name) && (first == "CPUExecutionProvider" || (cpu && CPU_OVER.contains(&first))))
}

pub struct Estimator {
    session: Session,
}

impl Estimator {
    pub fn load(path: &std::path::Path, int8: bool, compact: bool, settings: &Settings) -> anyhow::Result<Self> {
        let canvases: &[(usize, usize)] = if compact { &COMPACT } else { &CANVASES };
        let dims = canvases.iter().map(|&(h, w)| Shape { batch: 1, height: Some(h), width: Some(w) }).collect();
        let policy = Policy { dims, neural_engine: true };
        let session = if int8 {
            Session::open_as_is_on_cpu(path, policy, settings)?
        } else {
            Session::open_as_is(path, policy, settings)?
        };
        Ok(Self { session })
    }

    pub fn warm(&self) -> anyhow::Result<()> {
        self.session.warm()
    }

    /// `_input_size`: the nearest canvas on a provider with fixed shapes, else the photo's own aspect.
    fn input_size(&self, height: usize, width: usize) -> (usize, usize) {
        let canvases: Vec<(usize, usize)> =
            self.session.shapes.iter().filter_map(|shape| Some((shape.height?, shape.width?))).collect();
        if !canvases.is_empty() {
            let aspect = (width as f64 / height as f64).ln();
            let distance = |&(h, w): &(usize, usize)| ((w as f64 / h as f64).ln() - aspect).abs();
            let mut best = canvases[0];
            for canvas in &canvases[1..] {
                if distance(canvas) < distance(&best) {
                    best = *canvas;
                }
            }
            return best;
        }
        let scale = SHORT_SIDE as f64 / height.min(width) as f64;
        let snap = |side: usize| {
            ((side as f64 * scale / PATCH as f64).round_ties_even().clamp(8.0, MAX_PATCHES)) as usize * PATCH
        };
        (snap(height), snap(width))
    }

    pub fn predict(&self, payload: &Payload) -> anyhow::Result<Produced> {
        let Payload::Image(image) = payload else {
            return Err(anyhow!("depth estimation needs an image"));
        };
        let (height, width) = self.input_size(image.height, image.width);
        let graph = self.session.for_shape(Shape { batch: 1, height: Some(height), width: Some(width) })?;
        let blob = normalize(&pil::resize(image, width, height, Filter::Bicubic));
        let name = graph.input_names[0].clone();
        let output = graph.run(vec![(name, Input::F32(vec![1, 3, height, width], blob))])?;
        let raw = output.into_iter().next().ok_or_else(|| anyhow!("the depth model has no output"))?;
        let [rows, cols] = match raw.shape.as_slice() {
            [.., rows, cols] => [*rows, *cols],
            _ => return Err(anyhow!("the depth model's output is {:?}", raw.shape)),
        };
        let map = Map { width: cols, height: rows, data: normalise(&raw.data) };
        let pixels: Vec<u8> = map.data.iter().map(|v| (v * 255.0).round_ties_even() as u8).collect();
        let png = base64::engine::general_purpose::STANDARD.encode(png(cols, rows, &pixels));
        let metrics = map.metrics();
        Ok(Produced::Json(Raw::object(&[
            ("depth", Raw::string(&png)),
            ("width", Raw(cols.to_string())),
            ("height", Raw(rows.to_string())),
            ("boundarySharpness", Raw::f64(metrics.boundary_sharpness)),
            ("edgeDensity", Raw::f64(metrics.edge_density)),
            ("foregroundRatio", Raw::f64(metrics.foreground_ratio)),
            ("focus", Raw::f64(metrics.focus)),
        ])))
    }
}

/// `(x / 255 - mean) / std` in float32, as CHW.
fn normalize(image: &Rgb) -> Vec<f32> {
    let plane = image.width * image.height;
    let mut out = vec![0f32; plane * 3];
    for i in 0..plane {
        for c in 0..3 {
            out[c * plane + i] = (image.data[i * 3 + c] as f32 / 255.0 - MEAN[c]) / STD[c];
        }
    }
    out
}

/// `np.percentile`'s linear interpolation over sorted float32 values, in float64 like numpy's `_lerp`.
fn percentile(sorted: &[f32], q: f64) -> f64 {
    let last = sorted.len() - 1;
    let virtual_index = last as f64 * q;
    if virtual_index >= last as f64 {
        return sorted[last] as f64;
    }
    let previous = virtual_index.floor();
    let (a, b) = (sorted[previous as usize], sorted[previous as usize + 1]);
    let gamma = virtual_index - previous;
    let difference = (b - a) as f64;
    if gamma >= 0.5 { b as f64 - difference * (1.0 - gamma) } else { a as f64 + difference * gamma }
}

/// `_normalise`: relative depth has an unknown scale and shift, so it is stretched to 0..1 between
/// its 1st and 99th percentiles.
fn normalise(disparity: &[f32]) -> Vec<f32> {
    if disparity.is_empty() {
        return Vec::new();
    }
    let mut sorted = disparity.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    let (low, high) = (percentile(&sorted, 1.0 / 100.0), percentile(&sorted, 99.0 / 100.0));
    let span = high - low;
    let span = if 1e-6 > span { 1e-6 } else { span };
    disparity.iter().map(|&v| ((v as f64 - low) / span).clamp(0.0, 1.0) as f32).collect()
}

/// the 8 bit greyscale png opencv's `imencode` writes: every row sub filtered, zlib at its fastest
/// level with the rle strategy, in idat chunks of 8 KiB.
fn png(width: usize, height: usize, pixels: &[u8]) -> Vec<u8> {
    use zlib_rs::{DeflateConfig, Method, ReturnCode, Strategy, compress_bound, compress_slice};
    let mut filtered = Vec::with_capacity(height * (width + 1));
    for row in pixels.chunks_exact(width.max(1)) {
        filtered.push(1);
        filtered.push(row[0]);
        filtered.extend(row.windows(2).map(|pair| pair[1].wrapping_sub(pair[0])));
    }
    let config =
        DeflateConfig { level: 1, method: Method::Deflated, window_bits: 15, mem_level: 8, strategy: Strategy::Rle };
    let mut deflated = vec![0u8; compress_bound(filtered.len())];
    let (written, code) = compress_slice(&mut deflated, &filtered, config);
    debug_assert_eq!(code, ReturnCode::Ok);
    let length = written.len();
    deflated.truncate(length);

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend(kind);
        out.extend(data);
        let crc = crc32fast::hash(&out[start..]);
        out.extend(crc.to_be_bytes());
    };
    let mut header = Vec::with_capacity(13);
    header.extend((width as u32).to_be_bytes());
    header.extend((height as u32).to_be_bytes());
    header.extend([8, 0, 0, 0, 0]);
    chunk(b"IHDR", &header);
    for data in deflated.chunks(8192) {
        chunk(b"IDAT", data);
    }
    chunk(b"IEND", &[]);
    out
}

struct Metrics {
    boundary_sharpness: f64,
    edge_density: f64,
    foreground_ratio: f64,
    focus: f64,
}

/// a normalised disparity map, row major.
struct Map {
    width: usize,
    height: usize,
    data: Vec<f32>,
}

/// opencv's float vector width and whether its filters fuse the multiply, where gallery's wheel runs:
/// avx2's 8 lanes on x86, neon's 4 elsewhere. the lanes and the tails after them add in other orders.
#[cfg(target_arch = "x86_64")]
const LANES: usize = 8;
#[cfg(not(target_arch = "x86_64"))]
const LANES: usize = 4;
const FUSED: bool = cfg!(target_arch = "x86_64");

/// `BORDER_REFLECT_101`.
fn reflect(i: isize, n: usize) -> usize {
    let n = n as isize;
    if n == 1 {
        return 0;
    }
    let mut i = i;
    while i < 0 || i >= n {
        i = if i < 0 { -i } else { 2 * (n - 1) - i };
    }
    i as usize
}

impl Map {
    /// `cv2.Sobel(map, CV_32F, dx, dy, ksize=3) / 8`: the [-1, 0, 1] derivative along one axis and
    /// the [1, 2, 1] smoothing along the other, row filter first, as opencv's separable filters add.
    fn sobel(&self, dx: bool) -> Vec<f32> {
        let (w, h) = (self.width, self.height);
        let at = |x: isize, y: usize| self.data[y * w + reflect(x, w)];
        let lanes_end = w / LANES * LANES;
        let mut rows = vec![0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let (a, s, b) = (at(x as isize - 1, y), at(x as isize, y), at(x as isize + 1, y));
                rows[y * w + x] = if dx {
                    b - a
                } else if x < lanes_end {
                    if FUSED { (a + b) + 2.0 * s } else { ((a + b) + s) + s }
                } else if x < lanes_end + (w - lanes_end) / 2 * 2 {
                    (a + 2.0 * s) + b
                } else {
                    2.0 * s + (b + a)
                };
            }
        }
        let mut out = vec![0f32; w * h];
        for y in 0..h {
            let (above, below) = (reflect(y as isize - 1, h), reflect(y as isize + 1, h));
            for x in 0..w {
                let (a, s, b) = (rows[above * w + x], rows[y * w + x], rows[below * w + x]);
                let value = if !dx {
                    b - a
                } else if x < lanes_end {
                    if FUSED { (a + b) + 2.0 * s } else { ((a + b) + s) + s }
                } else {
                    (a + 2.0 * s) + b
                };
                out[y * w + x] = value / 8.0;
            }
        }
        out
    }

    /// `metrics`, on the normalised map so they ignore the model's scale and shift.
    fn metrics(&self) -> Metrics {
        let (w, h) = (self.width, self.height);
        let n = self.data.len();
        let as_u8: Vec<u8> = self.data.iter().map(|v| (v * 255.0) as u8).collect();
        let threshold = otsu(&as_u8);
        let foreground: Vec<bool> = as_u8.iter().map(|&v| v as f64 > threshold).collect();
        let count = foreground.iter().filter(|f| **f).count();
        let ratio = count as f64 / n as f64;

        let (gx, gy) = (self.sobel(true), self.sobel(false));
        let gradient: Vec<f32> = gx
            .iter()
            .zip(&gy)
            .map(|(&x, &y)| ((x as f64) * (x as f64) + (y as f64) * (y as f64)).sqrt() as f32)
            .collect();

        // `MORPH_GRADIENT` with a 3x3 square: a pixel whose neighbourhood holds both sides.
        let mut boundary = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let (mut any, mut all) = (false, true);
                for ny in y.saturating_sub(1)..(y + 2).min(h) {
                    for nx in x.saturating_sub(1)..(x + 2).min(w) {
                        any |= foreground[ny * w + nx];
                        all &= foreground[ny * w + nx];
                    }
                }
                if any && !all {
                    boundary.push(gradient[y * w + x]);
                }
            }
        }
        let edges = gradient.iter().filter(|&&g| g > EDGE_STEP).count();
        let focus = if 0.0 < ratio && ratio < 1.0 {
            let near: Vec<f32> = self.data.iter().zip(&foreground).filter(|(_, f)| **f).map(|(v, _)| *v).collect();
            mean(&near)
        } else {
            mean(&self.data)
        };
        Metrics {
            boundary_sharpness: median(&mut boundary) as f64,
            edge_density: edges as f64 / n as f64,
            foreground_ratio: ratio,
            focus: focus as f64,
        }
    }
}

/// `np.mean` of float32: numpy's pairwise sum, divided in float64 and cast back.
fn mean(values: &[f32]) -> f32 {
    (np::sum(values) as f64 / values.len() as f64) as f32
}

/// `np.median` of float32, 0 for none: the middle value, or the float32 mean of the middle two.
fn median(values: &mut [f32]) -> f32 {
    let n = values.len();
    if n == 0 {
        return 0.0;
    }
    values.sort_unstable_by(f32::total_cmp);
    if n % 2 == 1 { values[n / 2] } else { (values[n / 2 - 1] + values[n / 2]) / 2.0 }
}

/// `cv2.threshold(..., THRESH_OTSU)`'s threshold over an 8 bit image.
fn otsu(values: &[u8]) -> f64 {
    let mut histogram = [0u32; 256];
    for &v in values {
        histogram[v as usize] += 1;
    }
    let scale = 1.0 / values.len() as f64;
    let mut mu = 0.0;
    for (i, &count) in histogram.iter().enumerate() {
        mu += i as f64 * count as f64;
    }
    mu *= scale;
    let (mut mu1, mut q1, mut max_sigma, mut max_val) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for (i, &count) in histogram.iter().enumerate() {
        let p_i = count as f64 * scale;
        mu1 *= q1;
        q1 += p_i;
        let q2 = 1.0 - q1;
        let epsilon = f32::EPSILON as f64;
        if q1.min(q2) < epsilon || q1.max(q2) > 1.0 - epsilon {
            continue;
        }
        mu1 = (mu1 + i as f64 * p_i) / q1;
        let mu2 = (mu - q1 * mu1) / q2;
        let sigma = q1 * q2 * (mu1 - mu2) * (mu1 - mu2);
        if sigma > max_sigma {
            max_sigma = sigma;
            max_val = i as f64;
        }
    }
    max_val
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a near disc at 1 in front of a far plane at 0.1, one subject with a sharp outline.
    fn disc(height: usize, width: usize, radius: f64) -> Map {
        let mut data = vec![0.1f32; width * height];
        for y in 0..height {
            for x in 0..width {
                let (dy, dx) = (y as f64 - height as f64 / 2.0, x as f64 - width as f64 / 2.0);
                if dy * dy + dx * dx <= radius * radius {
                    data[y * width + x] = 1.0;
                }
            }
        }
        Map { width, height, data }
    }

    #[test]
    fn sharp_subject_scores_high() {
        let metrics = disc(518, 686, 150.0).metrics();
        assert!(metrics.boundary_sharpness > 0.1);
        let expected = std::f64::consts::PI * 150.0 * 150.0 / (518.0 * 686.0);
        assert!((metrics.foreground_ratio - expected).abs() < expected * 0.05);
        assert!((metrics.focus - 1.0).abs() < 1e-6);
    }

    #[test]
    fn flat_scenes_score_low() {
        let ramp = Map { width: 686, height: 518, data: (0..518 * 686).map(|i| (i / 686) as f32 / 517.0).collect() };
        let empty = Map { width: 686, height: 518, data: vec![0.0; 518 * 686] };
        for map in [ramp, empty] {
            let metrics = map.metrics();
            assert!(metrics.boundary_sharpness < 0.01);
            assert!(metrics.edge_density < 0.001);
        }
    }

    #[test]
    fn normalises_between_the_percentiles() {
        let raw: Vec<f32> = (0..1000).map(|i| i as f32 * 7.3 + 2.0).collect();
        let map = normalise(&raw);
        assert_eq!(map[0], 0.0);
        assert_eq!(map[999], 1.0);
        assert!(map.iter().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn writes_a_png_that_inflates_back() {
        let (width, height) = (37, 5);
        let pixels: Vec<u8> = (0..width * height).map(|i| (i * 7 % 256) as u8).collect();
        let png = png(width, height, &pixels);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
        let idat = &png[33 + 8..png.len() - 12 - 4];
        let mut raw = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(idat), &mut raw).unwrap();
        for y in 0..height {
            let row = &raw[y * (width + 1)..(y + 1) * (width + 1)];
            assert_eq!(row[0], 1);
            let mut previous = 0u8;
            for x in 0..width {
                previous = previous.wrapping_add(row[x + 1]);
                assert_eq!(previous, pixels[y * width + x]);
            }
        }
    }

    #[test]
    fn reflects_like_opencv() {
        assert_eq!(reflect(-1, 5), 1);
        assert_eq!(reflect(5, 5), 3);
        assert_eq!(reflect(2, 5), 2);
    }
}
