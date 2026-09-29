//! `rgbaToThumbHash` of the `thumbhash` package, with javascript's double math and `Math.round`.

use std::f64::consts::PI;

/// `Math.round`: halves go up.
fn round(x: f64) -> i64 {
    (x + 0.5).floor() as i64
}

fn encode_channel(channel: &[f64], w: usize, h: usize, nx: usize, ny: usize) -> (f64, Vec<f64>, f64) {
    let mut dc = 0.0;
    let mut ac = Vec::new();
    let mut scale: f64 = 0.0;
    // the cosines the package recomputes for every coefficient, the same expressions computed once.
    let fx: Vec<Vec<f64>> =
        (0..nx).map(|cx| (0..w).map(|x| (PI / w as f64 * cx as f64 * (x as f64 + 0.5)).cos()).collect()).collect();
    let fy: Vec<Vec<f64>> =
        (0..ny).map(|cy| (0..h).map(|y| (PI / h as f64 * cy as f64 * (y as f64 + 0.5)).cos()).collect()).collect();
    for cy in 0..ny {
        let mut cx = 0;
        while cx * ny < nx * (ny - cy) {
            let mut f = 0.0;
            let fx = &fx[cx];
            for (y, &fy) in fy[cy].iter().enumerate() {
                let row = &channel[y * w..(y + 1) * w];
                for (value, fx) in row.iter().zip(fx) {
                    f += value * fx * fy;
                }
            }
            f /= (w * h) as f64;
            if cx > 0 || cy > 0 {
                ac.push(f);
                scale = scale.max(f.abs());
            } else {
                dc = f;
            }
            cx += 1;
        }
    }
    if scale != 0.0 {
        for value in &mut ac {
            *value = 0.5 + 0.5 / scale * *value;
        }
    }
    (dc, ac, scale)
}

pub fn rgba_to_thumb_hash(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    let pixels = w * h;
    let (mut avg_r, mut avg_g, mut avg_b, mut avg_a) = (0.0, 0.0, 0.0, 0.0);
    for i in 0..pixels {
        let j = i * 4;
        let alpha = f64::from(rgba[j + 3]) / 255.0;
        avg_r += alpha / 255.0 * f64::from(rgba[j]);
        avg_g += alpha / 255.0 * f64::from(rgba[j + 1]);
        avg_b += alpha / 255.0 * f64::from(rgba[j + 2]);
        avg_a += alpha;
    }
    if avg_a != 0.0 {
        avg_r /= avg_a;
        avg_g /= avg_a;
        avg_b /= avg_a;
    }

    let has_alpha = avg_a < pixels as f64;
    let l_limit = if has_alpha { 5.0 } else { 7.0 };
    let longest = w.max(h) as f64;
    let lx = round(l_limit * w as f64 / longest).max(1) as usize;
    let ly = round(l_limit * h as f64 / longest).max(1) as usize;
    let (mut l, mut p, mut q, mut a) = (vec![0.0; pixels], vec![0.0; pixels], vec![0.0; pixels], vec![0.0; pixels]);
    for i in 0..pixels {
        let j = i * 4;
        let alpha = f64::from(rgba[j + 3]) / 255.0;
        let r = avg_r * (1.0 - alpha) + alpha / 255.0 * f64::from(rgba[j]);
        let g = avg_g * (1.0 - alpha) + alpha / 255.0 * f64::from(rgba[j + 1]);
        let b = avg_b * (1.0 - alpha) + alpha / 255.0 * f64::from(rgba[j + 2]);
        l[i] = (r + g + b) / 3.0;
        p[i] = (r + g) / 2.0 - b;
        q[i] = r - g;
        a[i] = alpha;
    }

    let (l_dc, l_ac, l_scale) = encode_channel(&l, w, h, lx.max(3), ly.max(3));
    let (p_dc, p_ac, p_scale) = encode_channel(&p, w, h, 3, 3);
    let (q_dc, q_ac, q_scale) = encode_channel(&q, w, h, 3, 3);
    let alpha = has_alpha.then(|| encode_channel(&a, w, h, 5, 5));

    let is_landscape = w > h;
    let header24 = round(63.0 * l_dc)
        | (round(31.5 + 31.5 * p_dc) << 6)
        | (round(31.5 + 31.5 * q_dc) << 12)
        | (round(31.0 * l_scale) << 18)
        | (i64::from(has_alpha) << 23);
    let header16 = (if is_landscape { ly } else { lx }) as i64
        | (round(63.0 * p_scale) << 3)
        | (round(63.0 * q_scale) << 9)
        | (i64::from(is_landscape) << 15);
    let mut hash: Vec<i64> = vec![header24 & 255, (header24 >> 8) & 255, header24 >> 16, header16 & 255, header16 >> 8];
    let ac_start = if has_alpha { 6 } else { 5 };
    if let Some((a_dc, _, a_scale)) = &alpha {
        hash.push(round(15.0 * a_dc) | (round(15.0 * a_scale) << 4));
    }

    let mut channels = vec![l_ac, p_ac, q_ac];
    if let Some((_, a_ac, _)) = alpha {
        channels.push(a_ac);
    }
    let mut index = 0usize;
    for ac in channels {
        for f in ac {
            let slot = ac_start + (index >> 1);
            if hash.len() <= slot {
                hash.resize(slot + 1, 0);
            }
            hash[slot] |= round(15.0 * f) << ((index & 1) << 2);
            index += 1;
        }
    }
    // `new Uint8Array(hash)` keeps the low byte.
    hash.into_iter().map(|byte| byte as u8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(w: usize, h: usize, alpha: bool) -> Vec<u8> {
        (0..w * h)
            .flat_map(|i| {
                [
                    (i * 37 % 256) as u8,
                    (i * 91 % 256) as u8,
                    (i * 13 % 256) as u8,
                    if alpha { (i * 53 % 256) as u8 } else { 255 },
                ]
            })
            .collect()
    }

    #[test]
    fn matches_the_javascript_package() {
        // `rgbaToThumbHash` of thumbhash on the same patterns.
        assert_eq!(
            rgba_to_thumb_hash(16, 9, &pattern(16, 9, false)),
            [31, 248, 5, 12, 132, 73, 86, 103, 37, 167, 132, 163, 90, 1, 2, 169, 172, 111, 45]
        );
        assert_eq!(
            rgba_to_thumb_hash(7, 13, &pattern(7, 13, true)),
            [31, 248, 133, 27, 14, 7, 144, 119, 89, 135, 88, 128, 167, 8, 118, 119, 67, 106, 131, 160, 163, 39, 82]
        );
    }
}
