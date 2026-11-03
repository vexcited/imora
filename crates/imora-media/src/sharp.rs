//! immich's `MediaRepository` image pipeline since linear light resampling, sharp's steps replayed
//! on libvips. decoding opens, moves to the pipeline colourspace, converts the embedded profile and
//! orients, all at full size. edits and resizes are their own pass over those pixels in linear
//! light, and the output tags them with the configured profile.

use std::path::Path;

use super::{
    adjust::{self, Adjust},
    vips::{self, Image},
};

/// where an encoded image comes from, `string | Buffer`.
pub enum Input<'a> {
    File(&'a Path),
    Buffer(&'a [u8]),
}

/// a `Bitmap`, `{ data, info }` of `.raw().toBuffer({ resolveWithObject: true })`.
#[derive(Clone)]
pub struct Raw {
    pub data: Vec<u8>,
    pub width: i32,
    pub height: i32,
    pub channels: i32,
    /// `info.premultiplied`: the resize premultiplied the alpha. immich hands the whole info back to
    /// sharp, which then unpremultiplies the raw input once more.
    pub premultiplied: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Colorspace {
    Srgb,
    P3,
}

impl Colorspace {
    pub fn parse(value: &str) -> Self {
        if value == "srgb" { Self::Srgb } else { Self::P3 }
    }

    fn profile(self) -> &'static str {
        match self {
            Self::Srgb => "srgb",
            Self::P3 => "p3",
        }
    }

    /// `pipelineColorspace(srgb ? 'srgb' : 'rgb16')`.
    fn pipeline(self) -> i32 {
        match self {
            Self::Srgb => vips::INTERPRETATION_SRGB,
            Self::P3 => vips::INTERPRETATION_RGB16,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Jpeg,
    Jxl,
    Webp,
}

impl Format {
    pub fn parse(value: &str) -> Self {
        match value {
            "webp" => Self::Webp,
            "jxl" => Self::Jxl,
            _ => Self::Jpeg,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpeg",
            Self::Jxl => "jxl",
            Self::Webp => "webp",
        }
    }
}

/// immich's `THUMBNAIL_DECODING_TIER`: the fastest JPEG XL tier skips smoothing filters, which also
/// keeps small thumbnails sharper.
pub const THUMBNAIL_DECODING_TIER: i32 = 4;

/// `DecodeToBufferOptions`, `TransformOptions` and the parts of `GenerateThumbnailOptions` the
/// pipeline reads.
#[derive(Clone, Default)]
pub struct Options {
    pub colorspace: Option<Colorspace>,
    pub process_invalid_images: bool,
    /// an explicit exif orientation, for extracted images that lost theirs.
    pub orientation: Option<i32>,
    pub size: Option<i32>,
    /// a crop in pixels of the input, `edits: [{ action: 'crop' }]`.
    pub crop: Option<Crop>,
    /// the rotate and mirror edits as sharp's `affine` matrix, applied after the resize like sharp.
    pub affine: Option<[f64; 4]>,
    /// gallery's colour adjustment, applied to the transform pass's output.
    pub adjust: Option<Adjust>,
}

#[derive(Clone, Copy, Debug)]
pub struct Crop {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// how the image is fitted into `size x size`.
#[derive(Clone, Copy)]
enum Fit {
    /// `fit: 'outside'`: the short side reaches the size.
    Outside,
    /// `fit: 'inside'`: the long side reaches the size.
    Inside,
}

/// the `(angle, flip, flop)` sharp derives from an exif orientation, rotation first.
fn exif_rotation(orientation: i32) -> (i32, bool) {
    match orientation {
        2 => (vips::ANGLE_D0, true),
        3 => (vips::ANGLE_D180, false),
        4 => (vips::ANGLE_D180, true),
        5 => (vips::ANGLE_D90, true),
        6 => (vips::ANGLE_D90, false),
        7 => (vips::ANGLE_D270, true),
        8 => (vips::ANGLE_D270, false),
        _ => (vips::ANGLE_D0, false),
    }
}

/// `ORIENTATION_TO_SHARP_ROTATION`: immich's own `rotate(angle)`, `flip()` and `flop()`.
fn explicit_rotation(orientation: i32) -> (i32, bool, bool) {
    match orientation {
        2 => (vips::ANGLE_D0, false, true),
        3 => (vips::ANGLE_D180, false, false),
        4 => (vips::ANGLE_D180, false, true),
        5 => (vips::ANGLE_D270, true, false),
        6 => (vips::ANGLE_D90, false, false),
        7 => (vips::ANGLE_D90, true, false),
        8 => (vips::ANGLE_D270, false, false),
        _ => (vips::ANGLE_D0, false, false),
    }
}

fn is_16bit(interpretation: i32) -> bool {
    interpretation == vips::INTERPRETATION_RGB16 || interpretation == vips::INTERPRETATION_GREY16
}

/// sharp's `ResolveShrink` for a square target.
fn shrink(width: i32, height: i32, size: i32, fit: Fit) -> (f64, f64) {
    let h = f64::from(width) / f64::from(size);
    let v = f64::from(height) / f64::from(size);
    let common = match fit {
        Fit::Outside => h.min(v),
        Fit::Inside => h.max(v),
    };
    // `withoutEnlargement`, and never below one pixel.
    let common = common.max(1.0);
    (common.min(f64::from(width)), common.min(f64::from(height)))
}

/// what the decoding pipeline produced, before the output step.
struct Processed {
    image: Image,
    processing_profile: &'static str,
}

fn open(input: &Input, options: &Options) -> anyhow::Result<Image> {
    let fail = !options.process_invalid_images;
    match input {
        Input::File(path) => Image::open(path, fail),
        Input::Buffer(buffer) => Image::from_buffer(buffer, fail),
    }
}

/// `sharp(data, { raw: info })`.
fn open_raw(raw: &Raw) -> anyhow::Result<Image> {
    let image = Image::from_raw(&raw.data, raw.width, raw.height, raw.channels)?;
    if raw.premultiplied { image.unpremultiply() } else { Ok(image) }
}

/// `getImageDecodingPipeline`: the whole image in the pipeline colourspace, converted from its
/// embedded profile and oriented.
fn decoding_pipeline(input: &Input, options: &Options) -> anyhow::Result<Processed> {
    let mut image = open(input, options)?;
    let colorspace = options.colorspace.unwrap_or(Colorspace::P3);

    // `EnsureColourspace` to the pipeline colourspace.
    let pipeline = colorspace.pipeline();
    if image.interpretation() != pipeline {
        image = image.colourspace(pipeline)?;
    }

    // `rotate()` auto orients files, `rotate(angle)` handles extracted buffers.
    let (mut auto_angle, mut auto_flop) = (vips::ANGLE_D0, false);
    let (mut angle, mut flip, mut flop) = (vips::ANGLE_D0, false, false);
    match options.orientation {
        Some(orientation) => (angle, flip, flop) = explicit_rotation(orientation),
        None => {
            (auto_angle, auto_flop) = exif_rotation(image.int("orientation").unwrap_or(0));
            image = image.without(&["orientation", "exif-ifd0-Orientation"])?;
        }
    }

    let processing_profile = if image.interpretation() == vips::INTERPRETATION_RGB16 { "p3" } else { "srgb" };
    if image.has_icc()
        && image.interpretation() != vips::INTERPRETATION_LABS
        && image.interpretation() != vips::INTERPRETATION_GREY16
    {
        let depth = if is_16bit(image.interpretation()) { 16 } else { 8 };
        match image.icc_transform(processing_profile, None, depth) {
            Ok(converted) => image = converted,
            Err(error) => tracing::warn!("Invalid embedded profile: {error}"),
        }
    }

    if auto_angle != vips::ANGLE_D0 {
        image = image.rot(auto_angle)?;
    }
    if flip {
        image = image.flip(vips::DIRECTION_VERTICAL)?;
    }
    if flop != auto_flop {
        image = image.flip(vips::DIRECTION_HORIZONTAL)?;
    }
    if angle != vips::ANGLE_D0 {
        image = image.rot(angle)?;
    }
    Ok(Processed { image, processing_profile })
}

/// sharp's output step: 16-bit becomes ushort, then srgb, then the configured icc profile.
fn finish(processed: Processed, colorspace: Colorspace) -> anyhow::Result<Image> {
    let mut image = processed.image;
    if is_16bit(image.interpretation()) {
        image = image.cast(vips::FORMAT_USHORT)?;
    }
    if image.interpretation() != vips::INTERPRETATION_SRGB {
        image = image.colourspace(vips::INTERPRETATION_SRGB)?;
    }
    let depth = if is_16bit(image.interpretation()) { 16 } else { 8 };
    match image.icc_transform(colorspace.profile(), Some(processed.processing_profile), depth) {
        Ok(converted) => image = converted,
        Err(error) => tracing::warn!("Invalid profile: {error}"),
    }
    Ok(image)
}

fn to_raw(image: Image, premultiplied: bool) -> anyhow::Result<Raw> {
    let image = if image.format() != vips::FORMAT_UCHAR { image.cast(vips::FORMAT_UCHAR)? } else { image };
    Ok(Raw {
        width: image.width(),
        height: image.height(),
        channels: image.bands(),
        data: image.to_memory()?,
        premultiplied,
    })
}

fn transforms(options: &Options) -> bool {
    options.size.is_some() || options.crop.is_some() || options.affine.is_some()
}

/// `transform`: the crop, the resize, then the rotate and mirror edits, a pass of their own with
/// `pipelineColorspace('scrgb')` so they resample in linear light. `None` leaves the pixels as they are.
fn transform(raw: &Raw, options: &Options, fit: Fit) -> anyhow::Result<Option<Raw>> {
    if !transforms(options) && options.adjust.is_none() {
        return Ok(None);
    }
    let mut transformed = transform_image(open_raw(raw)?, options, fit)?;
    if let Some(adjust) = &options.adjust {
        adjust::apply(&mut transformed, adjust);
    }
    Ok(Some(transformed))
}

/// the `transform` pass over pixels sharp would have read back from a raw buffer.
fn transform_image(image: Image, options: &Options, fit: Fit) -> anyhow::Result<Raw> {
    let mut image = image.colourspace(vips::INTERPRETATION_SCRGB)?;

    // pre-resize extraction.
    if let Some(crop) = options.crop {
        image = image.extract_area(
            crop.x.round() as i32,
            crop.y.round() as i32,
            crop.width.round() as i32,
            crop.height.round() as i32,
        )?;
    }

    let (hshrink, vshrink) = options.size.map_or((1.0, 1.0), |size| shrink(image.width(), image.height(), size, fit));
    let resize = hshrink != 1.0 || vshrink != 1.0;
    let premultiply = resize && image.has_alpha();
    let format = image.format();
    if premultiply {
        image = image.premultiply()?.cast(format)?;
    }
    if resize {
        image = image.resize(1.0 / hshrink, 1.0 / vshrink)?;
    }
    if let Some(matrix) = options.affine {
        image = image.affine(matrix, premultiply)?;
    }
    if premultiply {
        image = image.unpremultiply()?.cast(format)?;
    }
    to_raw(image.colourspace(vips::INTERPRETATION_SRGB)?, premultiply)
}

/// `tag`: the pixels in the pipeline colourspace with the configured profile attached, converting
/// nothing as they already are in that colourspace.
fn tag(raw: &Raw, colorspace: Colorspace) -> anyhow::Result<Image> {
    let mut image = open_raw(raw)?;
    let pipeline = colorspace.pipeline();
    if image.interpretation() != pipeline {
        image = image.colourspace(pipeline)?;
    }
    let processing_profile = if image.interpretation() == vips::INTERPRETATION_RGB16 { "p3" } else { "srgb" };
    finish(Processed { image, processing_profile }, colorspace)
}

/// `decodeImage`: raw pixels at full size, then resized to cover `size` when given.
pub fn decode(input: Input, options: &Options) -> anyhow::Result<Raw> {
    let colorspace = options.colorspace.unwrap_or(Colorspace::P3);
    let image = finish(decoding_pipeline(&input, options)?, colorspace)?;
    if !transforms(options) {
        return to_raw(image, false);
    }
    // the raw buffer's cast and interpretation without the copy, so the full size pixels stream
    // into the resize instead of sitting in memory.
    let image = if image.format() != vips::FORMAT_UCHAR { image.cast(vips::FORMAT_UCHAR)? } else { image };
    transform_image(image.raw_interpretation()?, options, Fit::Outside)
}

/// `generateThumbnail`: decoded pixels edited and covering `size`, written in `format`.
pub fn thumbnail(
    raw: &Raw,
    options: &Options,
    format: Format,
    quality: i32,
    progressive: bool,
    decoding_tier: i32,
    output: &Path,
) -> anyhow::Result<()> {
    let transformed = transform(raw, options, Fit::Outside)?;
    let image = tag(transformed.as_ref().unwrap_or(raw), options.colorspace.unwrap_or(Colorspace::P3))?;
    let partial = super::partial(output);
    let saved = match format {
        // libvips' default subsampling, but with the threshold at 80.
        Format::Jpeg => image.jpegsave(&partial, quality, quality >= 80, progressive),
        Format::Jxl => image.jxlsave(&partial, quality, decoding_tier),
        Format::Webp => image.webpsave(&partial, quality),
    };
    match saved.and_then(|()| Ok(std::fs::rename(&partial, output)?)) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&partial);
            Err(error)
        }
    }
}

/// `generateThumbhash`: decoded pixels edited and at most 100x100, with an alpha channel.
pub fn thumbhash(raw: &Raw, options: &Options) -> anyhow::Result<Vec<u8>> {
    let options = Options { size: Some(100), ..options.clone() };
    let transformed = transform(raw, &options, Fit::Inside)?;
    let mut image = open_raw(transformed.as_ref().unwrap_or(raw))?;
    if !image.has_alpha() {
        image = image.bandjoin_const(255.0)?;
    }
    let raw = to_raw(image, false)?;
    Ok(super::thumbhash::rgba_to_thumb_hash(raw.width as usize, raw.height as usize, &raw.data))
}

/// one file `generate` writes from the decoded pixels.
pub struct Output<'a> {
    pub options: Options,
    pub format: Format,
    pub quality: i32,
    pub progressive: bool,
    pub decoding_tier: i32,
    pub path: &'a Path,
}

