// `FaceDetector` and `FaceRecognizer`, the fused insightface models: an scrfd detector over a
// letterboxed 640 pixel square, then arcface on faces aligned to the 112 pixel template.

use anyhow::anyhow;
use serde_json::{Map, Value};

use super::{Payload, Produced};
use crate::machine_learning::{
    Settings,
    cv::{self, Interpolation, Mat},
    json::{self, Raw},
    pil::Rgb,
    session::{Input, Session},
};

const DET_SIZE: usize = 640;
const ALIGNED_SIZE: usize = 112;
const DET_STRIDES: [usize; 3] = [8, 16, 32];
const ANCHORS_PER_CELL: usize = 2;
const ARCFACE_DST: [[f32; 2]; 5] =
    [[38.2946, 51.6963], [73.5318, 51.5014], [56.0252, 71.7366], [41.5493, 92.3655], [70.7299, 92.2041]];

/// `FaceDetectionOutput`: rounded boxes, scores and five landmarks per face.
#[derive(Clone, Debug)]
pub struct Faces {
    pub boxes: Vec<[f32; 4]>,
    pub scores: Vec<f32>,
    pub landmarks: Vec<[[f32; 2]; 5]>,
}

impl Faces {
    pub fn json(&self) -> Raw {
        let boxes = Raw::array(self.boxes.iter().map(|b| Raw(json::f32_array(b))));
        let scores = Raw(json::f32_array(&self.scores));
        let landmarks =
            Raw::array(self.landmarks.iter().map(|face| Raw::array(face.iter().map(|p| Raw(json::f32_array(p))))));
        Raw::object(&[("boxes", boxes), ("scores", scores), ("landmarks", landmarks)])
    }
}

fn mat(image: &Rgb) -> Mat {
    Mat { width: image.width, height: image.height, channels: 3, data: image.data.clone() }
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
            return Err(anyhow!("face detection needs an image"));
        };
        let min_score =
            options.get("minScore").and_then(Value::as_f64).ok_or_else(|| anyhow!("missing minScore"))? as f32;

        // `letterbox`: the long side to 640 at the top left of a black square.
        let (height, width) = (image.height, image.width);
        let (new_height, new_width) = if height > width {
            (DET_SIZE, (DET_SIZE as f64 * width as f64 / height as f64) as usize)
        } else {
            ((DET_SIZE as f64 * height as f64 / width as f64) as usize, DET_SIZE)
        };
        let resized = cv::resize(&mat(image), new_width, new_height, Interpolation::Linear);
        let scale = new_height as f64 / height as f64;
        let plane = DET_SIZE * DET_SIZE;
        let mut blob = vec![0f32; plane * 3];
        // `normalize(canvas, mean=127.5, std=128)` over the padded canvas.
        let (inv, shift) = (1.0f32 / 128.0, 127.5f32 / 128.0);
        for y in 0..DET_SIZE {
            for x in 0..DET_SIZE {
                for c in 0..3 {
                    let v = if y < new_height && x < new_width { resized.data[(y * new_width + x) * 3 + c] } else { 0 };
                    blob[c * plane + y * DET_SIZE + x] = v as f32 * inv - shift;
                }
            }
        }
        let name = self.session.input_names[0].clone();
        let heads = self.session.run(vec![(name, Input::F32(vec![1, 3, DET_SIZE, DET_SIZE], blob))])?;
        if heads.len() < 9 {
            return Err(anyhow!("the detector has {} outputs, not 9", heads.len()));
        }

        // `decode_scrfd`: anchors at every cell, twice, per stride.
        let scale32 = scale as f32;
        let (mut boxes, mut scores, mut landmarks): (Vec<[f32; 4]>, Vec<f32>, Vec<[[f32; 2]; 5]>) =
            (vec![], vec![], vec![]);
        for (level, &stride) in DET_STRIDES.iter().enumerate() {
            let cells = DET_SIZE / stride;
            let (s, d, o) = (&heads[level].data, &heads[level + 3].data, &heads[level + 6].data);
            let count = cells * cells * ANCHORS_PER_CELL;
            let st = stride as f32;
            for i in 0..count {
                let cell = i / ANCHORS_PER_CELL;
                let (cx, cy) = ((cell % cells) as f32 * st, (cell / cells) as f32 * st);
                let score = s[i];
                if score < min_score {
                    continue;
                }
                let dist = [d[i * 4] * st, d[i * 4 + 1] * st, d[i * 4 + 2] * st, d[i * 4 + 3] * st];
                let bbox = [cx - dist[0], cy - dist[1], cx + dist[2], cy + dist[3]];
                boxes.push(bbox.map(|v| v / scale32));
                scores.push(score);
                let mut kps = [[0f32; 2]; 5];
                for (k, point) in kps.iter_mut().enumerate() {
                    point[0] = (cx + o[i * 10 + k * 2] * st) / scale32;
                    point[1] = (cy + o[i * 10 + k * 2 + 1] * st) / scale32;
                }
                landmarks.push(kps);
            }
        }

        // `nms`: opencv's over `[x, y, width, height]`.
        let wh: Vec<[f64; 4]> =
            boxes.iter().map(|b| [b[0] as f64, b[1] as f64, (b[2] - b[0]) as f64, (b[3] - b[1]) as f64]).collect();
        let keep = cv::nms_boxes(&wh, &scores, 0.0, 0.4);
        Ok(Produced::Faces(Faces {
            boxes: keep.iter().map(|&i| boxes[i].map(|v| v.round_ties_even())).collect(),
            scores: keep.iter().map(|&i| scores[i]).collect(),
            landmarks: keep.iter().map(|&i| landmarks[i]).collect(),
        }))
    }
}

