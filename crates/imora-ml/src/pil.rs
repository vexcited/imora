// the parts of pillow 12.3 the models preprocess with: `Image.resize` (`Resample.c`), `crop`,
// `transform(PERSPECTIVE, BICUBIC)` (`Geometry.c`) and `rotate(90, expand=True)`, on 8 bit rgb.

use std::f64::consts::PI;

/// an 8 bit rgb image, rows of `width * 3` bytes like a numpy `HxWx3` array.
#[derive(Clone, Debug, PartialEq)]
pub struct Rgb {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Rgb {
    pub fn new(width: usize, height: usize) -> Self {
        Self { width, height, data: vec![0; width * height * 3] }
    }

    pub fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * self.width + x) * 3;
        [self.data[i], self.data[i + 1], self.data[i + 2]]
    }

    /// `Image.crop`, the box may reach past the edges, which stay black.
    pub fn crop(&self, left: i64, top: i64, right: i64, bottom: i64) -> Rgb {
        let (width, height) = ((right - left).max(0) as usize, (bottom - top).max(0) as usize);
        let mut out = Rgb::new(width, height);
        for y in 0..height {
            let sy = top + y as i64;
            if sy < 0 || sy >= self.height as i64 {
                continue;
            }
            for x in 0..width {
                let sx = left + x as i64;
                if sx < 0 || sx >= self.width as i64 {
                    continue;
                }
                let (i, o) = ((sy as usize * self.width + sx as usize) * 3, (y * width + x) * 3);
                out.data[o..o + 3].copy_from_slice(&self.data[i..i + 3]);
            }
        }
        out
    }

    /// `rotate(90, expand=True)`, a quarter turn counterclockwise.
    pub fn rotate90(&self) -> Rgb {
        let mut out = Rgb::new(self.height, self.width);
        for y in 0..self.height {
            for x in 0..self.width {
                let (ox, oy) = (y, self.width - 1 - x);
                let (i, o) = ((y * self.width + x) * 3, (oy * out.width + ox) * 3);
                out.data[o..o + 3].copy_from_slice(&self.data[i..i + 3]);
            }
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Bilinear,
    Bicubic,
    Lanczos,
}

fn bilinear(x: f64) -> f64 {
    let x = x.abs();
    if x < 1.0 { 1.0 - x } else { 0.0 }
}

fn bicubic(x: f64) -> f64 {
    const A: f64 = -0.5;
    let x = x.abs();
    if x < 1.0 {
        ((A + 2.0) * x - (A + 3.0)) * x * x + 1.0
    } else if x < 2.0 {
        (((x - 5.0) * x + 8.0) * x - 4.0) * A
    } else {
        0.0
    }
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        return 1.0;
    }
    let x = x * PI;
    x.sin() / x
}

fn lanczos(x: f64) -> f64 {
    if (-3.0..3.0).contains(&x) { sinc(x) * sinc(x / 3.0) } else { 0.0 }
}

impl Filter {
    fn apply(self, x: f64) -> f64 {
        match self {
            Filter::Bilinear => bilinear(x),
            Filter::Bicubic => bicubic(x),
            Filter::Lanczos => lanczos(x),
        }
    }

    fn support(self) -> f64 {
        match self {
            Filter::Bilinear => 1.0,
            Filter::Bicubic => 2.0,
            Filter::Lanczos => 3.0,
        }
    }
}

const PRECISION_BITS: u32 = 32 - 8 - 2;

fn clip8(value: i32) -> u8 {
    // `clip8_lookups`: -640..640 after the shift, clamped to 0..255.
    (value >> PRECISION_BITS).clamp(0, 255) as u8
}