/// `generateImageThumbnails` after the decode: the thumbhash and every output from the same pixels,
/// each on its own thread like immich's `Promise.all` over sharp's thread pool. returns the
/// thumbhash.
pub fn generate(raw: &Raw, base: &Options, outputs: &[Output]) -> anyhow::Result<Vec<u8>> {
    std::thread::scope(|scope| {
        let files: Vec<_> = outputs
            .iter()
            .map(|o| {
                scope.spawn(move || {
                    thumbnail(raw, &o.options, o.format, o.quality, o.progressive, o.decoding_tier, o.path)
                })
            })
            .collect();
        let hash = thumbhash(raw, base);
        for file in files {
            file.join().map_err(|_| anyhow::anyhow!("an image encoder panicked"))??;
        }
        hash
    })
}

/// `getImageMetadata`: dimensions as stored and whether there is an alpha channel.
pub fn metadata(input: Input) -> anyhow::Result<(i32, i32, bool)> {
    let image = open(&input, &Options { process_invalid_images: true, ..Options::default() })?;
    Ok((image.width(), image.height(), image.has_alpha()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinks_like_sharp() {
        // a 4032x3024 photo covering 250x250 keeps its short side at 250.
        let (h, v) = shrink(4032, 3024, 250, Fit::Outside);
        assert_eq!((4032.0 / h).round(), 333.0);
        assert_eq!((3024.0 / v).round(), 250.0);
        // never enlarges.
        assert_eq!(shrink(100, 80, 250, Fit::Outside), (1.0, 1.0));
        // a thumbhash fits inside 100x100.
        let (h, _) = shrink(4032, 3024, 100, Fit::Inside);
        assert_eq!((4032.0 / h).round(), 100.0);
    }
}
