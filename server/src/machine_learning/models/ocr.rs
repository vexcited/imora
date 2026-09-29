// `TextDetector` and `TextRecognizer`, paddle's pp-ocrv5 through rapidocr's files: a db detector
// over a lanczos resized image, then a ctc recognizer on each box cut out upright.

use anyhow::anyhow;
use serde_json::{Map, Value};

use super::{Payload, Produced};
use crate::machine_learning::{
    Settings,
    contours::{self, Canvas, RotatedRect},
    cv::{self, Interpolation, Mat},
    json::{self, Raw},
    np,
    pil::{self, Filter, Rgb},
    session::{Input, Session},
};

/// `np.float32(1.0 / 127.5)`, so `x * scale - 1` is `(x / 255 - 0.5) / 0.5`.
const SCALE: f32 = (1.0f64 / 127.5) as f32;
const THRESH: f32 = 0.3;
const MAX_CANDIDATES: usize = 1000;
const UNCLIP_RATIO: f64 = 1.6;
const MIN_SIZE: f64 = 3.0;
const REC_HEIGHT: usize = 48;
const REC_BASE_RATIO: f64 = 320.0 / 48.0;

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

/// `LangRec[model_name.split("__")[0]]`, chinese without a prefix.
pub fn language(name: &str) -> &'static str {
    match name.split_once("__").map(|(prefix, _)| prefix) {
        Some("EN") => "en",
        Some("LATIN") => "latin",
        Some("KOREAN") => "korean",
        Some("ESLAV") => "eslav",
        Some("TH") => "th",
        Some("EL") => "el",
        _ => "ch",
    }
}

fn option_f64(options: &Map<String, Value>, key: &str, default: f64) -> f64 {
    options.get(key).and_then(Value::as_f64).unwrap_or(default)
}

pub struct Detector {
    session: Session,
}

impl Detector {
    pub fn load(path: &std::path::Path, settings: &Settings) -> anyhow::Result<Self> {
        Ok(Self { session: Session::open(path, settings)? })
    }

    pub fn predict(&self, payload: &Payload, options: &Map<String, Value>) -> anyhow::Result<Produced> {
        let Payload::Image(image) = payload else {
            return Err(anyhow!("text detection needs an image"));
        };
        let max_resolution = option_f64(options, "maxResolution", 736.0);
        let min_score = option_f64(options, "minScore", 0.5);
        let fast = options.get("scoreMode").and_then(Value::as_str).unwrap_or("fast") == "fast";
        let (width, height) = (image.width, image.height);
        if width < 32 || height < 32 {
            return Ok(Produced::Texts(Texts::default()));
        }

        // `_transform`: the short side down to the max resolution, both sides to multiples of 32.
        let ratio = (max_resolution / width.min(height) as f64).min(1.0);
        let round32 = |v: f64| (((v / 32.0).round_ties_even() * 32.0) as i64).max(32) as usize;
        let (resize_w, resize_h) = (round32(width as f64 * ratio), round32(height as f64 * ratio));
        let resized = pil::resize(image, resize_w, resize_h, Filter::Lanczos);
        let plane = resize_w * resize_h;
        let mut blob = vec![0f32; plane * 3];
        for (i, pixel) in resized.data.chunks_exact(3).enumerate() {
            for c in 0..3 {
                // the reversed planes are the bgr swap.
                blob[(2 - c) * plane + i] = pixel[c] as f32 * SCALE - 1.0;
            }
        }
        let name = self.session.input_names[0].clone();
        let outputs = self.session.run(vec![(name, Input::F32(vec![1, 3, resize_h, resize_w], blob))])?;
        let output = outputs.first().ok_or_else(|| anyhow!("the text detector gave no output"))?;
        let (ph, pw) = match output.shape.as_slice() {
            [.., h, w] => (*h, *w),
            _ => return Err(anyhow!("unexpected text detector output")),
        };
        let (rows, cols) = (ph.min(resize_h), pw.min(resize_w));
        let mut probs = vec![0f32; rows * cols];
        for y in 0..rows {
            probs[y * cols..(y + 1) * cols].copy_from_slice(&output.data[y * pw..y * pw + cols]);
        }

        let (boxes, scores) = post_process(&probs, cols, rows, width, height, min_score, fast);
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
    batch_size: usize,
}

impl Recognizer {
    pub fn load(
        _name: &str,
        path: &std::path::Path,
        model_dir: &std::path::Path,
        settings: &Settings,
    ) -> anyhow::Result<Self> {
        let session = Session::open(path, settings)?;
        let lines = match session.metadata("character") {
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
        let batch_size = settings.max_batch_ocr.filter(|size| *size > 0).unwrap_or(6);
        Ok(Self { session, charset, batch_size })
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
        let name = self.session.input_names[0].clone();
        for chunk in order.chunks(self.batch_size) {
            let width = (REC_HEIGHT as f64 * REC_BASE_RATIO.max(ratios[chunk[chunk.len() - 1]])) as usize;
            let plane = REC_HEIGHT * width;
            let mut images = vec![0f32; chunk.len() * 3 * plane];
            for (i, &index) in chunk.iter().enumerate() {
                let (w, h, coeffs) = geometry[index];
                let crop = pil::perspective_bicubic(image, w as usize, h as usize, coeffs.map(|c| c as f64));
                let crop = if upright[index] { crop.rotate90() } else { crop };
                let resized_w = ((REC_HEIGHT as f64 * ratios[index]).ceil() as usize).min(width).max(1);
                let resized = cv::resize(&mat(&crop), resized_w, REC_HEIGHT, Interpolation::Linear);
                let base = i * 3 * plane;
                for y in 0..REC_HEIGHT {
                    for x in 0..resized_w {
                        let pixel = &resized.data[(y * resized_w + x) * 3..(y * resized_w + x) * 3 + 3];
                        for c in 0..3 {
                            images[base + c * plane + y * width + x] = pixel[2 - c] as f32 * SCALE - 1.0;
                        }
                    }
                }
            }
            let outputs =
                self.session.run(vec![(name.clone(), Input::F32(vec![chunk.len(), 3, REC_HEIGHT, width], images))])?;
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
fn greedy(outputs: &[crate::machine_learning::session::Output]) -> anyhow::Result<(Vec<i64>, Vec<f32>, usize)> {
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

fn mat(image: &Rgb) -> Mat {
    Mat { width: image.width, height: image.height, channels: 3, data: image.data.clone() }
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
    fn crop_geometry_matches_numpy() {
        let fixture: Value = serde_json::from_str(include_str!("../../../tests/ocr_solve.json")).unwrap();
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