/// `precompute_coeffs` and `normalize_coeffs_8bpc`: the first source pixel, how many, and their
/// fixed point weights, for every output pixel.
fn coefficients(
    in_size: usize,
    in0: f32,
    in1: f32,
    out_size: usize,
    filter: Filter,
) -> (usize, Vec<(usize, usize)>, Vec<i32>) {
    let scale = (in1 - in0) as f64 / out_size as f64;
    let filterscale = scale.max(1.0);
    let support = filter.support() * filterscale;
    let ksize = support.ceil() as usize * 2 + 1;
    let inv = 1.0 / filterscale;
    let mut bounds = Vec::with_capacity(out_size);
    let mut kk = vec![0i32; out_size * ksize];
    let mut weights = vec![0f64; ksize];
    for xx in 0..out_size {
        let center = in0 as f64 + (xx as f64 + 0.5) * scale;
        let mut ww = 0.0;
        let xmin = ((center - support + 0.5) as i32).max(0);
        let xmax = ((center + support + 0.5) as i32).min(in_size as i32) - xmin;
        let count = xmax.max(0) as usize;
        for (x, weight) in weights.iter_mut().enumerate().take(count) {
            let w = filter.apply((x as f64 + xmin as f64 - center + 0.5) * inv);
            *weight = w;
            ww += w;
        }
        for (x, weight) in weights.iter().enumerate().take(count) {
            let k = if ww != 0.0 { weight / ww } else { *weight };
            let scaled = k * (1u32 << PRECISION_BITS) as f64;
            kk[xx * ksize + x] = if k < 0.0 { (-0.5 + scaled) as i32 } else { (0.5 + scaled) as i32 };
        }
        bounds.push((xmin as usize, xmax as usize));
    }
    (ksize, bounds, kk)
}

fn horizontal(
    image: &Rgb,
    width: usize,
    offset: usize,
    rows: usize,
    ksize: usize,
    bounds: &[(usize, usize)],
    kk: &[i32],
) -> Rgb {
    let mut out = Rgb::new(width, rows);
    for yy in 0..rows {
        let line = &image.data[(yy + offset) * image.width * 3..(yy + offset + 1) * image.width * 3];
        for (xx, &(xmin, count)) in bounds.iter().enumerate() {
            let k = &kk[xx * ksize..];
            let mut ss = [1i32 << (PRECISION_BITS - 1); 3];
            for (pixel, &weight) in line[xmin * 3..(xmin + count) * 3].as_chunks::<3>().0.iter().zip(&k[..count]) {
                for (sum, &channel) in ss.iter_mut().zip(pixel) {
                    *sum = sum.wrapping_add(i32::from(channel) * weight);
                }
            }
            let o = (yy * width + xx) * 3;
            for c in 0..3 {
                out.data[o + c] = clip8(ss[c]);
            }
        }
    }
    out
}

fn vertical(image: &Rgb, height: usize, ksize: usize, bounds: &[(usize, usize)], kk: &[i32]) -> Rgb {
    let mut out = Rgb::new(image.width, height);
    let stride = image.width * 3;
    // pillow sums each output pixel down its column. the sums are integers, so adding whole source
    // rows into a row of accumulators gives the same values while reading memory in order.
    let mut sums = vec![0i32; stride];
    for (yy, &(ymin, count)) in bounds.iter().enumerate() {
        sums.fill(1i32 << (PRECISION_BITS - 1));
        for (y, &weight) in kk[yy * ksize..yy * ksize + count].iter().enumerate() {
            let row = &image.data[(ymin + y) * stride..(ymin + y + 1) * stride];
            for (sum, &channel) in sums.iter_mut().zip(row) {
                *sum = sum.wrapping_add(i32::from(channel) * weight);
            }
        }
        for (pixel, &sum) in out.data[yy * stride..(yy + 1) * stride].iter_mut().zip(&sums) {
            *pixel = clip8(sum);
        }
    }
    out
}

/// `ImagingResample` over `box`, two passes rounding to 8 bits in between like pillow.
fn resample(image: &Rgb, width: usize, height: usize, filter: Filter, area: [f32; 4]) -> Rgb {
    let need_horizontal = width != image.width || area[0] != 0.0 || area[2] != width as f32;
    let need_vertical = height != image.height || area[1] != 0.0 || area[3] != height as f32;
    let (ksize_v, mut bounds_v, kk_v) = coefficients(image.height, area[1], area[3], height, filter);
    let first = bounds_v[0].0;
    let last = bounds_v[height - 1].0 + bounds_v[height - 1].1;

    let mut current = None;
    if need_horizontal {
        let (ksize_h, bounds_h, kk_h) = coefficients(image.width, area[0], area[2], width, filter);
        for bound in bounds_v.iter_mut() {
            bound.0 -= first;
        }
        current = Some(horizontal(image, width, first, last - first, ksize_h, &bounds_h, &kk_h));
    }
    let source = current.as_ref().unwrap_or(image);
    if need_vertical {
        return vertical(source, height, ksize_v, &bounds_v, &kk_v);
    }
    current.unwrap_or_else(|| image.clone())
}

