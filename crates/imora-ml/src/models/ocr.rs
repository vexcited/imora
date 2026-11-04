// `TextDetector` and `TextRecognizer`, paddle's pp-ocrv5 as immich exports it: a db detector
// over a lanczos resized image, then a ctc recognizer on each box cut out upright.

use anyhow::anyhow;
use serde_json::{Map, Value};

use super::{Payload, Produced};
use crate::{
    Settings,
    contours::{self, Canvas, RotatedRect},
    cv::{self, Interpolation, View},
    json::{self, Raw},
    np,
    pil::{self, Filter, Rgb},
    session::{self, Input, Policy, Session, Shape},
};

/// `np.float32(1.0 / 127.5)`, so `x * scale - 1` is `(x / 255 - 0.5) / 0.5`.
const SCALE: f32 = (1.0f64 / 127.5) as f32;
const THRESH: f32 = 0.3;
const MAX_CANDIDATES: usize = 1000;
const UNCLIP_RATIO: f64 = 1.6;
const MIN_SIZE: f64 = 3.0;
const REC_HEIGHT: usize = 48;
/// `OCR_DETECTION_RATIOS` and `OCR_RECOGNITION_WIDTHS` of immich's model exports.
const DETECTION_RATIOS: [f64; 4] = [1.0, 4.0 / 3.0, 3.0 / 2.0, 2.0];
const RECOGNITION_WIDTHS: [usize; 6] = [224, 320, 448, 640, 1280, 2048];

/// `ocr_canvases`: the canvases a detector is compiled for at a resolution, each ratio both ways.
fn canvases(size: usize) -> Vec<Shape> {
    let mut found: Vec<Shape> = Vec::new();
    for ratio in DETECTION_RATIOS {
        let long = (ratio * size as f64 / 32.0).ceil() as usize * 32;
        for (height, width) in [(long, size), (size, long)] {
            let shape = Shape { batch: 1, height: Some(height), width: Some(width) };
            if !found.contains(&shape) {
                found.push(shape);
            }
        }
    }
    found
}

/// `_canvas_size`: the graph only takes sides divisible by 32, so up, where the short side the transform
/// rounds to always fits.
pub fn canvas_size(max_resolution: u32) -> u32 {
    max_resolution.div_ceil(32) * 32
}

/// `_round32`: python's `round`, to the nearest even on ties.
fn round32(value: f64) -> usize {
    (((value / 32.0).round_ties_even() * 32.0) as i64).max(0) as usize
}

/// `TextDetectionOutput`: four corner boxes in reading order, with their scores.
#[derive(Clone, Debug, Default)]
pub struct Texts {
    pub boxes: Vec<[[f32; 2]; 4]>,
    pub scores: Vec<f32>,
}

impl Texts {
    pub fn json(&self) -> Raw {
        let boxes = Raw::array(self.boxes.iter().map(|b| Raw::array(b.iter().map(|p| Raw(json::f32_array(p))))));
        Raw::object(&[("boxes", boxes), ("scores", Raw(json::f32_array(&self.scores)))])
    }
}

fn option_f64(options: &Map<String, Value>, key: &str, default: f64) -> f64 {
    options.get(key).and_then(Value::as_f64).unwrap_or(default)
}

pub struct Detector {
    session: Session,
}

impl Detector {
    /// one detector per resolution, every canvas it may be handed pinned on the providers that pin.
    pub fn load(path: &std::path::Path, max_resolution: u32, settings: &Settings) -> anyhow::Result<Self> {
        let dims = canvases(canvas_size(max_resolution) as usize);
        Ok(Self { session: Session::open(path, Policy { dims, neural_engine: false }, 2, settings)? })
    }

    pub fn warm(&self) -> anyhow::Result<()> {
        self.session.warm()
    }

