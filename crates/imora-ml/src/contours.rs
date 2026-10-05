// the opencv 4.14 routines the text detector's db post processing runs: `dilate` with a 2x2 kernel,
// `findContours(RETR_LIST, CHAIN_APPROX_SIMPLE)` (the suzuki scanner of `contours_new.cpp`),
// `minAreaRect` (sklansky's `convexHull` then `rotatingCalipers`), `boxPoints`, `fillPoly` with
// `LINE_8` and `mean` under a mask. each keeps opencv's arithmetic, float where it is float.

/// `cv::dilate(mask, np.ones((2, 2)))`: the anchor is the kernel's center `(1, 1)`, so each pixel
/// takes the max of itself and its left, upper and upper left neighbors. the border never wins.
pub fn dilate_2x2(mask: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut out = vec![0u8; mask.len()];
    for y in 0..height {
        for x in 0..width {
            let mut value = mask[y * width + x];
            if x > 0 {
                value = value.max(mask[y * width + x - 1]);
            }
            if y > 0 {
                value = value.max(mask[(y - 1) * width + x]);
                if x > 0 {
                    value = value.max(mask[(y - 1) * width + x - 1]);
                }
            }
            out[y * width + x] = value;
        }
    }
    out
}

const CHAIN_DELTAS: [(i32, i32); 8] = [(1, 0), (1, -1), (0, -1), (-1, -1), (-1, 0), (-1, 1), (0, 1), (1, 1)];
const NEW_FLAG: i8 = 2;
const RIGHT_FLAG: i8 = (2u8 | 0x80) as i8;

struct Scanner {
    image: Vec<i8>,
    width: usize,
    height: usize,
    x: usize,
    y: usize,
}

impl Scanner {
    fn delta(&self, s: i32) -> isize {
        let (dx, dy) = CHAIN_DELTAS[(s % 8) as usize];
        dx as isize + dy as isize * self.width as isize
    }

    fn at(&self, index: isize) -> i8 {
        self.image[index as usize]
    }

    /// `ContourScanner_::findNext` in the plain list mode.
    fn next(&mut self) -> Option<Vec<[i32; 2]>> {
        let (width, height) = (self.width - 1, self.height - 1);
        let (mut x, mut y) = (self.x, self.y);
        let mut prev = self.image[y * self.width + x - 1] as i32;
        while y < height {
            let mut p = 0i32;
            while x < width {
                // `findNextX`: the first pixel that differs from the one before it.
                while x < width {
                    p = self.image[y * self.width + x] as i32;
                    if p != prev {
                        break;
                    }
                    x += 1;
                }
                if x >= width {
                    break;
                }
                // `contourScan`: an outer border starts on 0 then 1, a hole on something then 0.
                let is_hole = if prev == 0 && p == 1 {
                    false
                } else if p != 0 || prev < 1 {
                    prev = p;
                    x += 1;
                    continue;
                } else {
                    true
                };
                let contour = self.fetch(x - is_hole as usize, y, is_hole);
                self.x = x + 1;
                self.y = y;
                return Some(contour);
            }
            x = 1;
            prev = 0;
            y += 1;
        }
        self.x = x;
        self.y = y;
        None
    }

