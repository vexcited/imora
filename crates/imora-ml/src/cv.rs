// the opencv 4.11 routines the models preprocess with, on 8 bit images laid out like a numpy
// `HxWxC` array: `resize` (`INTER_LINEAR`, `INTER_AREA`), `warpAffine` (`INTER_LINEAR`, a black
// border) and `dnn::NMSBoxes`. the fixed point arithmetic follows opencv's generic code paths,
// which is what its python wheel runs for these inputs (ipp is skipped for them).

/// an 8 bit image with `channels` interleaved samples per pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct Mat {
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub data: Vec<u8>,
}

/// a borrowed image, what the routines read from without copying it.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub data: &'a [u8],
}

impl Mat {
    pub fn view(&self) -> View<'_> {
        View { width: self.width, height: self.height, channels: self.channels, data: &self.data }
    }

    pub fn new(width: usize, height: usize, channels: usize) -> Self {
        Self { width, height, channels, data: vec![0; width * height * channels] }
    }
}

impl<'a> View<'a> {
    fn row(&self, y: usize) -> &'a [u8] {
        let step = self.width * self.channels;
        &self.data[y * step..(y + 1) * step]
    }

    fn to_mat(self) -> Mat {
        Mat { width: self.width, height: self.height, channels: self.channels, data: self.data.to_vec() }
    }
}

/// `cvRound` of a double, half to even like `lrint`.
fn round_f64(value: f64) -> i32 {
    value.round_ties_even() as i32
}

fn round_f32(value: f32) -> i32 {
    value.round_ties_even() as i32
}