    /// `_canvas`: the compiled canvas that shrinks the content least, then the smallest.
    fn canvas(&self, height: usize, width: usize) -> (usize, usize) {
        let mut best: Option<((usize, usize), f64, usize)> = None;
        for shape in &self.session.shapes {
            let (Some(ch), Some(cw)) = (shape.height, shape.width) else { continue };
            let scale = (ch as f64 / height as f64).min(cw as f64 / width as f64).min(1.0);
            let better = match best {
                None => true,
                Some((_, s, area)) => -scale < -s || (-scale == -s && ch * cw < area),
            };
            if better {
                best = Some(((ch, cw), scale, ch * cw));
            }
        }
        best.map_or((height, width), |(canvas, _, _)| canvas)
    }

    pub fn predict(&self, payload: &Payload, options: &Map<String, Value>) -> anyhow::Result<Produced> {
        let Payload::Image(image) = payload else {
            return Err(anyhow!("text detection needs an image"));
        };
        let max_resolution = option_f64(options, "maxResolution", 736.0);
        let min_score = option_f64(options, "minScore", 0.5);
        let (width, height) = (image.width, image.height);
        if width < 32 || height < 32 {
            return Ok(Produced::Texts(Texts::default()));
        }

        // `_transform`: the short side down to the max resolution, both sides to multiples of 32, then
        // onto the canvas compiled for it, shrunk again when that canvas is smaller.
        let ratio = (max_resolution / width.min(height) as f64).min(1.0);
        let (content_h, content_w) = (round32(height as f64 * ratio).max(32), round32(width as f64 * ratio).max(32));
        let (canvas_h, canvas_w) = self.canvas(content_h, content_w);
        let graph = self.session.for_shape(Shape { batch: 1, height: Some(canvas_h), width: Some(canvas_w) })?;
        let scale = (canvas_h as f64 / content_h as f64).min(canvas_w as f64 / content_w as f64).min(1.0);
        let content_h = round32(content_h as f64 * scale).max(32).min(canvas_h);
        let content_w = round32(content_w as f64 * scale).max(32).min(canvas_w);
        let resized = pil::resize(image, content_w, content_h, Filter::Lanczos);
        let name = graph.input_names[0].clone();
        let input = if graph.normalizes_input {
            let mut canvas = vec![0u8; canvas_h * canvas_w * 3];
            for y in 0..content_h {
                canvas[y * canvas_w * 3..(y * canvas_w + content_w) * 3]
                    .copy_from_slice(&resized.data[y * content_w * 3..(y + 1) * content_w * 3]);
            }
            Input::U8(vec![1, canvas_h, canvas_w, 3], canvas)
        } else {
            let plane = canvas_h * canvas_w;
            // -1 is what the graph would have made of a black pixel.
            let mut blob = vec![-1f32; plane * 3];
            for y in 0..content_h {
                for x in 0..content_w {
                    let pixel = &resized.data[(y * content_w + x) * 3..(y * content_w + x) * 3 + 3];
                    for c in 0..3 {
                        // the reversed planes are the bgr swap.
                        blob[(2 - c) * plane + y * canvas_w + x] = pixel[c] as f32 * SCALE - 1.0;
                    }
                }
            }
            Input::F32(vec![1, 3, canvas_h, canvas_w], blob)
        };
        let outputs = graph.run(vec![(name, input)])?;
        let output = outputs.first().ok_or_else(|| anyhow!("the text detector gave no output"))?;
        let (ph, pw) = match output.shape.as_slice() {
            [.., h, w] => (*h, *w),
            _ => return Err(anyhow!("unexpected text detector output")),
        };
        let (rows, cols) = (ph.min(content_h), pw.min(content_w));
        let mut probs = vec![0f32; rows * cols];
        for y in 0..rows {
            probs[y * cols..(y + 1) * cols].copy_from_slice(&output.data[y * pw..y * pw + cols]);
        }

        let (boxes, scores) = post_process(&probs, cols, rows, width, height, min_score, true);
        if boxes.is_empty() {
            return Ok(Produced::Texts(Texts::default()));
        }
        let order = reading_order(&boxes);
        Ok(Produced::Texts(Texts {
            boxes: order.iter().map(|&i| boxes[i]).collect(),
            scores: order.iter().map(|&i| scores[i]).collect(),
        }))
    }
}