    /// `icvFetchContourEx` with `CHAIN_APPROX_SIMPLE`: a point wherever the direction changes.
    fn fetch(&mut self, start_x: usize, start_y: usize, is_hole: bool) -> Vec<[i32; 2]> {
        let i0 = (start_y * self.width + start_x) as isize;
        // the scanner's one pixel border comes off through the `(-1, -1)` offset.
        let mut pt = [start_x as i32 - 1, start_y as i32 - 1];
        let mut points = Vec::new();
        let mut s_end: i32 = if is_hole { 0 } else { 4 };
        let mut s = s_end;
        let mut i1;
        loop {
            s = (s - 1) & 7;
            i1 = i0 + self.delta(s);
            if self.at(i1) != 0 || s == s_end {
                break;
            }
        }
        if s == s_end {
            self.image[i0 as usize] = RIGHT_FLAG;
            points.push(pt);
            return points;
        }
        let mut i3 = i0;
        let mut i4 = i0;
        let mut prev_s = s ^ 4;
        loop {
            s_end = s;
            s = s.min(15);
            while s < 15 {
                s += 1;
                i4 = i3 + self.delta(s);
                if self.at(i4) != 0 {
                    break;
                }
            }
            s &= 7;
            if ((s - 1) as u32) < s_end as u32 {
                self.image[i3 as usize] = RIGHT_FLAG;
            } else if self.at(i3) == 1 {
                self.image[i3 as usize] = NEW_FLAG;
            }
            if s != prev_s {
                points.push(pt);
            }
            prev_s = s;
            pt[0] += CHAIN_DELTAS[s as usize].0;
            pt[1] += CHAIN_DELTAS[s as usize].1;
            if i4 == i0 && i3 == i1 {
                break;
            }
            i3 = i4;
            s = (s + 4) & 7;
        }
        points
    }
}

/// `cv::findContours(mask, RETR_LIST, CHAIN_APPROX_SIMPLE)`. every contour is prepended to the
/// root of opencv's tree, so they come out newest first.
pub fn find_contours(mask: &[u8], width: usize, height: usize) -> Vec<Vec<[i32; 2]>> {
    let (w, h) = (width + 2, height + 2);
    let mut image = vec![0i8; w * h];
    for y in 0..height {
        for x in 0..width {
            if mask[y * width + x] != 0 {
                image[(y + 1) * w + x + 1] = 1;
            }
        }
    }
    let mut scanner = Scanner { image, width: w, height: h, x: 1, y: 1 };
    let mut contours = Vec::new();
    while let Some(contour) = scanner.next() {
        contours.push(contour);
    }
    contours.reverse();
    contours
}

fn sign(value: i64) -> i32 {
    (value > 0) as i32 - (value < 0) as i32
}

/// `Sklansky_<int, int64>` over points sorted by x then y, one quarter of the hull.
fn sklansky(points: &[[i32; 2]], start: isize, end: isize, nsign: i32, sign2: i32) -> Vec<isize> {
    let incr = if end > start { 1 } else { -1 };
    let (mut pprev, mut pcur) = (start, start + incr);
    let mut pnext = pcur + incr;
    let mut stack = vec![0isize; points.len() + 2];
    if start == end || points[start as usize] == points[end as usize] {
        stack.truncate(1);
        stack[0] = start;
        return stack;
    }
    stack[0] = pprev;
    stack[1] = pcur;
    stack[2] = pnext;
    let mut size = 3usize;
    let end = end + incr;
    while pnext != end {
        let cury = points[pcur as usize][1];
        let nexty = points[pnext as usize][1];
        let by = nexty - cury;
        if sign(by as i64) != nsign {
            let ax = points[pcur as usize][0] - points[pprev as usize][0];
            let bx = points[pnext as usize][0] - points[pcur as usize][0];
            let ay = cury - points[pprev as usize][1];
            let convexity = ay as i64 * bx as i64 - ax as i64 * by as i64;
            if sign(convexity) == sign2 && (ax != 0 || ay != 0) {
                pprev = pcur;
                pcur = pnext;
                pnext += incr;
                stack[size] = pnext;
                size += 1;
            } else if pprev == start {
                pcur = pnext;
                stack[1] = pcur;
                pnext += incr;
                stack[2] = pnext;
            } else {
                stack[size - 2] = pnext;
                pcur = pprev;
                pprev = stack[size - 4];
                size -= 1;
            }
        } else {
            pnext += incr;
            stack[size - 1] = pnext;
        }
    }
    stack.truncate(size - 1);
    stack
}

