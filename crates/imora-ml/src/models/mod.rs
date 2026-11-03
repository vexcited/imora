// `get_model_class` and the models themselves, each loaded on first use.

pub mod clip;
pub mod depth;
pub mod face;
pub mod ocr;
pub mod pet;

use std::{path::PathBuf, sync::Arc};

use anyhow::anyhow;
use serde_json::{Map, Value};

use super::{
    Kind, Settings, Task, clean_name, constants::model_source, download, json::Raw, pil::Rgb, schemas::Source,
};

/// what a request carries, an image or text.
pub enum Payload {
    Image(Arc<Rgb>),
    Text(String),
}

/// a model's output, kept for the models that depend on it.
#[derive(Clone)]
pub enum Produced {
    /// a clip embedding's json text, sent as a string.
    Clip(String),
    Faces(face::Faces),
    Recognized(Vec<Raw>),
    Texts(ocr::Texts),
    Pets(Vec<pet::Pet>),
    Json(Raw),
}

impl Produced {
    /// the response value, like orjson serializes the python output.
    pub fn json(&self) -> Raw {
        match self {
            Produced::Clip(text) => Raw::string(text),
            Produced::Faces(faces) => faces.json(),
            Produced::Recognized(list) => Raw::array(list.iter().cloned()),
            Produced::Texts(texts) => texts.json(),
            Produced::Pets(pets) => pet::Pet::json(pets),
            Produced::Json(raw) => raw.clone(),
        }
    }
}

pub enum Model {
    ClipVisual(clip::Visual),
    // the tokenizer makes it much larger than the others.
    ClipTextual(Box<clip::Textual>),
    FaceDetector(face::Detector),
    FaceRecognizer(face::Recognizer),
    TextDetector(ocr::Detector),
    TextRecognizer(ocr::Recognizer),
    PetDetector(pet::Detector),
    PetRecognizer(pet::Recognizer),
    DepthEstimator(depth::Estimator),
}

/// which python class serves this name, type and task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    OpenClipVisual,
    OpenClipTextual,
    MClipTextual,
    FaceDetector,
    FaceRecognizer,
    TextDetector,
    TextRecognizer,
    PetDetector,
    PetRecognizer,
    DepthEstimator,
}

impl Class {
    /// `get_model_class`.
    pub fn of(name: &str, kind: Kind, task: Task) -> anyhow::Result<Self> {
        let source = model_source(name);
        Ok(match (source, kind, task) {
            (Some(Source::Openclip | Source::Mclip), Kind::Visual, Task::Clip) => Class::OpenClipVisual,
            (Some(Source::Openclip), Kind::Textual, Task::Clip) => Class::OpenClipTextual,
            (Some(Source::Mclip), Kind::Textual, Task::Clip) => Class::MClipTextual,
            (Some(Source::Insightface), Kind::Detection, Task::FacialRecognition) => Class::FaceDetector,
            (Some(Source::Insightface), Kind::Recognition, Task::FacialRecognition) => Class::FaceRecognizer,
            (Some(Source::Paddle), Kind::Detection, Task::Ocr) => Class::TextDetector,
            (Some(Source::Paddle), Kind::Recognition, Task::Ocr) => Class::TextRecognizer,
            (Some(Source::Rfdetr), Kind::Detection, Task::PetDetection) => Class::PetDetector,
            (Some(Source::PetRecognition), Kind::Recognition, Task::PetDetection) => Class::PetRecognizer,
            (Some(Source::DepthAnything), Kind::Depth, Task::DepthEstimation) => Class::DepthEstimator,
            _ => return Err(anyhow!("Unknown model combination: {source:?}, {}, {}", kind.as_str(), task.as_str())),
        })
    }

    /// `depends`: the identity whose output this model reads.
    pub fn depends(self) -> Option<(Kind, Task)> {
        match self {
            Class::FaceRecognizer => Some((Kind::Detection, Task::FacialRecognition)),
            Class::TextRecognizer => Some((Kind::Detection, Task::Ocr)),
            Class::PetRecognizer => Some((Kind::Detection, Task::PetDetection)),
            _ => None,
        }
    }
}

/// `_cache_dir_default`: `<cache folder>/<task>/<clean name>/<revision>`, gallery's pet and depth models
/// without the revision, as they only have `main`.
pub fn cache_dir(settings: &Settings, name: &str, task: Task) -> PathBuf {
    let cache_dir = settings.cache_folder.join(task.as_str()).join(clean_name(name));
    if matches!(task, Task::PetDetection | Task::DepthEstimation) {
        cache_dir
    } else {
        cache_dir.join(crate::MODEL_REVISION)
    }
}