/// `DBPostProcess.__call__` with a threshold of 0.3, 1000 candidates, an unclip ratio of 1.6 and
/// dilation.
fn post_process(
    probs: &[f32],
    width: usize,
    height: usize,
    dest_width: usize,
    dest_height: usize,
    box_thresh: f64,
    fast: bool,
) -> (Vec<[[f32; 2]; 4]>, Vec<f32>) {
    let mask: Vec<u8> = probs.iter().map(|p| (*p > THRESH) as u8).collect();
    let mask = contours::dilate_2x2(&mask, width, height);
    let found = contours::find_contours(&mask, width, height);

    // `boxes_from_bitmap`.
    let (mut boxes, mut scores) = (Vec::new(), Vec::new());
    for contour in found.iter().take(MAX_CANDIDATES) {
        let rect = contours::min_area_rect(contour);
        if (rect.size[0] as f64).min(rect.size[1] as f64) < MIN_SIZE {
            continue;
        }
        let score = if fast {
            let points = contours::box_points(&rect);
            box_score(probs, width, height, &points.map(|p| [p[0] as f64, p[1] as f64]), |p| [p[0] as i32, p[1] as i32])
        } else {
            let points: Vec<[f64; 2]> = contour.iter().map(|p| [p[0] as f64, p[1] as f64]).collect();
            box_score(probs, width, height, &points, |p| [p[0] as i32, p[1] as i32])
        };
        if box_thresh > score {
            continue;
        }
        let (unclipped, side) = unclip(&rect);
        if side < MIN_SIZE + 2.0 {
            continue;
        }
        boxes.push(unclipped);
        scores.push(score as f32);
    }
    if boxes.is_empty() {
        return (boxes, scores);
    }
    let (sx, sy) = (dest_width as f64 / width as f64, dest_height as f64 / height as f64);
    for points in &mut boxes {
        for p in points.iter_mut() {
            p[0] = np::clip(((p[0] as f64 * sx) as f32).round_ties_even(), 0.0, dest_width as f32);
            p[1] = np::clip(((p[1] as f64 * sy) as f32).round_ties_even(), 0.0, dest_height as f32);
        }
    }

    // `filter_det_res`: clockwise from the top left, inside the image, and at least 4 pixels a side.
    let (max_x, max_y) = ((dest_width - 1) as f32, (dest_height - 1) as f32);
    let (mut kept, mut kept_scores) = (Vec::new(), Vec::new());
    for (points, score) in boxes.iter().zip(&scores) {
        let mut ordered = order_points_clockwise(points);
        for p in ordered.iter_mut() {
            p[0] = np::clip(p[0], 0.0, max_x);
            p[1] = np::clip(p[1], 0.0, max_y);
        }
        let side = |a: [f32; 2], b: [f32; 2]| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            dx * dx + dy * dy
        };
        if side(ordered[0], ordered[1]).min(side(ordered[0], ordered[3])) >= 16.0 {
            kept.push(ordered);
            kept_scores.push(*score);
        }
    }
    (kept, kept_scores)
}

