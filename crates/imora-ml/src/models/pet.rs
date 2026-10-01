// the fork's `PetDetector` (rf-detr over coco, cats and dogs kept) and `PetRecognizer` (an embedding
// per detected pet).

use anyhow::anyhow;
use serde_json::{Map, Value};

use super::{Payload, Produced};
use crate::{
    Settings,
    cv::{self, Interpolation, Mat, View},
    json::{self, Raw},
    np,
    session::{Input, Session},
};

// `_ANIMAL_CLASSES` in coco's 91 class ids, the ones scored against each other.
const ANIMAL_IDS: [usize; 6] = [16, 17, 18, 19, 20, 21];
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];
const INPUT_SIZE: usize = 224;
const MIN_CROP_SIDE: i64 = 2;

fn label(class: usize) -> Option<&'static str> {
    match class {
        17 => Some("cat"),
        18 => Some("dog"),
        _ => None,
    }
}

/// a detected pet, its box in whole pixels.
#[derive(Clone, Debug)]
pub struct Pet {
    pub bbox: [i64; 4],
    pub score: f32,
    pub label: &'static str,
}

impl Pet {
    fn fields(&self) -> Vec<(&'static str, Raw)> {
        let [x1, y1, x2, y2] = self.bbox;
        vec![
            (
                "boundingBox",
                Raw::object(&[
                    ("x1", Raw(x1.to_string())),
                    ("y1", Raw(y1.to_string())),
                    ("x2", Raw(x2.to_string())),
                    ("y2", Raw(y2.to_string())),
                ]),
            ),
            // `float(confidences[i])`, the float32 as a python float.
            ("score", Raw::f64(self.score as f64)),
            ("label", Raw::string(self.label)),
        ]
    }

    pub fn json(pets: &[Pet]) -> Raw {
        Raw::array(pets.iter().map(|pet| {
            let fields = pet.fields();
            Raw::object(&fields.iter().map(|(k, v)| (*k, v.clone())).collect::<Vec<_>>())
        }))
    }
}

/// `(x - mean) / std` over `x / 255`, in float32, as CHW.
fn normalize(image: &Mat) -> Vec<f32> {
    let plane = image.width * image.height;
    let mut out = vec![0f32; plane * 3];
    for i in 0..plane {
        for c in 0..3 {
            let v = image.data[i * 3 + c] as f32 / 255.0f32;
            out[c * plane + i] = (v - MEAN[c]) / STD[c];
        }
    }
    out
}

fn mat(image: &crate::pil::Rgb) -> View<'_> {
    View { width: image.width, height: image.height, channels: 3, data: &image.data }
}

pub struct Detector {
    session: Session,
    input_size: usize,
}

impl Detector {
    pub fn load(path: &std::path::Path, settings: &Settings) -> anyhow::Result<Self> {
        let session = Session::open_free(path, settings)?;
        // nano is 384, small is 512.
        let input_size =
            session.first()?.input_shapes.first().filter(|s| s.len() == 4 && s[2] > 0).map_or(384, |s| s[2] as usize);
        Ok(Self { session, input_size })
    }

    pub fn detect(&self, payload: &Payload, options: &Map<String, Value>) -> anyhow::Result<Vec<Pet>> {
        let Payload::Image(image) = payload else {
            return Err(anyhow!("pet detection needs an image"));
        };
        let min_score = options.get("minScore").and_then(Value::as_f64).unwrap_or(0.3) as f32;
        let size = self.input_size;
        let resized = cv::resize(&mat(image), size, size, Interpolation::Linear);
        let graph = self.session.first()?;
        let name = graph.input_names[0].clone();
        let outputs = graph.run(vec![(name, Input::F32(vec![1, 3, size, size], normalize(&resized)))])?;
        if outputs.len() < 2 {
            return Err(anyhow!("the detector has {} outputs, not 2", outputs.len()));
        }
        // `_resolve_outputs`: the boxes are the output whose last dimension is 4.
        let (boxes, logits) =
            if outputs[0].shape.last() == Some(&4) { (&outputs[0], &outputs[1]) } else { (&outputs[1], &outputs[0]) };
        let classes = *logits.shape.last().unwrap_or(&91);
        let queries = logits.data.len() / classes;
        let (width, height) = (image.width as f32, image.height as f32);
        let mut pets = Vec::new();
        for q in 0..queries {
            let row = &logits.data[q * classes..(q + 1) * classes];
            let mut best = (0usize, f32::MIN);
            for (i, &class) in ANIMAL_IDS.iter().enumerate() {
                // numpy's own float32 `exp`, which can differ from libm's by a unit in the last place.
                let score = 1.0f32 / (1.0f32 + np::expf(-row[class]));
                if i == 0 || score > best.1 {
                    best = (class, score);
                }
            }
            let (class, confidence) = best;
            let Some(label) = label(class) else {
                continue;
            };
            if confidence < min_score {
                continue;
            }
            let b = &boxes.data[q * 4..q * 4 + 4];
            let (cx, cy, w, h) = (b[0], b[1], b[2], b[3]);
            let round = |v: f32| (v as f64).round_ties_even() as i64;
            let bbox = [
                round(((cx - w / 2.0) * width).clamp(0.0, width)),
                round(((cy - h / 2.0) * height).clamp(0.0, height)),
                round(((cx + w / 2.0) * width).clamp(0.0, width)),
                round(((cy + h / 2.0) * height).clamp(0.0, height)),
            ];
            // a box clipped away to nothing is not a detection.
            if bbox[2] <= bbox[0] || bbox[3] <= bbox[1] {
                continue;
            }
            pets.push(Pet { bbox, score: confidence, label });
        }
        Ok(pets)
    }
}