/// `umeyama`: the similarity taking the landmarks onto the arcface template, in float32 the way
/// numpy computes it: sums in order, products chained through fused multiply adds like openblas.
pub fn umeyama(src: &[[f32; 2]; 5]) -> [f64; 6] {
    let n = 5.0f32;
    let mean = |pts: &[[f32; 2]; 5]| {
        let mut m = [0f32; 2];
        for p in pts {
            m[0] += p[0];
            m[1] += p[1];
        }
        [m[0] / n, m[1] / n]
    };
    let (sm, dm) = (mean(src), mean(&ARCFACE_DST));
    let sc: Vec<[f32; 2]> = src.iter().map(|p| [p[0] - sm[0], p[1] - sm[1]]).collect();
    let dc: Vec<[f32; 2]> = ARCFACE_DST.iter().map(|p| [p[0] - dm[0], p[1] - dm[1]]).collect();
    // `dst_c.T @ src_c / len(src)`, sgemm.
    let mut cov = [[0f32; 2]; 2];
    for (i, row) in cov.iter_mut().enumerate() {
        for (j, value) in row.iter_mut().enumerate() {
            let mut acc = 0f32;
            for k in 0..5 {
                acc = dc[k][i].mul_add(sc[k][j], acc);
            }
            *value = acc / n;
        }
    }
    // `np.linalg.svd` in float32, the singular vectors equal to lapack's up to paired signs.
    let (u, sigma, vt) = svd2([[cov[0][0] as f64, cov[0][1] as f64], [cov[1][0] as f64, cov[1][1] as f64]]);
    let u = u.map(|r| r.map(|v| v as f32 as f64));
    let vt = vt.map(|r| r.map(|v| v as f32 as f64));
    let sigma = sigma.map(|v| v as f32 as f64);
    // `np.diag([1.0, d])` is float64, so everything after it is too, dgemm chained through fmas.
    let mm = |a: [[f64; 2]; 2], b: [[f64; 2]; 2]| {
        let mut c = [[0f64; 2]; 2];
        for i in 0..2 {
            for j in 0..2 {
                c[i][j] = a[i][1].mul_add(b[1][j], a[i][0] * b[0][j]);
            }
        }
        c
    };
    let uvt = mm(u, vt);
    let det = uvt[0][0] * uvt[1][1] - uvt[0][1] * uvt[1][0];
    let d = if det > 0.0 {
        1.0f64
    } else if det < 0.0 {
        -1.0
    } else {
        0.0
    };
    let rotation = mm(mm(u, [[1.0, 0.0], [0.0, d]]), vt);
    // `(src_c**2).sum()`, numpy's pairwise float32 sum over the ten squares.
    let r: Vec<f32> = sc.iter().flat_map(|p| [p[0] * p[0], p[1] * p[1]]).collect();
    let mut var = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
    var += r[8];
    var += r[9];
    let trace = sigma[0].mul_add(1.0, 0.0) + sigma[1] * d;
    let scale = trace / var as f64 * 5.0;
    let scaled = rotation.map(|row| row.map(|v| scale * v));
    // `scale * rotation @ src_mean`, dgemv.
    let (smx, smy) = (sm[0] as f64, sm[1] as f64);
    let moved = [scaled[0][1].mul_add(smy, scaled[0][0] * smx), scaled[1][1].mul_add(smy, scaled[1][0] * smx)];
    let (tx, ty) = (dm[0] as f64 - moved[0], dm[1] as f64 - moved[1]);
    // `np.hstack(..., dtype=np.float32)`.
    [scaled[0][0], scaled[0][1], tx, scaled[1][0], scaled[1][1], ty].map(|v| v as f32 as f64)
}