/// `box_score`: the mean probability inside the polygon, from `fillPoly` and `cv2.mean`.
fn box_score(
    probs: &[f32],
    width: usize,
    height: usize,
    points: &[[f64; 2]],
    to_int: impl Fn([f64; 2]) -> [i32; 2],
) -> f64 {
    let span = |values: &mut dyn Iterator<Item = f64>, limit: usize| {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for v in values {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        let clamp = |v: f64| (v as i64).clamp(0, limit as i64 - 1) as usize;
        (clamp(lo.floor()), clamp(hi.ceil()))
    };
    let (xmin, xmax) = span(&mut points.iter().map(|p| p[0]), width);
    let (ymin, ymax) = span(&mut points.iter().map(|p| p[1]), height);
    let (mw, mh) = (xmax - xmin + 1, ymax - ymin + 1);
    let mut mask = vec![0u8; mw * mh];
    let polygon: Vec<[i32; 2]> = points.iter().map(|p| to_int(*p)).collect();
    Canvas { data: &mut mask, width: mw, height: mh }.fill_poly(&polygon, 1, [-(xmin as i32), -(ymin as i32)]);
    let mut values = Vec::with_capacity(mw * mh);
    for y in ymin..=ymax {
        values.extend_from_slice(&probs[y * width + xmin..=y * width + xmax]);
    }
    contours::mean_masked(&values, &mask)
}

/// `unclip`: the min area rect grown on every side, and its short side.
fn unclip(rect: &RotatedRect) -> ([[f32; 2]; 4], f64) {
    let (width, height) = (rect.size[0] as f64, rect.size[1] as f64);
    let grow = width * height * UNCLIP_RATIO / (width + height);
    let grown =
        RotatedRect { center: rect.center, size: [(width + grow) as f32, (height + grow) as f32], angle: rect.angle };
    (contours::box_points(&grown), width.min(height) + grow)
}

/// `order_points_clockwise`: the two leftmost points by numpy's argsort, each side's pair by y.
fn order_points_clockwise(points: &[[f32; 2]; 4]) -> [[f32; 2]; 4] {
    let order = np::argsort4(points.map(|p| p[0]));
    let by_x = order.map(|i| points[i]);
    let split =
        |first: [f32; 2], second: [f32; 2]| if first[1] > second[1] { (second, first) } else { (first, second) };
    let (left_top, left_bottom) = split(by_x[0], by_x[1]);
    let (right_top, right_bottom) = split(by_x[2], by_x[3]);
    [left_top, right_top, right_bottom, left_bottom]
}

/// `reading_order`: top to bottom, then left to right within a line, lines 10 pixels apart.
fn reading_order(boxes: &[[[f32; 2]; 4]]) -> Vec<usize> {
    let mut y_order: Vec<usize> = (0..boxes.len()).collect();
    y_order.sort_by(|&a, &b| boxes[a][0][1].partial_cmp(&boxes[b][0][1]).unwrap_or(std::cmp::Ordering::Equal));
    let mut lines = vec![0i32; boxes.len()];
    for k in 1..y_order.len() {
        let step = boxes[y_order[k]][0][1] - boxes[y_order[k - 1]][0][1] >= 10.0;
        lines[k] = lines[k - 1] + step as i32;
    }
    let keys: Vec<f64> =
        y_order.iter().enumerate().map(|(k, &i)| lines[k] as f64 * 1e6 + boxes[i][0][0] as f64).collect();
    let mut positions: Vec<usize> = (0..y_order.len()).collect();
    positions.sort_by(|&a, &b| keys[a].partial_cmp(&keys[b]).unwrap_or(std::cmp::Ordering::Equal));
    positions.into_iter().map(|p| y_order[p]).collect()
}

pub struct Recognizer {
    session: Session,
    charset: Vec<String>,
    /// the widths it was compiled for, narrowest first: none where it takes any.
    widths: Vec<usize>,
}

impl Recognizer {
    pub fn load(
        _name: &str,
        path: &std::path::Path,
        model_dir: &std::path::Path,
        settings: &Settings,
    ) -> anyhow::Result<Self> {
        let sizes = session::batches(settings.max_batch_ocr);
        let dims = RECOGNITION_WIDTHS
            .iter()
            .flat_map(|width| sizes.iter().map(|batch| Shape { batch: *batch, height: None, width: Some(*width) }))
            .collect();
        let session = Session::open(path, Policy { dims, neural_engine: false }, 2, settings)?;
        let lines = match session.first()?.metadata("character") {
            Some(character) => np::splitlines(&character),
            None => {
                let file = model_dir.join("charset.txt");
                let text = std::fs::read_to_string(&file)
                    .map_err(|_| anyhow!("Recognition charset not found: {}", file.display()))?;
                np::splitlines(&text)
            }
        };
        // pp-ocr's ctc labels: the blank first, a space last.
        let mut charset = vec![String::new()];
        charset.extend(lines);
        charset.push(" ".into());
        let mut widths: Vec<usize> = session.shapes.iter().filter_map(|shape| shape.width).collect();
        widths.sort_unstable();
        widths.dedup();
        Ok(Self { session, charset, widths })
    }

    pub fn warm(&self) -> anyhow::Result<()> {
        self.session.warm()
    }

    /// `_width`: the narrowest compiled width the line fits, or room past the text in proportion to
    /// it where any width goes, as the recognizer reads a line worse without.
    fn width(&self, width: usize) -> usize {
        if self.widths.is_empty() {
            let (narrowest, widest) = (RECOGNITION_WIDTHS[0], RECOGNITION_WIDTHS[RECOGNITION_WIDTHS.len() - 1]);
            return widest.min(narrowest.max((width as f64 * 1.25).ceil() as usize));
        }
        let index = self.widths.partition_point(|w| *w < width);
        self.widths[index.min(self.widths.len() - 1)]
    }

    pub fn predict(&self, payload: &Payload, texts: &Texts, options: &Map<String, Value>) -> anyhow::Result<Produced> {
        let Payload::Image(image) = payload else {
            return Err(anyhow!("text recognition needs an image"));
        };
        let min_score = option_f64(options, "minScore", 0.9) as f32;
        if texts.boxes.is_empty() {
            let empty = || Raw("[]".into());
            return Ok(Produced::Json(Raw::object(&[
                ("box", empty()),
                ("boxScore", empty()),
                ("text", empty()),
                ("textScore", empty()),
            ])));
        }

        // `_crop_geometry`: each box's upright size, and the perspective that maps it there.
        let geometry: Vec<(i32, i32, [f32; 8])> = texts.boxes.iter().map(crop_geometry).collect();
        let upright: Vec<bool> = geometry.iter().map(|(w, h, _)| h * 2 >= w * 3).collect();
        let ratios: Vec<f64> = geometry
            .iter()
            .zip(&upright)
            .map(|((w, h, _), up)| if *up { *h as f64 / *w as f64 } else { *w as f64 / *h as f64 })
            .collect();
        // similar widths share a batch, ties ordered like numpy's simd argsort: a tie on a batch edge
        // decides which crop gets the wider padding.
        let order = np::argsort_f64(&ratios);

        let mut text_list = vec![String::new(); order.len()];
        let mut score_list = vec![0f32; order.len()];
        let mut start = 0;
        for size in session::runs(order.len(), &self.session.batches) {
            let chunk = &order[start..start + size];
            start += size;
            let width = self.width((REC_HEIGHT as f64 * ratios[chunk[chunk.len() - 1]]) as usize);
            let graph = self.session.for_shape(Shape { batch: chunk.len(), height: None, width: Some(width) })?;
            let plane = REC_HEIGHT * width;
            let raw = graph.normalizes_input;
            // the pad the crop is read against, 127 for raw pixels and zeros once normalized.
            let mut pixels = if raw { vec![127u8; chunk.len() * 3 * plane] } else { Vec::new() };
            let mut images = if raw { Vec::new() } else { vec![0f32; chunk.len() * 3 * plane] };
            for (i, &index) in chunk.iter().enumerate() {
                let (w, h, coeffs) = geometry[index];
                let crop = pil::perspective_bicubic(image, w as usize, h as usize, coeffs.map(|c| c as f64));
                let crop = if upright[index] { crop.rotate90() } else { crop };
                let resized_w = ((REC_HEIGHT as f64 * ratios[index]).ceil() as usize).min(width).max(1);
                let resized = cv::resize(&mat(&crop), resized_w, REC_HEIGHT, Interpolation::Linear);
                let base = i * 3 * plane;
                for y in 0..REC_HEIGHT {
                    if raw {
                        let row = base + y * width * 3;
                        pixels[row..row + resized_w * 3]
                            .copy_from_slice(&resized.data[y * resized_w * 3..(y + 1) * resized_w * 3]);
                        continue;
                    }
                    for x in 0..resized_w {
                        let pixel = &resized.data[(y * resized_w + x) * 3..(y * resized_w + x) * 3 + 3];
                        for c in 0..3 {
                            images[base + c * plane + y * width + x] = pixel[2 - c] as f32 * SCALE - 1.0;
                        }
                    }
                }
            }
            let input = if raw {
                Input::U8(vec![chunk.len(), REC_HEIGHT, width, 3], pixels)
            } else {
                Input::F32(vec![chunk.len(), 3, REC_HEIGHT, width], images)
            };
            let outputs = graph.run(vec![(graph.input_names[0].clone(), input)])?;
            let (indices, probs, steps) = greedy(&outputs)?;
            for (i, &index) in chunk.iter().enumerate() {
                let row = &indices[i * steps..(i + 1) * steps];
                let row_probs = &probs[i * steps..(i + 1) * steps];
                let (text, score) = self.decode(row, row_probs);
                text_list[index] = text;
                score_list[index] = score;
            }
        }

        let (image_w, image_h) = (image.width as f32, image.height as f32);
        let mut boxes = Vec::new();
        let (mut kept_texts, mut box_scores, mut text_scores) = (Vec::new(), Vec::new(), Vec::new());
        for (i, points) in texts.boxes.iter().enumerate() {
            if score_list[i] > min_score {
                for p in points {
                    boxes.push(p[0] / image_w);
                    boxes.push(p[1] / image_h);
                }
                kept_texts.push(Raw::string(&text_list[i]));
                box_scores.push(texts.scores[i]);
                text_scores.push(score_list[i]);
            }
        }
        Ok(Produced::Json(Raw::object(&[
            ("box", Raw(json::f32_array(&boxes))),
            ("text", Raw::array(kept_texts)),
            ("boxScore", Raw(json::f32_array(&box_scores))),
            ("textScore", Raw(json::f32_array(&text_scores))),
        ])))
    }

    /// `CtcDecoder.decode`: repeats and blanks dropped, the score the mean kept probability.
    fn decode(&self, indices: &[i64], probs: &[f32]) -> (String, f32) {
        let mut text = String::new();
        let mut kept = vec![0f32; indices.len()];
        let mut count = 0usize;
        for t in 0..indices.len() {
            let keep = (t == 0 || indices[t] != indices[t - 1]) && indices[t] != 0;
            if keep {
                kept[t] = probs[t];
                count += 1;
                if let Some(character) = self.charset.get(indices[t] as usize) {
                    text.push_str(character);
                }
            }
        }
        // a float32 sum divided by an int64 count goes through float64.
        let score = (np::sum(&kept) as f64 / count.max(1) as f64) as f32;
        (text, score)
    }
}

/// `greedy`: an in-graph argmax gives indices and probabilities, raw logits get one here.
fn greedy(outputs: &[crate::session::Output]) -> anyhow::Result<(Vec<i64>, Vec<f32>, usize)> {
    if outputs.len() == 2 {
        let indices = outputs[0].ints.clone().unwrap_or_else(|| outputs[0].data.iter().map(|v| *v as i64).collect());
        let steps = *outputs[0].shape.get(1).unwrap_or(&indices.len());
        return Ok((indices, outputs[1].data.clone(), steps));
    }
    let output = outputs.first().ok_or_else(|| anyhow!("the text recognizer gave no output"))?;
    let [batch, steps, classes] = output.shape[..] else {
        return Err(anyhow!("unexpected text recognizer output"));
    };
    let (mut indices, mut probs) = (Vec::with_capacity(batch * steps), Vec::with_capacity(batch * steps));
    for row in output.data.chunks_exact(classes) {
        let (mut best, mut value) = (0usize, row[0]);
        for (i, v) in row.iter().enumerate().skip(1) {
            if *v > value {
                best = i;
                value = *v;
            }
        }
        indices.push(best as i64);
        probs.push(value);
    }
    Ok((indices, probs, steps))
}

fn mat(image: &Rgb) -> View<'_> {
    View { width: image.width, height: image.height, channels: 3, data: &image.data }
}

