// `OpenClipVisualEncoder`, `OpenClipTextualEncoder` and `MClipTextualEncoder`.

use std::path::Path;

use anyhow::{Context, anyhow};
use serde_json::{Map, Value};
use tokenizers::{PaddingDirection, PaddingParams, PaddingStrategy, Tokenizer, TruncationParams};

use super::{Payload, Produced};
use crate::{
    Settings,
    constants::flores,
    json,
    pil::{self, Filter},
    session::{Input, Policy, Session},
};

fn read_json(path: &Path) -> anyhow::Result<Value> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(serde_json::from_str(&text)?)
}

pub struct Visual {
    session: Session,
    size: usize,
    /// `resize_mode`: squashed onto the square, or the short side resized and the centre cropped.
    squash: bool,
    filter: Filter,
    mean: [f32; 3],
    std: [f32; 3],
}

fn triple(value: &Value) -> anyhow::Result<[f32; 3]> {
    let list = value.as_array().ok_or_else(|| anyhow!("expected a list"))?;
    let get = |i: usize| list.get(i).and_then(Value::as_f64).map(|v| v as f32).ok_or_else(|| anyhow!("bad value"));
    Ok([get(0)?, get(1)?, get(2)?])
}

impl Visual {
    pub fn load(model_dir: &Path, settings: &Settings) -> anyhow::Result<Self> {
        let cfg = read_json(&model_dir.join("preprocess_cfg.json"))?;
        let size = match &cfg["size"] {
            Value::Array(list) => list.first().and_then(Value::as_u64),
            other => other.as_u64(),
        }
        .ok_or_else(|| anyhow!("no preprocess size"))? as usize;
        let filter = match cfg["interpolation"].as_str().unwrap_or("bicubic").to_ascii_lowercase().as_str() {
            "bilinear" => Filter::Bilinear,
            "lanczos" => Filter::Lanczos,
            _ => Filter::Bicubic,
        };
        // open_clip's default for older configs.
        let squash = match cfg["resize_mode"].as_str().unwrap_or("shortest") {
            "squash" => true,
            "shortest" => false,
            mode => return Err(anyhow!("Unsupported resize_mode {mode:?} in preprocess_cfg.json")),
        };
        Ok(Self {
            session: Session::open(&model_dir.join("model.onnx"), Policy::default(), 2, settings)?,
            size,
            squash,
            filter,
            mean: triple(&cfg["mean"])?,
            std: triple(&cfg["std"])?,
        })
    }

    /// `_resize`: the square the encoder reads.
    fn square(&self, image: &pil::Rgb) -> pil::Rgb {
        let size = self.size;
        if self.squash {
            return pil::resize(image, size, size, self.filter);
        }
        let resized = if image.width < image.height {
            pil::resize(image, size, ((image.height as f64 / image.width as f64) * size as f64) as usize, self.filter)
        } else {
            pil::resize(image, ((image.width as f64 / image.height as f64) * size as f64) as usize, size, self.filter)
        };
        let left = ((resized.width as f64 / 2.0) - (size as f64 / 2.0)) as i64;
        let top = ((resized.height as f64 / 2.0) - (size as f64 / 2.0)) as i64;
        resized.crop(left, top, left + size as i64, top + size as i64)
    }

    /// `normalize(to_numpy(image), mean, std)`, scaled to 0..1 and normalised, CHW.
    fn normalize(&self, crop: &pil::Rgb) -> Vec<f32> {
        let size = self.size;
        // `img *= 1.0 / std` then `img -= mean / std`, in float32 like numpy.
        let inv: [f32; 3] = std::array::from_fn(|c| 1.0f32 / self.std[c]);
        let shift: [f32; 3] = std::array::from_fn(|c| self.mean[c] / self.std[c]);
        let plane = size * size;
        let mut out = vec![0f32; plane * 3];
        for i in 0..plane {
            for c in 0..3 {
                let v = crop.data[i * 3 + c] as f32 / 255.0f32;
                out[c * plane + i] = v * inv[c] - shift[c];
            }
        }
        out
    }