/// `cv::convexHull(points, hull, clockwise=false, returnPoints=true)` on integer points.
pub fn convex_hull(points: &[[i32; 2]]) -> Vec<[i32; 2]> {
    let total = points.len();
    if total == 0 {
        return Vec::new();
    }
    // `CHullCmpPoints`: x, then y, then the position in the input.
    let mut order: Vec<usize> = (0..total).collect();
    order.sort_by(|&a, &b| points[a][0].cmp(&points[b][0]).then(points[a][1].cmp(&points[b][1])).then(a.cmp(&b)));
    let sorted: Vec<[i32; 2]> = order.iter().map(|&i| points[i]).collect();
    let (mut miny, mut maxy) = (0usize, 0usize);
    for i in 1..total {
        let y = sorted[i][1];
        if sorted[miny][1] > y {
            miny = i;
        }
        if sorted[maxy][1] < y {
            maxy = i;
        }
    }

    let mut hull: Vec<usize> = Vec::new();
    if sorted[0] == sorted[total - 1] {
        hull.push(0);
    } else {
        let last = total as isize - 1;
        // the upper half, counterclockwise so the right part comes first.
        let tr = sklansky(&sorted, 0, maxy as isize, -1, 1);
        let tl = sklansky(&sorted, last, maxy as isize, -1, -1);
        for &i in &tl[..tl.len() - 1] {
            hull.push(order[i as usize]);
        }
        for i in (1..tr.len()).rev() {
            hull.push(order[tr[i] as usize]);
        }
        let stop = if tr.len() > 2 {
            tr[1]
        } else if tl.len() > 2 {
            tl[tl.len() - 2]
        } else {
            -1
        };

        let bl = sklansky(&sorted, 0, miny as isize, 1, -1);
        let br = sklansky(&sorted, last, miny as isize, 1, 1);
        let (mut bl_count, mut br_count) = (bl.len(), br.len());
        if stop >= 0 {
            let check = if bl_count > 2 {
                bl[1]
            } else if bl_count + br_count > 2 {
                br[2 - bl_count]
            } else {
                -1
            };
            if check == stop || (check >= 0 && sorted[check as usize] == sorted[stop as usize]) {
                // every point on one line: the bottom mirrors the top but for the ends.
                bl_count = bl_count.min(2);
                br_count = br_count.min(2);
            }
        }
        for &i in &bl[..bl_count - 1] {
            hull.push(order[i as usize]);
        }
        for i in (1..br_count).rev() {
            hull.push(order[br[i] as usize]);
        }

        // shift the output so the indices ascend or descend, when they can.
        let nout = hull.len();
        if nout >= 3 {
            let (mut min_idx, mut max_idx, mut lt) = (0usize, 0usize, 0i64);
            for i in 1..nout {
                let idx = hull[i];
                lt += (hull[i - 1] < idx) as i64;
                if lt > 1 && lt <= i as i64 - 2 {
                    break;
                }
                if idx < hull[min_idx] {
                    min_idx = i;
                }
                if idx > hull[max_idx] {
                    max_idx = i;
                }
            }
            let mmdist = (max_idx as i64 - min_idx as i64).abs();
            if (mmdist == 1 || mmdist == nout as i64 - 1) && (lt <= 1 || lt >= nout as i64 - 2) {
                let ascending = (max_idx + 1) % nout == min_idx;
                let i0 = if ascending { min_idx } else { max_idx };
                if i0 > 0 {
                    let mut shifted = vec![0usize; nout];
                    let (mut j, mut i) = (i0, 0usize);
                    while i < nout {
                        let current = hull[j];
                        shifted[i] = current;
                        let next_j = if j + 1 < nout { j + 1 } else { 0 };
                        if i < nout - 1 && ascending != (current < hull[next_j]) {
                            break;
                        }
                        j = next_j;
                        i += 1;
                    }
                    if i == nout {
                        hull = shifted;
                    }
                }
            }
        }
    }
    hull.into_iter().map(|i| points[i]).collect()
}

/// `cv::RotatedRect`: the center, the size and the angle in degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RotatedRect {
    pub center: [f32; 2],
    pub size: [f32; 2],
    pub angle: f32,
}

