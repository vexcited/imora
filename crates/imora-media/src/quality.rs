use std::path::Path;

use super::vips::{self, Image};

/// sharp's `ResolveShrink` for `resize(size, size, { fit: 'inside', withoutEnlargement: true })`.
fn resolve_shrink(width: i32, height: i32, size: i32) -> (f64, f64) {
    let common = (f64::from(width) / f64::from(size)).max(f64::from(height) / f64::from(size)).max(1.0);
    (common.min(f64::from(width)), common.min(f64::from(height)))
}

/// gallery's `readGreyscalePixels`: `sharp(input, { failOn: 'error' }).flatten({ background: '#000000' })
/// .greyscale().resize(size, size, { fit: 'inside', withoutEnlargement: true }).raw()`, replayed step by
/// step as sharp's pipeline orders them. returns one grey byte per pixel, the width and the height.
pub fn read_greyscale_pixels(path: &Path, size: i32) -> anyhow::Result<(Vec<u8>, i32, i32)> {
    let mut image = Image::open(path, true)?;

    let (hshrink, vshrink) = resolve_shrink(image.width(), image.height(), size);
    let shrink = hshrink.min(vshrink);
    let loader = Image::loader(path).unwrap_or_default();
    if loader.starts_with("VipsForeignLoadJpeg") {
        let mut on_load = if shrink >= 8.0 {
            8
        } else if shrink >= 4.0 {
            4
        } else if shrink >= 2.0 {
            2
        } else {
            1
        };
        // sharp lowers it for libjpeg's rounding errors.
        if on_load > 1 && shrink as i32 == on_load {
            on_load /= 2;
        }
        if on_load > 1 {
            image = Image::open_jpeg_shrink(path, true, on_load)?;
        }
    } else if loader.starts_with("VipsForeignLoadWebp") && shrink > 1.0 {
        image = Image::open_webp_scale(path, true, 1.0 / shrink)?;
    }
    let (hshrink, vshrink) = resolve_shrink(image.width(), image.height(), size);

    let interpretation = image.interpretation();
    let is_16bit = interpretation == vips::INTERPRETATION_RGB16 || interpretation == vips::INTERPRETATION_GREY16;
    if image.has_icc() && interpretation != vips::INTERPRETATION_LABS && interpretation != vips::INTERPRETATION_GREY16 {
        let profile = if interpretation == vips::INTERPRETATION_RGB16 { "p3" } else { "srgb" };
        match image.icc_transform(profile, None, if is_16bit { 16 } else { 8 }) {
            Ok(converted) => image = converted,
            Err(error) => tracing::warn!("Invalid embedded profile: {error}"),
        }
    }

    if image.has_alpha() {
        image = image.flatten(&[0.0])?;
    }
    image = image.colourspace(vips::INTERPRETATION_B_W)?;
    if hshrink != 1.0 || vshrink != 1.0 {
        image = image.resize(1.0 / hshrink, 1.0 / vshrink)?;
    }

    // the output step: sRGB with three equal bands, of which the raw greyscale output keeps the first.
    if image.interpretation() != vips::INTERPRETATION_SRGB {
        image = image.colourspace(vips::INTERPRETATION_SRGB)?;
    }
    let image = image.extract_band(0)?;
    let image = if image.format() != vips::FORMAT_UCHAR { image.cast(vips::FORMAT_UCHAR)? } else { image };
    let (width, height) = (image.width(), image.height());
    Ok((image.to_memory()?, width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinks_inside() {
        assert_eq!(resolve_shrink(1440, 1080, 512), (2.8125, 2.8125));
        assert_eq!(resolve_shrink(300, 200, 512), (1.0, 1.0));
    }
}