/// `InferenceModel.download` then `load`, the files fetched when missing.
pub async fn load(
    name: &str,
    kind: Kind,
    task: Task,
    graph: Option<u32>,
    settings: &Settings,
) -> anyhow::Result<Model> {
    let class = Class::of(name, kind, task)?;
    let cache_dir = cache_dir(settings, name, task);
    let model_dir = cache_dir.join(kind.as_str());
    let depth = if class == Class::DepthEstimator { graph.unwrap_or(0) } else { 0 };
    let int8 = class == Class::DepthEstimator && depth::int8(name, depth & depth::ON_CPU != 0, settings)?;
    let mut model_path = model_dir.join(if int8 { depth::INT8_FILE } else { "model.onnx" });
    // pet detection also accepts `<name>.onnx` at the cache root.
    if class == Class::PetDetector
        && !model_path.is_file()
        && cache_dir.join(format!("{}.onnx", clean_name(name))).is_file()
    {
        model_path = cache_dir.join(format!("{}.onnx", clean_name(name)));
    }
    let present = model_path.is_file();
    if !present || !download::is_complete(&cache_dir) {
        let model = clean_name(name);
        if present {
            tracing::info!("Checking that every file of model '{model}' is in {}", cache_dir.display());
        } else {
            tracing::info!(
                "Downloading {} model '{model}' to {}. This may take a while.",
                kind.as_str(),
                model_path.display()
            );
        }
        let downloaded = match class {
            Class::PetDetector | Class::PetRecognizer => {
                download::snapshot(&format!("open-noodle/{model}"), "main", &cache_dir).await
            }
            Class::DepthEstimator => {
                let unused = if int8 { "/model.onnx" } else { "/model_int8.onnx" };
                download::snapshot_ignoring(&format!("open-noodle/{model}"), "main", &cache_dir, &[unused]).await
            }
            _ => {
                let repo = format!("{}/{model}", settings.model_organization);
                download::snapshot(&repo, crate::MODEL_REVISION, &cache_dir).await
            }
        };
        match downloaded {
            Ok(()) => {}
            // offline, a cache from before the marker existed may still be whole.
            Err(error) if present => tracing::warn!("Could not check the files of model '{model}': {error:#}"),
            Err(error) => return Err(error),
        }
    }
    tracing::info!("Loading {} model '{}' to memory", kind.as_str(), clean_name(name));
    let settings = settings.clone();
    let name = name.to_string();
    tokio::task::spawn_blocking(move || -> anyhow::Result<Model> {
        Ok(match class {
            Class::OpenClipVisual => Model::ClipVisual(clip::Visual::load(&model_dir, &settings)?),
            Class::OpenClipTextual => {
                Model::ClipTextual(Box::new(clip::Textual::load(&name, &cache_dir, &model_dir, false, &settings)?))
            }
            Class::MClipTextual => {
                Model::ClipTextual(Box::new(clip::Textual::load(&name, &cache_dir, &model_dir, true, &settings)?))
            }
            Class::FaceDetector => Model::FaceDetector(face::Detector::load(&model_path, &settings)?),
            Class::FaceRecognizer => Model::FaceRecognizer(face::Recognizer::load(&model_path, &settings)?),
            Class::TextDetector => {
                Model::TextDetector(ocr::Detector::load(&model_path, graph.unwrap_or(736), &settings)?)
            }
            Class::TextRecognizer => {
                Model::TextRecognizer(ocr::Recognizer::load(&name, &model_path, &model_dir, &settings)?)
            }
            Class::PetDetector => Model::PetDetector(pet::Detector::load(&model_path, &settings)?),
            Class::PetRecognizer => Model::PetRecognizer(pet::Recognizer::load(&model_path, &settings)?),
            Class::DepthEstimator => Model::DepthEstimator(depth::Estimator::load(
                &model_path,
                int8,
                depth & depth::COMPACT_CANVASES != 0,
                &settings,
            )?),
        })
    })
    .await?
}

impl Model {
    /// `build`: every graph the model may be handed opened and run once.
    pub fn warm(&self) -> anyhow::Result<()> {
        match self {
            Model::FaceDetector(model) => model.warm(),
            Model::FaceRecognizer(model) => model.warm(),
            Model::TextDetector(model) => model.warm(),
            Model::TextRecognizer(model) => model.warm(),
            Model::DepthEstimator(model) => model.warm(),
            _ => Ok(()),
        }
    }

    /// `predict(payload, *dependency outputs, **options)`.
    pub fn predict(
        &self,
        payload: &Payload,
        dependency: Option<&Produced>,
        options: &Map<String, Value>,
    ) -> anyhow::Result<Produced> {
        match self {
            Model::ClipVisual(model) => model.predict(payload),
            Model::ClipTextual(model) => model.predict(payload, options),
            Model::FaceDetector(model) => model.predict(payload, options),
            Model::FaceRecognizer(model) => match dependency {
                Some(Produced::Faces(faces)) => model.predict(payload, faces),
                _ => Err(anyhow!("face recognition needs detected faces")),
            },
            Model::TextDetector(model) => model.predict(payload, options),
            Model::TextRecognizer(model) => match dependency {
                Some(Produced::Texts(texts)) => model.predict(payload, texts, options),
                _ => Err(anyhow!("text recognition needs detected text")),
            },
            Model::PetDetector(model) => Ok(Produced::Pets(model.detect(payload, options)?)),
            Model::PetRecognizer(model) => match dependency {
                Some(Produced::Pets(pets)) => model.predict(payload, pets),
                _ => Err(anyhow!("pet recognition needs detected pets")),
            },
            Model::DepthEstimator(model) => model.predict(payload),
        }
    }
}