/// `a * b + c` as opencv computes it: gcc fuses it into one rounding on aarch64, x86-64 builds
/// without fma round twice.
fn madd(a: f32, b: f32, c: f32) -> f32 {
    if cfg!(target_arch = "aarch64") { a.mul_add(b, c) } else { a * b + c }
}

fn madd64(a: f64, b: f64, c: f64) -> f64 {
    if cfg!(target_arch = "aarch64") { a.mul_add(b, c) } else { a * b + c }
}

/// `rotatingCalipers(points, n, 1, CALIPERS_MINAREARECT, out)`: a corner and the two side vectors.
fn rotating_calipers(points: &[[f32; 2]]) -> [f32; 6] {
    let n = points.len();
    let mut minarea = f32::MAX;
    let mut vect = vec![[0f32; 2]; n];
    let mut inv_length = vec![0f32; n];
    let (mut left, mut bottom, mut right, mut top) = (0usize, 0usize, 0usize, 0usize);
    let mut pt0 = points[0];
    let (mut left_x, mut right_x, mut top_y, mut bottom_y) = (pt0[0], pt0[0], pt0[1], pt0[1]);
    for i in 0..n {
        if pt0[0] < left_x {
            left_x = pt0[0];
            left = i;
        }
        if pt0[0] > right_x {
            right_x = pt0[0];
            right = i;
        }
        if pt0[1] > top_y {
            top_y = pt0[1];
            top = i;
        }
        if pt0[1] < bottom_y {
            bottom_y = pt0[1];
            bottom = i;
        }
        let pt = points[if i + 1 < n { i + 1 } else { 0 }];
        let dx = (pt[0] - pt0[0]) as f64;
        let dy = (pt[1] - pt0[1]) as f64;
        vect[i] = [dx as f32, dy as f32];
        inv_length[i] = (1.0 / madd64(dx, dx, dy * dy).sqrt()) as f32;
        pt0 = pt;
    }

    let mut seq = [bottom, right, top, left];
    let mut best = (0usize, 0f32, 0f32, 0f32, 0f32, 0usize);
    let rotate_cw = |v: [f32; 2]| [v[1], -v[0]];
    for _ in 0..n {
        let rot = [
            vect[seq[0]],
            rotate_cw(vect[seq[1]]),
            [-vect[seq[2]][0], -vect[seq[2]][1]],
            [-vect[seq[3]][1], vect[seq[3]][0]],
        ];
        // `firstVecIsRight`.
        let mut main = 0usize;
        for i in 1..4 {
            let t = rotate_cw(rot[i]);
            if madd(t[0], rot[main][0], t[1] * rot[main][1]) < 0.0 {
                main = i;
            }
        }
        let index = seq[main];
        let lead_x = vect[index][0] * inv_length[index];
        let lead_y = vect[index][1] * inv_length[index];
        let (base_a, base_b) = match main {
            0 => (lead_x, lead_y),
            1 => (lead_y, -lead_x),
            2 => (-lead_x, -lead_y),
            _ => (-lead_y, lead_x),
        };
        seq[main] += 1;
        if seq[main] == n {
            seq[main] = 0;
        }

        let dx = points[seq[1]][0] - points[seq[3]][0];
        let dy = points[seq[1]][1] - points[seq[3]][1];
        let width = madd(dx, base_a, dy * base_b);
        let dx = points[seq[2]][0] - points[seq[0]][0];
        let dy = points[seq[2]][1] - points[seq[0]][1];
        let height = madd(-dx, base_b, dy * base_a);
        let area = width * height;
        if area <= minarea {
            minarea = area;
            best = (seq[3], base_a, width, base_b, height, seq[0]);
        }
    }

    let (leftmost, a1, width, b1, height, lowest) = best;
    let (a2, b2) = (-b1, a1);
    let c1 = madd(a1, points[leftmost][0], points[leftmost][1] * b1);
    let c2 = madd(a2, points[lowest][0], points[lowest][1] * b2);
    let idet = 1.0f32 / madd(a1, b2, -(a2 * b1));
    let px = madd(c1, b2, -(c2 * b1)) * idet;
    let py = madd(a1, c2, -(a2 * c1)) * idet;
    [px, py, a1 * width, b1 * width, a2 * height, b2 * height]
}