fn mul2(a: [[f64; 2]; 2], b: [[f64; 2]; 2]) -> [[f64; 2]; 2] {
    [
        [a[0][0] * b[0][0] + a[0][1] * b[1][0], a[0][0] * b[0][1] + a[0][1] * b[1][1]],
        [a[1][0] * b[0][0] + a[1][1] * b[1][0], a[1][0] * b[0][1] + a[1][1] * b[1][1]],
    ]
}

fn det2(a: [[f64; 2]; 2]) -> f64 {
    a[0][0] * a[1][1] - a[0][1] * a[1][0]
}

/// the singular value decomposition of a 2x2 matrix, singular values descending like lapack.
fn svd2(a: [[f64; 2]; 2]) -> ([[f64; 2]; 2], [f64; 2], [[f64; 2]; 2]) {
    // eigen decomposition of aᵀa gives v and the squared singular values.
    let ata = [
        [a[0][0] * a[0][0] + a[1][0] * a[1][0], a[0][0] * a[0][1] + a[1][0] * a[1][1]],
        [a[0][0] * a[0][1] + a[1][0] * a[1][1], a[0][1] * a[0][1] + a[1][1] * a[1][1]],
    ];
    let theta = 0.5 * (2.0 * ata[0][1]).atan2(ata[0][0] - ata[1][1]);
    let (c, s) = (theta.cos(), theta.sin());
    let mut v = [[c, -s], [s, c]];
    let av0 = [a[0][0] * v[0][0] + a[0][1] * v[1][0], a[1][0] * v[0][0] + a[1][1] * v[1][0]];
    let av1 = [a[0][0] * v[0][1] + a[0][1] * v[1][1], a[1][0] * v[0][1] + a[1][1] * v[1][1]];
    let mut s0 = (av0[0] * av0[0] + av0[1] * av0[1]).sqrt();
    let mut s1 = (av1[0] * av1[0] + av1[1] * av1[1]).sqrt();
    let (mut u0, mut u1) = (av0, av1);
    if s1 > s0 {
        std::mem::swap(&mut s0, &mut s1);
        std::mem::swap(&mut u0, &mut u1);
        v = [[v[0][1], v[0][0]], [v[1][1], v[1][0]]];
    }
    let u0 = if s0 > 0.0 { [u0[0] / s0, u0[1] / s0] } else { [1.0, 0.0] };
    let u1 = if s1 > 0.0 { [u1[0] / s1, u1[1] / s1] } else { [-u0[1], u0[0]] };
    let u = [[u0[0], u1[0]], [u0[1], u1[1]]];
    let vt = [[v[0][0], v[1][0]], [v[0][1], v[1][1]]];
    (u, [s0, s1], vt)
}