/// `Image.resize(size, resample)` on an rgb image, reducing_gap unset.
pub fn resize(image: &Rgb, width: usize, height: usize, filter: Filter) -> Rgb {
    if image.width == width && image.height == height {
        return image.clone();
    }
    let area = [0.0, 0.0, image.width as f32, image.height as f32];
    // very tall images are resized in two steps, the height first.
    if image.height > image.width * 100 && height < image.height {
        let tall = resample(image, image.width, height, filter, [0.0, 0.0, image.width as f32, image.height as f32]);
        return resample(&tall, width, height, filter, [area[0], 0.0, area[2], height as f32]);
    }
    resample(image, width, height, filter, area)
}

/// `Image.transform(size, PERSPECTIVE, coefficients, BICUBIC)`, `ImagingGenericTransform` with
/// `bicubic_filter32RGB`, pixels outside the source stay black.
pub fn perspective_bicubic(image: &Rgb, width: usize, height: usize, a: [f64; 8]) -> Rgb {
    let mut out = Rgb::new(width, height);
    let (xsize, ysize) = (image.width as i32, image.height as i32);
    for y in 0..height {
        for x in 0..width {
            let (xo, yo) = (x as f64 + 0.5, y as f64 + 0.5);
            let w = a[6] * xo + a[7] * yo + 1.0;
            let xin = (a[0] * xo + a[1] * yo + a[2]) / w;
            let yin = (a[3] * xo + a[4] * yo + a[5]) / w;
            if let Some(pixel) = bicubic_sample(image, xsize, ysize, xin, yin) {
                let o = (y * width + x) * 3;
                out.data[o..o + 3].copy_from_slice(&pixel);
            }
        }
    }
    out
}

// `BICUBIC_HEAD`, `BICUBIC_BODY` and `bicubic_filter32RGB` of `Geometry.c`: columns clamp to the
// edge, the first row too, and rows past the bottom repeat the row above.
fn bicubic_sample(image: &Rgb, xsize: i32, ysize: i32, xin: f64, yin: f64) -> Option<[u8; 3]> {
    if xin < 0.0 || xin >= xsize as f64 || yin < 0.0 || yin >= ysize as f64 {
        return None;
    }
    let (xin, yin) = (xin - 0.5, yin - 0.5);
    let floor = |v: f64| if v < 0.0 { v.floor() as i32 } else { v as i32 };
    let (x, y) = (floor(xin), floor(yin));
    let (dx, dy) = (xin - x as f64, yin - y as f64);
    let (x, y) = (x - 1, y - 1);
    let clip = |v: i32, size: i32| v.clamp(0, size - 1) as usize;
    let columns = [clip(x, xsize), clip(x + 1, xsize), clip(x + 2, xsize), clip(x + 3, xsize)];
    let cubic = |v1: f64, v2: f64, v3: f64, v4: f64, d: f64| -> f64 {
        let p1 = v2;
        let p2 = -v1 + v3;
        let p3 = 2.0 * (v1 - v2) + v3 - v4;
        let p4 = -v1 + v2 - v3 + v4;
        p1 + d * (p2 + d * (p3 + d * p4))
    };
    let mut pixel = [0u8; 3];
    for (c, value) in pixel.iter_mut().enumerate() {
        let row = |yy: usize| {
            let at = |xx: usize| image.data[(yy * image.width + xx) * 3 + c] as f64;
            cubic(at(columns[0]), at(columns[1]), at(columns[2]), at(columns[3]), dx)
        };
        let v1 = row(clip(y, ysize));
        let inside = |yy: i32| yy >= 0 && yy < ysize;
        let v2 = if inside(y + 1) { row((y + 1) as usize) } else { v1 };
        let v3 = if inside(y + 2) { row((y + 2) as usize) } else { v2 };
        let v4 = if inside(y + 3) { row((y + 3) as usize) } else { v3 };
        let v = cubic(v1, v2, v3, v4, dy);
        *value = if v <= 0.0 {
            0
        } else if v >= 255.0 {
            255
        } else {
            v as u8
        };
    }
    Some(pixel)
}