/// `cv::minAreaRect` over integer points, the angle in `[-90, 0)`.
pub fn min_area_rect(points: &[[i32; 2]]) -> RotatedRect {
    let hull: Vec<[f32; 2]> = convex_hull(points).iter().map(|p| [p[0] as f32, p[1] as f32]).collect();
    let mut rect = RotatedRect::default();
    let mut angle = -std::f64::consts::PI / 2.0;
    let length = |x: f32, y: f32| madd64(x as f64, x as f64, y as f64 * y as f64).sqrt() as f32;
    if hull.len() > 2 {
        let out = rotating_calipers(&hull);
        rect.center = [out[0] + (out[2] + out[4]) * 0.5, out[1] + (out[3] + out[5]) * 0.5];
        rect.size = [length(out[4], out[5]), length(out[2], out[3])];
        if out[2] == 0.0 && out[3] > 0.0 {
            rect.size.swap(0, 1);
        } else {
            angle = -(out[2] as f64).atan2(out[3] as f64);
        }
    } else if hull.len() == 2 {
        rect.center = [(hull[0][0] + hull[1][0]) * 0.5, (hull[0][1] + hull[1][1]) * 0.5];
        let dx = (hull[0][0] - hull[1][0]) as f64;
        let dy = (hull[0][1] - hull[1][1]) as f64;
        rect.size = [0.0, madd64(dx, dx, dy * dy).sqrt() as f32];
        if dx == 0.0 {
            rect.size.swap(0, 1);
        } else if dy < 0.0 {
            angle = dy.atan2(dx);
            rect.size.swap(0, 1);
        } else if dy > 0.0 {
            angle = -dx.atan2(dy);
        }
    } else if hull.len() == 1 {
        rect.center = hull[0];
    }
    rect.angle = (angle * 180.0 / std::f64::consts::PI) as f32;
    rect
}

/// `cv::boxPoints`, through `RotatedRect::points`.
pub fn box_points(rect: &RotatedRect) -> [[f32; 2]; 4] {
    let angle = rect.angle as f64 * std::f64::consts::PI / 180.0;
    let b = angle.cos() as f32 * 0.5;
    let a = angle.sin() as f32 * 0.5;
    let [cx, cy] = rect.center;
    let [w, h] = rect.size;
    // `center.x - ah - bw` and the like, each product fused into its sum on aarch64.
    let point =
        |x: f32, y: f32, ah: f32, bw: f32, bh: f32, aw: f32| [madd(bw, w, madd(ah, h, x)), madd(aw, w, madd(bh, h, y))];
    [point(cx, cy, -a, -b, b, -a), point(cx, cy, a, -b, -b, -a), point(cx, cy, a, b, -b, a), point(cx, cy, -a, b, b, a)]
}

/// `clipLine(Size2l, Point2l&, Point2l&)`, false when the line misses the image.
fn clip_line(width: i64, height: i64, p1: &mut [i64; 2], p2: &mut [i64; 2]) -> bool {
    let (right, bottom) = (width - 1, height - 1);
    if width <= 0 || height <= 0 {
        return false;
    }
    let code = |p: &[i64; 2]| {
        (p[0] < 0) as i32 + (p[0] > right) as i32 * 2 + (p[1] < 0) as i32 * 4 + (p[1] > bottom) as i32 * 8
    };
    let (mut c1, mut c2) = (code(p1), code(p2));
    if (c1 & c2) == 0 && (c1 | c2) != 0 {
        if c1 & 12 != 0 {
            let a = if c1 < 8 { 0 } else { bottom };
            p1[0] += ((a - p1[1]) as f64 * (p2[0] - p1[0]) as f64 / (p2[1] - p1[1]) as f64) as i64;
            p1[1] = a;
            c1 = (p1[0] < 0) as i32 + (p1[0] > right) as i32 * 2;
        }
        if c2 & 12 != 0 {
            let a = if c2 < 8 { 0 } else { bottom };
            p2[0] += ((a - p2[1]) as f64 * (p2[0] - p1[0]) as f64 / (p2[1] - p1[1]) as f64) as i64;
            p2[1] = a;
            c2 = (p2[0] < 0) as i32 + (p2[0] > right) as i32 * 2;
        }
        if (c1 & c2) == 0 && (c1 | c2) != 0 {
            if c1 != 0 {
                let a = if c1 == 1 { 0 } else { right };
                p1[1] += ((a - p1[0]) as f64 * (p2[1] - p1[1]) as f64 / (p2[0] - p1[0]) as f64) as i64;
                p1[0] = a;
                c1 = 0;
            }
            if c2 != 0 {
                let a = if c2 == 1 { 0 } else { right };
                p2[1] += ((a - p2[0]) as f64 * (p2[1] - p1[1]) as f64 / (p2[0] - p1[0]) as f64) as i64;
                p2[0] = a;
                c2 = 0;
            }
        }
    }
    (c1 | c2) == 0
}