pub struct Recognizer {
    session: Session,
    batch_size: Option<usize>,
}

impl Recognizer {
    pub fn load(path: &std::path::Path, settings: &Settings) -> anyhow::Result<Self> {
        let session = Session::open(path, settings)?;
        // `_batch_size_default`: one at a time on openvino and migraphx, the whole list otherwise.
        let batch_size = settings.max_batch_facial_recognition.or(if session.has_openvino() { Some(1) } else { None });
        Ok(Self { session, batch_size })
    }

    pub fn predict(&self, payload: &Payload, faces: &Faces) -> anyhow::Result<Produced> {
        if faces.boxes.is_empty() {
            return Ok(Produced::Recognized(Vec::new()));
        }
        let Payload::Image(image) = payload else {
            return Err(anyhow!("face recognition needs an image"));
        };
        let source = mat(image);
        let plane = ALIGNED_SIZE * ALIGNED_SIZE;
        let mut crops = Vec::with_capacity(faces.landmarks.len() * plane * 3);
        // python divides in double, numpy then narrows the scalar to float32.
        let (inv, shift) = ((1.0f64 / 127.5) as f32, 1.0f32);
        for kps in &faces.landmarks {
            let aligned = cv::warp_affine(&source, umeyama(kps), ALIGNED_SIZE, ALIGNED_SIZE);
            for c in 0..3 {
                for i in 0..plane {
                    crops.push(aligned.data[i * 3 + c] as f32 * inv - shift);
                }
            }
        }
        let count = faces.landmarks.len();
        let name = self.session.input_names[0].clone();
        // a fixed batch dimension runs one crop at a time.
        let fixed = self.session.input_shapes.first().and_then(|s| s.first()).is_some_and(|d| *d > 0);
        let chunk = match self.batch_size {
            Some(size) => size.max(1),
            None if fixed => 1,
            None => count,
        };
        let mut embeddings: Vec<Vec<f32>> = Vec::with_capacity(count);
        for start in (0..count).step_by(chunk) {
            let n = chunk.min(count - start);
            let data = crops[start * plane * 3..(start + n) * plane * 3].to_vec();
            let out =
                self.session.run(vec![(name.clone(), Input::F32(vec![n, 3, ALIGNED_SIZE, ALIGNED_SIZE], data))])?;
            let first = out.into_iter().next().ok_or_else(|| anyhow!("no output"))?;
            let width = first.data.len() / n;
            embeddings.extend(first.data.chunks(width).map(<[f32]>::to_vec));
        }
        Ok(Produced::Recognized(
            faces
                .boxes
                .iter()
                .zip(&embeddings)
                .zip(&faces.scores)
                .map(|((b, embedding), score)| {
                    Raw::object(&[
                        (
                            "boundingBox",
                            Raw::object(&[
                                ("x1", Raw::f32(b[0])),
                                ("y1", Raw::f32(b[1])),
                                ("x2", Raw::f32(b[2])),
                                ("y2", Raw::f32(b[3])),
                            ]),
                        ),
                        ("embedding", Raw::string(&json::f32_array(embedding))),
                        ("score", Raw::f32(*score)),
                    ])
                })
                .collect(),
        ))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn umeyama_matches_numpy() {
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("../../../tests/umeyama.json")).expect("fixture");
        let (mut same, mut total) = (0, 0);
        for case in cases.as_array().expect("cases") {
            let bits: Vec<u32> = case["kps"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|p| p.as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u32))
                .collect();
            let mut kps = [[0f32; 2]; 5];
            for (i, point) in kps.iter_mut().enumerate() {
                *point = [f32::from_bits(bits[i * 2]), f32::from_bits(bits[i * 2 + 1])];
            }
            let expected: Vec<u32> = case["m"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u32).collect();
            let got: Vec<u32> = super::umeyama(&kps).iter().map(|v| (*v as f32).to_bits()).collect();
            total += 1;
            if got == expected {
                same += 1;
            }
        }
        eprintln!("umeyama: {same} of {total} identical");
        assert_eq!(same, total);
    }
}