fn norm(a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    (dx * dx + dy * dy).sqrt()
}

/// `_crop_geometry` for one box: the crop's size, and `_get_perspective_transform` from the
/// upright corners onto the box, solved in float32.
fn crop_geometry(points: &[[f32; 2]; 4]) -> (i32, i32, [f32; 8]) {
    let (a, b) = perspective_system(points);
    let (width, height) = crop_size(points);
    (width, height, np::solve(a, b))
}

fn crop_size(points: &[[f32; 2]; 4]) -> (i32, i32) {
    let width = norm(points[1], points[0]).max(norm(points[2], points[3])) as i32;
    let height = norm(points[0], points[3]).max(norm(points[1], points[2])) as i32;
    (width, height)
}

/// the eight equations of `_get_perspective_transform`, with `h22` fixed at 1.
fn perspective_system(points: &[[f32; 2]; 4]) -> ([[f32; 8]; 8], [f32; 8]) {
    let (width, height) = crop_size(points);
    let (w, h) = (width as f32, height as f32);
    let src = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
    let mut a = [[0f32; 8]; 8];
    let mut b = [0f32; 8];
    for k in 0..4 {
        let ([x, y], [u, v]) = (src[k], points[k]);
        a[2 * k] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y];
        b[2 * k] = u;
        a[2 * k + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y];
        b[2 * k + 1] = v;
    }
    (a, b)
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    #[test]
    fn det_rounds_its_canvases_up_to_a_multiple_of_32() {
        for (max_resolution, size) in [(736, 736), (1000, 1024), (1080, 1088)] {
            assert_eq!(super::canvas_size(max_resolution), size);
            let canvases = super::canvases(super::canvas_size(max_resolution) as usize);
            assert!(!canvases.is_empty());
            for shape in canvases {
                assert!(shape.height.unwrap() % 32 == 0 && shape.width.unwrap() % 32 == 0);
            }
        }
    }

    #[test]
    fn det_resolutions_in_one_32_band_share_a_graph() {
        let graph: Vec<u32> = [1080, 1088, 1089].into_iter().map(super::canvas_size).collect();
        assert_eq!(graph[0], graph[1]);
        assert_ne!(graph[1], graph[2]);
    }

    #[test]
    fn crop_geometry_matches_numpy() {
        let fixture: Value = serde_json::from_str(include_str!("../../tests/ocr_solve.json")).unwrap();
        let (mut same, mut total, mut worst) = (0, 0, 0u32);
        for (i, points) in fixture["boxes"].as_array().unwrap().iter().enumerate() {
            let points: Vec<[f32; 2]> = points
                .as_array()
                .unwrap()
                .iter()
                .map(|p| [p[0].as_f64().unwrap() as f32, p[1].as_f64().unwrap() as f32])
                .collect();
            let (w, h, coeffs) = super::crop_geometry(&[points[0], points[1], points[2], points[3]]);
            assert_eq!(w as i64, fixture["widths"][i].as_i64().unwrap());
            assert_eq!(h as i64, fixture["heights"][i].as_i64().unwrap());
            let expected: Vec<u32> =
                fixture["coeffs"][i].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u32).collect();
            total += 1;
            let ulps = coeffs
                .iter()
                .zip(&expected)
                .map(|(a, b)| (a.to_bits() as i64 - *b as i64).unsigned_abs() as u32)
                .max()
                .unwrap();
            worst = worst.max(ulps);
            if ulps == 0 {
                same += 1;
            }
        }
        assert_eq!(same, total, "perspective coefficients: {same} of {total} identical, worst {worst} ulps");
    }
}