/// an 8 bit single channel image to draw on.
pub struct Canvas<'a> {
    pub data: &'a mut [u8],
    pub width: usize,
    pub height: usize,
}

impl Canvas<'_> {
    /// `Line(img, pt1, pt2, color, 8)`: `LineIterator` left to right with 8 connectivity.
    fn line(&mut self, pt1: [i32; 2], pt2: [i32; 2], color: u8) {
        let (cols, rows) = (self.width as i32, self.height as i32);
        let (mut p1, mut p2) = (pt1, pt2);
        let outside = |p: [i32; 2]| p[0] as u32 >= cols as u32 || p[1] as u32 >= rows as u32;
        if outside(p1) || outside(p2) {
            let (mut a, mut b) = ([p1[0] as i64, p1[1] as i64], [p2[0] as i64, p2[1] as i64]);
            let inside = clip_line(cols as i64, rows as i64, &mut a, &mut b);
            p1 = [a[0] as i32, a[1] as i32];
            p2 = [b[0] as i32, b[1] as i32];
            if !inside {
                return;
            }
        }
        let (mut delta_x, mut delta_y) = (1i32, 1i32);
        let mut dx = p2[0] - p1[0];
        let mut dy = p2[1] - p1[1];
        if dx < 0 {
            dx = -dx;
            dy = -dy;
            p1 = p2;
        }
        if dy < 0 {
            dy = -dy;
            delta_y = -1;
        }
        let vert = dy > dx;
        if vert {
            std::mem::swap(&mut dx, &mut dy);
            std::mem::swap(&mut delta_x, &mut delta_y);
        }
        let mut err = dx - (dy + dy);
        let plus_delta = dx + dx;
        let minus_delta = -(dy + dy);
        let (mut minus_shift, mut plus_shift, mut minus_step, mut plus_step) = (delta_x, 0i32, 0i32, delta_y);
        let count = dx + 1;
        if vert {
            std::mem::swap(&mut plus_step, &mut plus_shift);
            std::mem::swap(&mut minus_step, &mut minus_shift);
        }
        let mut p = p1;
        for _ in 0..count {
            self.data[p[1] as usize * self.width + p[0] as usize] = color;
            let mask = if err < 0 { -1 } else { 0 };
            err += minus_delta + (plus_delta & mask);
            p[0] += minus_shift + (plus_shift & mask);
            p[1] += minus_step + (plus_step & mask);
        }
    }

    /// `cv::fillPoly(img, [points], color, LINE_8, 0, offset)`: the outline with `Line`, then the
    /// inside through `FillEdgeCollection`.
    pub fn fill_poly(&mut self, points: &[[i32; 2]], color: u8, offset: [i32; 2]) {
        const XY_SHIFT: i64 = 16;
        const XY_ONE: i64 = 1 << XY_SHIFT;
        #[derive(Clone, Copy)]
        struct Edge {
            y0: i32,
            y1: i32,
            x: i64,
            dx: i64,
            next: Option<usize>,
        }
        let count = points.len();
        if count == 0 {
            return;
        }
        let (cols, rows) = (self.width as i64, self.height as i64);
        let shifted = |p: [i32; 2]| [(p[0] as i64 + offset[0] as i64) << XY_SHIFT, p[1] as i64 + offset[1] as i64];
        let mut edges: Vec<Edge> = Vec::with_capacity(count + 2);
        let mut pt0 = shifted(points[count - 1]);
        for &point in points {
            let pt1 = shifted(point);
            let (mut pt0c, mut pt1c) = (pt0, pt1);
            let mut t0 = [(pt0[0] + (XY_ONE >> 1)) >> XY_SHIFT, pt0[1]];
            let mut t1 = [(pt1[0] + (XY_ONE >> 1)) >> XY_SHIFT, pt1[1]];
            self.line([t0[0] as i32, t0[1] as i32], [t1[0] as i32, t1[1] as i32], color);
            let outside = |p: [i64; 2]| p[0] as u64 >= cols as u64 || p[1] as u64 >= rows as u64;
            if outside(t0) || outside(t1) {
                clip_line(cols, rows, &mut t0, &mut t1);
                if t0[1] != t1[1] {
                    pt0c[1] = t0[1];
                    pt1c[1] = t1[1];
                }
            }
            pt0c[0] = t0[0] << XY_SHIFT;
            pt1c[0] = t1[0] << XY_SHIFT;
            if pt0[1] != pt1[1] {
                let dx = (pt1c[0] - pt0c[0]) / (pt1c[1] - pt0c[1]);
                let edge = if pt0[1] < pt1[1] {
                    Edge { y0: pt0[1] as i32, y1: pt1[1] as i32, x: pt0c[0] + (pt0[1] - pt0c[1]) * dx, dx, next: None }
                } else {
                    Edge { y0: pt1[1] as i32, y1: pt0[1] as i32, x: pt1c[0] + (pt1[1] - pt1c[1]) * dx, dx, next: None }
                };
                edges.push(edge);
            }
            pt0 = pt1;
        }

        // `FillEdgeCollection`.
        let total = edges.len();
        if total < 2 {
            return;
        }
        let (mut y_max, mut y_min) = (i32::MIN, i32::MAX);
        let (mut x_max, mut x_min) = (-1i64, i64::MAX);
        for e in &edges {
            let x1 = e.x + (e.y1 - e.y0) as i64 * e.dx;
            y_min = y_min.min(e.y0);
            y_max = y_max.max(e.y1);
            x_min = x_min.min(e.x).min(x1);
            x_max = x_max.max(e.x).max(x1);
        }
        if y_max < 0 || y_min as i64 >= rows || x_max < 0 || x_min >= cols << XY_SHIFT {
            return;
        }
        edges.sort_by(|a, b| a.y0.cmp(&b.y0).then(a.x.cmp(&b.x)).then(a.dx.cmp(&b.dx)));
        edges.push(Edge { y0: i32::MAX, y1: 0, x: 0, dx: 0, next: None });
        let head = edges.len();
        edges.push(Edge { y0: 0, y1: 0, x: 0, dx: 0, next: None });
        let delta = XY_ONE - 1;
        let mut i = 0usize;
        let y_max = y_max.min(rows as i32);
        let mut y = edges[0].y0;
        while y < y_max {
            let mut draw = false;
            let clipline = y < 0;
            let mut prelast = head;
            let mut last = edges[head].next;
            while last.is_some() || edges[i].y0 == y {
                if let Some(l) = last
                    && edges[l].y1 == y
                {
                    // the edge ends on this row.
                    edges[prelast].next = edges[l].next;
                    last = edges[l].next;
                    continue;
                }
                let keep_prelast = prelast;
                if let Some(l) = last
                    && (edges[i].y0 > y || edges[l].x < edges[i].x)
                {
                    prelast = l;
                    last = edges[l].next;
                } else if i < total {
                    // the next edge starts on this row.
                    edges[prelast].next = Some(i);
                    edges[i].next = last;
                    prelast = i;
                    i += 1;
                } else {
                    break;
                }
                if draw {
                    if !clipline {
                        let (a, b) = (edges[keep_prelast].x, edges[prelast].x);
                        let (mut x1, mut x2) = if a > b {
                            (((b + delta) >> XY_SHIFT) as i32, (a >> XY_SHIFT) as i32)
                        } else {
                            (((a + delta) >> XY_SHIFT) as i32, (b >> XY_SHIFT) as i32)
                        };
                        if (x1 as i64) < cols && x2 >= 0 {
                            x1 = x1.max(0);
                            x2 = x2.min(cols as i32 - 1);
                            let row = y as usize * self.width;
                            for x in x1..=x2 {
                                self.data[row + x as usize] = color;
                            }
                        }
                    }
                    edges[keep_prelast].x += edges[keep_prelast].dx;
                    edges[prelast].x += edges[prelast].dx;
                }
                draw = !draw;
            }

            // bubble the active edges back into x order.
            let mut keep_prelast: Option<usize> = None;
            loop {
                let mut prelast = head;
                let mut last = edges[head].next;
                let mut last_exchange: Option<usize> = None;
                while let Some(l) = last {
                    if Some(l) == keep_prelast {
                        break;
                    }
                    let Some(te) = edges[l].next else { break };
                    if edges[l].x > edges[te].x {
                        edges[prelast].next = Some(te);
                        edges[l].next = edges[te].next;
                        edges[te].next = Some(l);
                        prelast = te;
                        last_exchange = Some(prelast);
                    } else {
                        prelast = l;
                        last = Some(te);
                    }
                }
                let Some(exchange) = last_exchange else { break };
                keep_prelast = Some(exchange);
                if keep_prelast == edges[head].next || exchange == head {
                    break;
                }
            }
            y += 1;
        }
    }
}