fn saturate_short(value: f32) -> i16 {
    round_f32(value).clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

fn saturate_u8(value: f32) -> u8 {
    round_f32(value).clamp(0, 255) as u8
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpolation {
    Linear,
    Area,
}

const RESIZE_COEF_BITS: u32 = 11;
const RESIZE_COEF_SCALE: f32 = (1 << RESIZE_COEF_BITS) as f32;

/// `cv::resize(src, (width, height), interpolation)`.
pub fn resize(src: &View<'_>, width: usize, height: usize, interpolation: Interpolation) -> Mat {
    if src.width == width && src.height == height {
        return src.to_mat();
    }
    let inv_x = width as f64 / src.width as f64;
    let inv_y = height as f64 / src.height as f64;
    let (scale_x, scale_y) = (1.0 / inv_x, 1.0 / inv_y);
    let (iscale_x, iscale_y) = (round_f64(scale_x), round_f64(scale_y));
    let area_fast =
        (scale_x - iscale_x as f64).abs() < f64::EPSILON && (scale_y - iscale_y as f64).abs() < f64::EPSILON;

    let mut interpolation = interpolation;
    // halving is the same in both, opencv takes the area path.
    if interpolation == Interpolation::Linear && area_fast && iscale_x == 2 && iscale_y == 2 {
        interpolation = Interpolation::Area;
    }
    if interpolation == Interpolation::Area && scale_x >= 1.0 && scale_y >= 1.0 {
        if area_fast {
            return resize_area_fast(src, width, height, iscale_x as usize, iscale_y as usize);
        }
        return resize_area(src, width, height, scale_x, scale_y);
    }
    resize_linear(src, width, height, scale_x, scale_y, inv_x, inv_y, interpolation == Interpolation::Area)
}

#[allow(clippy::too_many_arguments)]
fn resize_linear(
    src: &View<'_>,
    width: usize,
    height: usize,
    scale_x: f64,
    scale_y: f64,
    inv_x: f64,
    inv_y: f64,
    area_mode: bool,
) -> Mat {
    let cn = src.channels;
    let (mut xmin, mut xmax) = (0usize, width);
    let mut xofs = vec![0usize; width * cn];
    let mut alpha = vec![0i32; width * cn * 2];
    for dx in 0..width {
        let (mut sx, mut fx);
        if !area_mode {
            let f = ((dx as f64 + 0.5) * scale_x - 0.5) as f32;
            sx = f.floor() as i32;
            fx = f - sx as f32;
        } else {
            sx = (dx as f64 * scale_x).floor() as i32;
            fx = ((dx + 1) as f64 - (sx + 1) as f64 * inv_x) as f32;
            fx = if fx <= 0.0 { 0.0 } else { fx - fx.floor() };
        }
        if sx < 0 {
            xmin = dx + 1;
            fx = 0.0;
            sx = 0;
        }
        if sx + 1 >= src.width as i32 {
            xmax = xmax.min(dx);
            if sx >= src.width as i32 - 1 {
                fx = 0.0;
                sx = src.width as i32 - 1;
            }
        }
        let a = [saturate_short((1.0 - fx) * RESIZE_COEF_SCALE) as i32, saturate_short(fx * RESIZE_COEF_SCALE) as i32];
        for k in 0..cn {
            xofs[dx * cn + k] = sx as usize * cn + k;
            alpha[(dx * cn + k) * 2] = a[0];
            alpha[(dx * cn + k) * 2 + 1] = a[1];
        }
    }
    let _ = xmin;
    let mut yofs = vec![0i32; height];
    let mut beta = vec![0i32; height * 2];
    for dy in 0..height {
        let (sy, mut fy);
        if !area_mode {
            let f = ((dy as f64 + 0.5) * scale_y - 0.5) as f32;
            sy = f.floor() as i32;
            fy = f - sy as f32;
        } else {
            sy = (dy as f64 * scale_y).floor() as i32;
            fy = ((dy + 1) as f64 - (sy + 1) as f64 * inv_y) as f32;
            fy = if fy <= 0.0 { 0.0 } else { fy - fy.floor() };
        }
        yofs[dy] = sy;
        beta[dy * 2] = saturate_short((1.0 - fy) * RESIZE_COEF_SCALE) as i32;
        beta[dy * 2 + 1] = saturate_short(fy * RESIZE_COEF_SCALE) as i32;
    }

    // `HResizeLinear`: each source row weighted into an int row, the right edge copied at full weight.
    let row_width = width * cn;
    let edge = (xmax * cn).min(row_width);
    let hresize = |sy: usize, out: &mut [i32]| {
        let s = src.row(sy);
        for (value, (&sx, a)) in out[..edge].iter_mut().zip(xofs.iter().zip(alpha.as_chunks::<2>().0)) {
            *value = s[sx] as i32 * a[0] + s[sx + cn] as i32 * a[1];
        }
        for (value, &sx) in out[edge..].iter_mut().zip(&xofs[edge..]) {
            *value = s[sx] as i32 * (1 << RESIZE_COEF_BITS);
        }
    };
    let clip = |y: i32| y.clamp(0, src.height as i32 - 1) as usize;

    let mut dst = Mat::new(width, height, cn);
    // the two source rows of the last output row, reused when the next one reads them again.
    let mut rows = [(usize::MAX, vec![0i32; row_width]), (usize::MAX, vec![0i32; row_width])];
    for dy in 0..height {
        let wanted = [clip(yofs[dy]), clip(yofs[dy] + 1)];
        if rows[0].0 != wanted[0] {
            if rows[1].0 == wanted[0] {
                rows.swap(0, 1);
            } else {
                hresize(wanted[0], &mut rows[0].1);
                rows[0].0 = wanted[0];
            }
        }
        if rows[1].0 != wanted[1] {
            if wanted[1] == wanted[0] {
                let (first, second) = rows.split_at_mut(1);
                second[0].1.copy_from_slice(&first[0].1);
            } else {
                hresize(wanted[1], &mut rows[1].1);
            }
            rows[1].0 = wanted[1];
        }
        // `VResizeLinear<uchar>`: both 8 bit paths drop 4 bits, keep the high half of the product and round.
        let (b0, b1) = (beta[dy * 2], beta[dy * 2 + 1]);
        let out = &mut dst.data[dy * row_width..(dy + 1) * row_width];
        for ((value, &r0), &r1) in out.iter_mut().zip(&rows[0].1).zip(&rows[1].1) {
            let v = ((b0 * (r0 >> 4)) >> 16) + ((b1 * (r1 >> 4)) >> 16) + 2;
            *value = (v >> 2) as u8;
        }
    }
    dst
}

/// `resizeAreaFast_`: whole-number shrinks average each block.
fn resize_area_fast(src: &View<'_>, width: usize, height: usize, scale_x: usize, scale_y: usize) -> Mat {
    let cn = src.channels;
    let area = scale_x * scale_y;
    let scale = 1.0f32 / area as f32;
    let dwidth1 = (src.width / scale_x) * cn;
    let row_width = width * cn;
    let src_width = src.width * cn;
    let fast = scale_x == 2 && scale_y == 2 && matches!(cn, 1 | 3 | 4);
    let mut dst = Mat::new(width, height, cn);
    for dy in 0..height {
        let sy0 = dy * scale_y;
        let out = dy * row_width;
        if sy0 >= src.height {
            continue;
        }
        let w = if sy0 + scale_y <= src.height { dwidth1 } else { 0 };
        let mut dx = 0;
        while dx < w {
            let sx = (dx / cn) * scale_x * cn + dx % cn;
            if fast {
                let (s, n) = (src.row(sy0), src.row(sy0 + 1));
                let sum = s[sx] as u32 + s[sx + cn] as u32 + n[sx] as u32 + n[sx + cn] as u32;
                dst.data[out + dx] = ((sum + 2) >> 2) as u8;
            } else {
                let mut sum = 0i32;
                for y in 0..scale_y {
                    for x in 0..scale_x {
                        sum += src.row(sy0 + y)[sx + x * cn] as i32;
                    }
                }
                dst.data[out + dx] = saturate_u8(sum as f32 * scale);
            }
            dx += 1;
        }
        while dx < row_width {
            let sx0 = (dx / cn) * scale_x * cn + dx % cn;
            let (mut sum, mut count) = (0i32, 0i32);
            for y in 0..scale_y {
                if sy0 + y >= src.height {
                    break;
                }
                let s = src.row(sy0 + y);
                let mut sx = 0;
                while sx < scale_x * cn {
                    if sx0 + sx >= src_width {
                        break;
                    }
                    sum += s[sx0 + sx] as i32;
                    count += 1;
                    sx += cn;
                }
            }
            dst.data[out + dx] = if count == 0 { 0 } else { saturate_u8(sum as f32 / count as f32) };
            dx += 1;
        }
    }
    dst
}

struct Decimate {
    si: usize,
    di: usize,
    alpha: f32,
}

// `computeResizeAreaTab`.
fn area_table(ssize: usize, dsize: usize, cn: usize, scale: f64) -> Vec<Decimate> {
    let mut tab = Vec::new();
    for dx in 0..dsize {
        let fsx1 = dx as f64 * scale;
        let fsx2 = fsx1 + scale;
        let cell = scale.min(ssize as f64 - fsx1);
        let mut sx1 = fsx1.ceil() as i64;
        let mut sx2 = fsx2.floor() as i64;
        sx2 = sx2.min(ssize as i64 - 1);
        sx1 = sx1.min(sx2);
        if sx1 as f64 - fsx1 > 1e-3 {
            tab.push(Decimate { di: dx * cn, si: (sx1 - 1) as usize * cn, alpha: ((sx1 as f64 - fsx1) / cell) as f32 });
        }
        for sx in sx1..sx2 {
            tab.push(Decimate { di: dx * cn, si: sx as usize * cn, alpha: (1.0 / cell) as f32 });
        }
        if fsx2 - sx2 as f64 > 1e-3 {
            tab.push(Decimate {
                di: dx * cn,
                si: sx2 as usize * cn,
                alpha: ((fsx2 - sx2 as f64).min(1.0).min(cell) / cell) as f32,
            });
        }
    }
    tab
}

/// `resizeArea_<uchar, float>`: shrinks by a fraction weigh every covered pixel by its overlap.
fn resize_area(src: &View<'_>, width: usize, height: usize, scale_x: f64, scale_y: f64) -> Mat {
    let cn = src.channels;
    let xtab = area_table(src.width, width, cn, scale_x);
    let ytab = area_table(src.height, height, 1, scale_y);
    let row_width = width * cn;
    let mut dst = Mat::new(width, height, cn);
    let mut sum = vec![0f32; row_width];
    let mut buf = vec![0f32; row_width];
    let store = |sum: &[f32], dst: &mut Mat, dy: usize| {
        for (x, value) in sum.iter().enumerate() {
            dst.data[dy * row_width + x] = saturate_u8(*value);
        }
    };
    let mut prev_dy = ytab.first().map_or(0, |t| t.di);
    for entry in &ytab {
        let (beta, dy, sy) = (entry.alpha, entry.di, entry.si);
        buf.iter_mut().for_each(|v| *v = 0.0);
        let s = src.row(sy);
        for t in &xtab {
            for c in 0..cn {
                buf[t.di + c] += s[t.si + c] as f32 * t.alpha;
            }
        }
        if dy != prev_dy {
            store(&sum, &mut dst, prev_dy);
            for (x, value) in sum.iter_mut().enumerate() {
                *value = beta * buf[x];
            }
            prev_dy = dy;
        } else {
            for (x, value) in sum.iter_mut().enumerate() {
                *value += beta * buf[x];
            }
        }
    }
    store(&sum, &mut dst, prev_dy);
    dst
}

const INTER_BITS: i32 = 5;
const INTER_TAB_SIZE: i32 = 1 << INTER_BITS;
const REMAP_COEF_BITS: i32 = 15;
const AB_BITS: i32 = 10;

/// `cv::warpAffine(src, matrix, (width, height))`: bilinear, the forward matrix inverted, outside
/// pixels black.
pub fn warp_affine(src: &View<'_>, matrix: [f64; 6], width: usize, height: usize) -> Mat {
    let mut m = matrix;
    let d = m[0] * m[4] - m[1] * m[3];
    let d = if d != 0.0 { 1.0 / d } else { 0.0 };
    let (a11, a22) = (m[4] * d, m[0] * d);
    m[0] = a11;
    m[1] *= -d;
    m[3] *= -d;
    m[4] = a22;
    let b1 = -m[0] * m[2] - m[1] * m[5];
    let b2 = -m[3] * m[2] - m[4] * m[5];
    m[2] = b1;
    m[5] = b2;

    let ab_scale = (1 << AB_BITS) as f64;
    let round_delta = (1 << AB_BITS) / INTER_TAB_SIZE / 2;
    let adelta: Vec<i32> = (0..width).map(|x| round_f64(m[0] * x as f64 * ab_scale)).collect();
    let bdelta: Vec<i32> = (0..width).map(|x| round_f64(m[3] * x as f64 * ab_scale)).collect();

    let cn = src.channels;
    let (sw, sh) = (src.width as i32, src.height as i32);
    let mut dst = Mat::new(width, height, cn);
    for y in 0..height {
        let x0 = round_f64((m[1] * y as f64 + m[2]) * ab_scale) + round_delta;
        let y0 = round_f64((m[4] * y as f64 + m[5]) * ab_scale) + round_delta;
        for x in 0..width {
            let xx = (x0 + adelta[x]) >> (AB_BITS - INTER_BITS);
            let yy = (y0 + bdelta[x]) >> (AB_BITS - INTER_BITS);
            let sx = (xx >> INTER_BITS).clamp(i16::MIN as i32, i16::MAX as i32);
            let sy = (yy >> INTER_BITS).clamp(i16::MIN as i32, i16::MAX as i32);
            let (tx, ty) = (xx & (INTER_TAB_SIZE - 1), yy & (INTER_TAB_SIZE - 1));
            // `BilinearTab_i`: products of `1 - t` and `t` in 1/32 steps, exact in 15 bits.
            let w = [
                (INTER_TAB_SIZE - ty) * (INTER_TAB_SIZE - tx) * 32,
                (INTER_TAB_SIZE - ty) * tx * 32,
                ty * (INTER_TAB_SIZE - tx) * 32,
                ty * tx * 32,
            ];
            let out = (y * width + x) * cn;
            if sx >= sw || sx + 1 < 0 || sy >= sh || sy + 1 < 0 {
                continue;
            }
            let sample = |px: i32, py: i32, c: usize| -> i32 {
                if px < 0 || py < 0 || px >= sw || py >= sh {
                    0
                } else {
                    src.data[(py as usize * src.width + px as usize) * cn + c] as i32
                }
            };
            for c in 0..cn {
                let t = sample(sx, sy, c) * w[0]
                    + sample(sx + 1, sy, c) * w[1]
                    + sample(sx, sy + 1, c) * w[2]
                    + sample(sx + 1, sy + 1, c) * w[3];
                dst.data[out + c] = ((t + (1 << (REMAP_COEF_BITS - 1))) >> REMAP_COEF_BITS).clamp(0, 255) as u8;
            }
        }
    }
    dst
}

/// `cv::dnn::NMSBoxes` over `Rect2d` boxes `[x, y, width, height]`, the kept indices by score.
pub fn nms_boxes(boxes: &[[f64; 4]], scores: &[f32], score_threshold: f32, nms_threshold: f32) -> Vec<usize> {
    let mut order: Vec<(f32, usize)> =
        scores.iter().enumerate().filter(|(_, s)| **s > score_threshold).map(|(i, s)| (*s, i)).collect();
    // `std::stable_sort` with `SortScorePairDescend`.
    order.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let overlap = |a: &[f64; 4], b: &[f64; 4]| -> f32 {
        let (aa, ab) = (a[2] * a[3], b[2] * b[3]);
        if aa + ab <= f64::EPSILON {
            return 1.0 - 0.0;
        }
        let x1 = a[0].max(b[0]);
        let y1 = a[1].max(b[1]);
        let w = (a[0] + a[2]).min(b[0] + b[2]) - x1;
        let h = (a[1] + a[3]).min(b[1] + b[3]) - y1;
        let inter = if w <= 0.0 || h <= 0.0 { 0.0 } else { w * h };
        1.0 - (1.0 - inter / (aa + ab - inter)) as f32
    };
    let mut kept: Vec<usize> = Vec::new();
    for (_, index) in order {
        if kept.iter().all(|&k| overlap(&boxes[index], &boxes[k]) <= nms_threshold) {
            kept.push(index);
        }
    }
    kept
}