pub struct Recognizer {
    session: Session,
    batch_size: Option<usize>,
}

impl Recognizer {
    pub fn load(path: &std::path::Path, settings: &Settings) -> anyhow::Result<Self> {
        let session = Session::open_free(path, settings)?;
        let batch_size = settings.max_batch_pet_recognition.or(if session.has_openvino() { Some(1) } else { None });
        Ok(Self { session, batch_size })
    }

    /// `_clamp_box`: inside the image, at least one pixel wide.
    fn clamp(bbox: [i64; 4], width: i64, height: i64) -> [i64; 4] {
        let [mut x1, mut y1, mut x2, mut y2] =
            [bbox[0].clamp(0, width), bbox[1].clamp(0, height), bbox[2].clamp(0, width), bbox[3].clamp(0, height)];
        if x2 <= x1 {
            x2 = (x1 + 1).min(width);
            x1 = (x2 - 1).max(0);
        }
        if y2 <= y1 {
            y2 = (y1 + 1).min(height);
            y1 = (y2 - 1).max(0);
        }
        [x1, y1, x2, y2]
    }

    pub fn predict(&self, payload: &Payload, pets: &[Pet]) -> anyhow::Result<Produced> {
        if pets.is_empty() {
            return Ok(Produced::Json(Raw("[]".into())));
        }
        let Payload::Image(image) = payload else {
            return Err(anyhow!("pet recognition needs an image"));
        };
        let source = mat(image);
        let (width, height) = (image.width as i64, image.height as i64);
        let mut crops: Vec<Vec<f32>> = Vec::new();
        let mut embeddable = Vec::new();
        for (i, pet) in pets.iter().enumerate() {
            let [x1, y1, x2, y2] = Self::clamp(pet.bbox, width, height);
            if x2 - x1 < MIN_CROP_SIDE || y2 - y1 < MIN_CROP_SIDE {
                continue;
            }
            let (cw, ch) = ((x2 - x1) as usize, (y2 - y1) as usize);
            let mut crop = Mat::new(cw, ch, 3);
            for y in 0..ch {
                let from = ((y1 as usize + y) * source.width + x1 as usize) * 3;
                crop.data[y * cw * 3..(y + 1) * cw * 3].copy_from_slice(&source.data[from..from + cw * 3]);
            }
            // area shrinks like the training's antialiased resize, linear grows.
            let interpolation =
                if cw * ch > INPUT_SIZE * INPUT_SIZE { Interpolation::Area } else { Interpolation::Linear };
            crops.push(normalize(&cv::resize(&crop.view(), INPUT_SIZE, INPUT_SIZE, interpolation)));
            embeddable.push(i);
        }
        let mut embeddings: Vec<Vec<f32>> = Vec::new();
        if !crops.is_empty() {
            let count = crops.len();
            let chunk = self.batch_size.unwrap_or(count).max(1);
            let graph = self.session.first()?;
            let name = graph.input_names[0].clone();
            for start in (0..count).step_by(chunk) {
                let n = chunk.min(count - start);
                let data: Vec<f32> = crops[start..start + n].concat();
                let out = graph.run(vec![(name.clone(), Input::F32(vec![n, 3, INPUT_SIZE, INPUT_SIZE], data))])?;
                let first = out.into_iter().next().ok_or_else(|| anyhow!("no output"))?;
                let width = first.data.len() / n;
                embeddings.extend(first.data.chunks(width).map(<[f32]>::to_vec));
            }
        }
        let results = pets.iter().enumerate().map(|(i, pet)| {
            let mut fields = pet.fields();
            if let Some(position) = embeddable.iter().position(|&e| e == i) {
                fields.push(("embedding", Raw::string(&json::f32_array(&embeddings[position]))));
            }
            Raw::object(&fields.iter().map(|(k, v)| (*k, v.clone())).collect::<Vec<_>>())
        });
        Ok(Produced::Json(Raw::array(results)))
    }
}