/// `cv::mean(values, mask)[0]` on floats: a double sum in row order, times `1. / count`.
pub fn mean_masked(values: &[f32], mask: &[u8]) -> f64 {
    let (mut sum, mut count) = (0f64, 0usize);
    for (value, keep) in values.iter().zip(mask) {
        if *keep != 0 {
            sum += *value as f64;
            count += 1;
        }
    }
    sum * if count > 0 { 1.0 / count as f64 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    /// python's `float.hex` of the widened value.
    fn hex(value: f32) -> String {
        let bits = f64::from(value).to_bits();
        let sign = if bits >> 63 == 1 { "-" } else { "" };
        let (exponent, mantissa) = (((bits >> 52) & 0x7ff) as i64, bits & ((1 << 52) - 1));
        if exponent == 0 && mantissa == 0 {
            return format!("{sign}0x0.0p+0");
        }
        format!("{sign}0x1.{mantissa:013x}p{:+}", exponent - 1023)
    }

    /// every contour of an immich e2e photo's text map, with what opencv 4.14's `minAreaRect` and
    /// `boxPoints` give on x86-64 and on aarch64, bit for bit.
    #[test]
    fn matches_opencv_on_this_architecture() {
        let mut text = String::new();
        flate2::read::GzDecoder::new(&include_bytes!("min-area-rect-cases.json.gz")[..])
            .read_to_string(&mut text)
            .unwrap();
        let cases: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
        let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
        for (index, case) in cases.iter().enumerate() {
            let points: Vec<[i32; 2]> = case["points"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| [p[0].as_i64().unwrap() as i32, p[1].as_i64().unwrap() as i32])
                .collect();
            let rect = min_area_rect(&points);
            let got = [rect.center[0], rect.center[1], rect.size[0], rect.size[1], rect.angle].map(hex);
            assert_eq!(got.as_slice(), case[arch]["rect"].as_array().unwrap().as_slice(), "rect {index}");
            let corners = box_points(&rect).as_flattened().iter().map(|v| hex(*v)).collect::<Vec<_>>();
            assert_eq!(corners.as_slice(), case[arch]["box"].as_array().unwrap().as_slice(), "box {index}");
        }
    }
}
