use super::sharp::Raw;

/// gallery's `ImageAdjust`, each amount from -100 to 100 with 0 as unchanged.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Adjust {
    pub exposure: f64,
    pub contrast: f64,
    pub saturation: f64,
    pub invert: bool,
}

impl Adjust {
    pub fn is_neutral(&self) -> bool {
        self.exposure == 0.0 && self.contrast == 0.0 && self.saturation == 0.0 && !self.invert
    }
}

fn clamp01(value: f64) -> f64 {
    if value < 0.0 { 0.0 } else { value.min(1.0) }
}

/// gallery's `applyImageAdjust`: the css filters `saturate() invert() brightness() contrast()` on the
/// encoded 8 bit values of the transform pass, each clamped before the next like browsers do. alpha
/// is left as it is.
pub fn apply(raw: &mut Raw, adjust: &Adjust) {
    if adjust.is_neutral() {
        return;
    }
    let channels = raw.channels.max(1) as usize;
    let brightness = 1.0 + adjust.exposure / 100.0;
    let contrast = 1.0 + adjust.contrast / 100.0;
    let tone = |value: f64| {
        let mut v = if adjust.invert { 1.0 - value } else { value };
        if brightness != 1.0 {
            v = clamp01(v * brightness);
        }
        if contrast != 1.0 {
            v = clamp01((v - 0.5) * contrast + 0.5);
        }
        (v * 255.0).round() as u8
    };

    let color_channels = if channels >= 3 { 3 } else { 1 };
    let s = 1.0 + adjust.saturation / 100.0;
    if s == 1.0 || color_channels < 3 {
        let table: Vec<u8> = (0..=255u16).map(|value| tone(f64::from(value) / 255.0)).collect();
        for pixel in raw.data.chunks_exact_mut(channels) {
            for sample in &mut pixel[..color_channels] {
                *sample = table[*sample as usize];
            }
        }
        return;
    }

    // https://www.w3.org/TR/filter-effects-1/#saturateEquivalent
    let m = [
        [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s],
        [0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s],
        [0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s],
    ];
    for pixel in raw.data.chunks_exact_mut(channels) {
        let r = f64::from(pixel[0]) / 255.0;
        let g = f64::from(pixel[1]) / 255.0;
        let b = f64::from(pixel[2]) / 255.0;
        for (sample, row) in pixel.iter_mut().zip(&m) {
            *sample = tone(clamp01(row[0] * r + row[1] * g + row[2] * b));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(data: &[u8], channels: i32, adjust: Adjust) -> Vec<u8> {
        let mut raw = Raw { data: data.to_vec(), width: 1, height: 1, channels, premultiplied: false };
        apply(&mut raw, &adjust);
        raw.data
    }

    #[test]
    fn clamps_between_filters_like_browsers() {
        // gallery's measured case: exposure +100 then contrast -50 turns red 199 into 191, not 255.
        let adjust = Adjust { exposure: 100.0, contrast: -50.0, ..Adjust::default() };
        assert_eq!(pixel(&[199, 0, 0], 3, adjust)[0], 191);
    }

    #[test]
    fn inverts_before_exposure() {
        let adjust = Adjust { exposure: -50.0, invert: true, ..Adjust::default() };
        assert_eq!(pixel(&[0, 255, 101, 7], 4, adjust), vec![128, 0, 77, 7]);
    }

    #[test]
    fn desaturates_to_grey_and_leaves_grey_images() {
        let adjust = Adjust { saturation: -100.0, ..Adjust::default() };
        let grey = pixel(&[255, 0, 0], 3, adjust);
        assert!(grey.iter().all(|v| *v == grey[0]));
        assert_eq!(pixel(&[40, 9], 2, adjust), vec![40, 9]);
    }

    #[test]
    fn keeps_neutral_pixels() {
        assert_eq!(pixel(&[1, 2, 3], 3, Adjust::default()), vec![1, 2, 3]);
    }
}