    pub fn predict(&self, payload: &Payload) -> anyhow::Result<Produced> {
        let Payload::Image(image) = payload else {
            return Err(anyhow!("the visual encoder needs an image"));
        };
        let square = self.square(image);
        let graph = self.session.first()?;
        let name = graph.input_names.first().cloned().unwrap_or_else(|| "image".into());
        // a graph that normalizes the image itself takes the pixels.
        let input = if graph.normalizes_input {
            Input::U8(vec![1, self.size, self.size, 3], square.data)
        } else {
            Input::F32(vec![1, 3, self.size, self.size], self.normalize(&square))
        };
        let outputs = graph.run(vec![(name, input)])?;
        let first = outputs.into_iter().next().ok_or_else(|| anyhow!("no output"))?;
        let width = first.shape.last().copied().unwrap_or(first.data.len());
        Ok(Produced::Clip(json::f32_array(&first.data[..width])))
    }
}

pub struct Textual {
    session: Session,
    tokenizer: Tokenizer,
    canonicalize: bool,
    nllb: bool,
    mclip: bool,
}

impl Textual {
    pub fn load(
        name: &str,
        cache_dir: &Path,
        model_dir: &Path,
        mclip: bool,
        settings: &Settings,
    ) -> anyhow::Result<Self> {
        // four threads where gallery gave two, for lower search latency.
        let session = Session::open(&model_dir.join("model.onnx"), Policy::default(), 4, settings)?;
        let model_cfg = read_json(&cache_dir.join("config.json"))?;
        let text_cfg = &model_cfg["text_cfg"];
        let tokenizer_cfg = read_json(&model_dir.join("tokenizer_config.json"))?;
        let context_length = text_cfg["context_length"].as_u64().unwrap_or(77) as usize;
        let pad_token = tokenizer_cfg["pad_token"].as_str().ok_or_else(|| anyhow!("no pad token"))?.to_string();
        let mut tokenizer = Tokenizer::from_file(model_dir.join("tokenizer.json")).map_err(|e| anyhow!("{e}"))?;
        let pad_id = tokenizer
            .token_to_id(&pad_token)
            .ok_or_else(|| anyhow!("Pad token '{pad_token}' not found in tokenizer vocab"))?;
        tokenizer.with_padding(Some(PaddingParams {
            strategy: PaddingStrategy::Fixed(context_length),
            direction: PaddingDirection::Right,
            pad_to_multiple_of: None,
            pad_id,
            pad_type_id: 0,
            pad_token,
        }));
        tokenizer
            .with_truncation(Some(TruncationParams { max_length: context_length, ..Default::default() }))
            .map_err(|e| anyhow!("{e}"))?;
        let canonicalize = text_cfg["tokenizer_kwargs"]["clean"].as_str() == Some("canonicalize");
        Ok(Self { session, tokenizer, canonicalize, nllb: name.starts_with("nllb"), mclip })
    }

    /// `clean_text`: whitespace collapsed, and without punctuation in lower case when canonicalized.
    fn clean(&self, text: &str) -> String {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if self.canonicalize {
            text.chars().filter(|c| !c.is_ascii_punctuation()).collect::<String>().to_lowercase()
        } else {
            text
        }
    }

    pub fn predict(&self, payload: &Payload, options: &Map<String, Value>) -> anyhow::Result<Produced> {
        let Payload::Text(text) = payload else {
            return Err(anyhow!("the textual encoder needs text"));
        };
        let mut text = self.clean(text);
        if self.nllb
            && !self.mclip
            && let Some(language) = options.get("language").and_then(Value::as_str)
        {
            let code = flores(language)
                .or_else(|| flores(language.split('-').next().unwrap_or_default()))
                .unwrap_or_else(|| {
                    tracing::warn!("Language '{language}' not found, defaulting to 'en'");
                    "eng_Latn"
                });
            text = format!("{code}{text}");
        }
        let encoding = self.tokenizer.encode(text, true).map_err(|e| anyhow!("{e}"))?;
        let ids: Vec<i32> = encoding.get_ids().iter().map(|id| *id as i32).collect();
        let len = ids.len();
        let feed = if self.mclip {
            let mask: Vec<i32> = encoding.get_attention_mask().iter().map(|m| *m as i32).collect();
            vec![
                ("input_ids".to_string(), Input::I32(vec![1, len], ids)),
                ("attention_mask".to_string(), Input::I32(vec![1, len], mask)),
            ]
        } else {
            vec![("text".to_string(), Input::I32(vec![1, len], ids))]
        };
        let outputs = self.session.first()?.run(feed)?;
        let first = outputs.into_iter().next().ok_or_else(|| anyhow!("no output"))?;
        let width = first.shape.last().copied().unwrap_or(first.data.len());
        Ok(Produced::Clip(json::f32_array(&first.data[..width])))
    }
}
