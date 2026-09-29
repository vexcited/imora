// the numpy 2.4 behaviors the text models depend on: `argsort` of four floats (x86-simd-sort's avx2
// network, recorded for every tie pattern), the pairwise float32 sum of `add.reduce`, a float32
// `linalg.solve` and python's `str.splitlines`.

/// `np.argsort(values)` for four float32 values, from the numpy install gallery runs. the network
/// only compares, so the order depends on the pattern of ties, keyed here by dense ranks.
const ARGSORT4: &[u8; 1024] = b"0123012301230123013201230123012301320132012301230132013201320123023102130213021303120123012301230312013201230123031201320132012302310231021302130321023102130213031203120123012303120312013201230231023102310213032102310231021303210321023102130312031203120123123012031203120313021023102310231302103210231023130210321032102332102013201320133012012301230123301201320123012330120132013201233201203120132013302102310213021330120312012301233012031201320123320120312031201330210231023102133021032102310213301203120312012312301230120312031320123012031203130213021023102313021302103210233210213021032103312012301203120331021302102310233102130210321023321023102013201332103210201320133012301201230123301230120132012332012301203120133201320120312013302130210231021330123012031201231230123012301203132012301230120313201320123012031302130213021023321021302130210331201230123012033120132012301203310213021302102332102310213021033210321021302103312031201230120331023102130210233210231023102013321032102310201332103210321020133012301230120123";

pub fn argsort4(values: [f32; 4]) -> [usize; 4] {
    let mut distinct: Vec<f32> = values.to_vec();
    distinct.sort_by(|a, b| a.total_cmp(b));
    distinct.dedup();
    let rank = |v: f32| distinct.iter().position(|d| *d == v).unwrap_or(0);
    let key = values.iter().fold(0usize, |key, v| key * 4 + rank(*v));
    let entry = &ARGSORT4[key * 4..key * 4 + 4];
    [0, 1, 2, 3].map(|i| (entry[i] - b'0') as usize)
}

// `np.argsort` of float64 values, x86-simd-sort's avx2 `argsort` as numpy 2.4 vendors it
// (5adb334): a key and index bitonic network up to 256 values, above that a quicksort whose
// partitions compress four lanes at a time. ties land wherever the lanes move them, so each step
// follows the intrinsics.

type Keys = [f64; 4];
type Indices = [u64; 4];

/// `_mm256_min_pd` and `_mm256_max_pd`: the second operand unless the first is strictly better.
fn min_pd(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}

fn max_pd(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}

fn permute<T: Copy>(v: [T; 4], lanes: [usize; 4]) -> [T; 4] {
    lanes.map(|l| v[l])
}

const SWAP_2: [usize; 4] = [1, 0, 3, 2];
const SWAP_4: [usize; 4] = [2, 3, 0, 1];
const REVERSE: [usize; 4] = [3, 2, 1, 0];

/// `cmp_merge` with its indices: lanes in `mask` take the max, the others the min, and an index
/// only moves when its key changed.
fn cmp_merge(in1: Keys, in2: Keys, indices1: &mut Indices, indices2: Indices, mask: u8) -> Keys {
    let mut out = [0f64; 4];
    for lane in 0..4 {
        let (low, high) = (min_pd(in2[lane], in1[lane]), max_pd(in2[lane], in1[lane]));
        out[lane] = if mask >> lane & 1 == 1 { high } else { low };
        if out[lane] != in1[lane] {
            indices1[lane] = indices2[lane];
        }
    }
    out
}

/// `COEX`: the lane wise min into the first register, the max into the second.
fn coex(key1: &mut Keys, key2: &mut Keys, index1: &mut Indices, index2: &mut Indices) {
    for lane in 0..4 {
        let (low, high) = (min_pd(key1[lane], key2[lane]), max_pd(key1[lane], key2[lane]));
        if low != key1[lane] {
            std::mem::swap(&mut index1[lane], &mut index2[lane]);
        }
        key1[lane] = low;
        key2[lane] = high;
    }
}

fn sort_reg(key: Keys, index: &mut Indices) -> Keys {
    let key = cmp_merge(key, permute(key, SWAP_2), index, permute(*index, SWAP_2), 0xA);
    let key = cmp_merge(key, permute(key, REVERSE), index, permute(*index, REVERSE), 0xC);
    cmp_merge(key, permute(key, SWAP_2), index, permute(*index, SWAP_2), 0xA)
}

fn bitonic_merge_reg(key: Keys, index: &mut Indices) -> Keys {
    let key = cmp_merge(key, permute(key, SWAP_4), index, permute(*index, SWAP_4), 0xC);
    cmp_merge(key, permute(key, SWAP_2), index, permute(*index, SWAP_2), 0xA)
}

fn bitonic_merge_n(keys: &mut [Keys], indices: &mut [Indices]) {
    let n = keys.len();
    for i in 0..n / 2 {
        let j = n - i - 1;
        keys[j] = permute(keys[j], REVERSE);
        indices[j] = permute(indices[j], REVERSE);
        let (left, right) = keys.split_at_mut(j);
        let (ileft, iright) = indices.split_at_mut(j);
        coex(&mut left[i], &mut right[0], &mut ileft[i], &mut iright[0]);
        keys[j] = permute(keys[j], REVERSE);
        indices[j] = permute(indices[j], REVERSE);
    }
    // `bitonic_clean_n_vec`.
    let mut num = n / 2;
    while num >= 2 {
        for j in (0..n).step_by(num) {
            for i in 0..num / 2 {
                let (a, b) = (i + j, i + j + num / 2);
                let (left, right) = keys.split_at_mut(b);
                let (ileft, iright) = indices.split_at_mut(b);
                coex(&mut left[a], &mut right[0], &mut ileft[a], &mut iright[0]);
            }
        }
        num /= 2;
    }
    for (key, index) in keys.iter_mut().zip(indices.iter_mut()) {
        *key = bitonic_merge_reg(*key, index);
    }
}

/// `argsort_n<vtype, argtype, 256>`: padded with infinities, each register sorted, then merged.
fn argsort_n(values: &[f64], arg: &mut [u64]) {
    let n = arg.len();
    let mut vecs = 64usize;
    while vecs > 1 && n * 2 <= vecs * 4 {
        vecs /= 2;
    }
    let mut keys = vec![[f64::INFINITY; 4]; vecs];
    let mut indices = vec![[u64::MAX; 4]; vecs];
    for v in 0..vecs {
        for lane in 0..4 {
            let at = v * 4 + lane;
            if at < n {
                indices[v][lane] = arg[at];
                keys[v][lane] = values[arg[at] as usize];
            }
        }
    }
    for (key, index) in keys.iter_mut().zip(indices.iter_mut()) {
        *key = sort_reg(*key, index);
    }
    let mut per = 2;
    while per <= vecs {
        for i in 0..vecs / per {
            bitonic_merge_n(&mut keys[i * per..(i + 1) * per], &mut indices[i * per..(i + 1) * per]);
        }
        per *= 2;
    }
    for (at, slot) in arg.iter_mut().enumerate() {
        *slot = indices[at / 4][at % 4];
    }
}

/// `partition_vec_avx2`: the lanes under the pivot compressed to the left store, the rest in
/// reverse to the right one, both written whole, left first.
fn partition_vec(
    arg: &mut [u64],
    l_store: usize,
    r_store: usize,
    arg_vec: Indices,
    curr: Keys,
    pivot: f64,
    lanes: &mut LaneExtremes,
) -> usize {
    let mut temp = [0u64; 4];
    let (mut left, mut right) = (0usize, 3usize);
    let mut ge = 0;
    for lane in 0..4 {
        if curr[lane] >= pivot {
            temp[right] = arg_vec[lane];
            right = right.wrapping_sub(1);
            ge += 1;
        } else {
            temp[left] = arg_vec[lane];
            left += 1;
        }
    }
    arg[l_store..l_store + 4].copy_from_slice(&temp);
    arg[r_store..r_store + 4].copy_from_slice(&temp);
    for lane in 0..4 {
        lanes.min[lane] = min_pd(curr[lane], lanes.min[lane]);
        lanes.max[lane] = max_pd(curr[lane], lanes.max[lane]);
    }
    ge
}

fn load(values: &[f64], arg: &[u64], at: usize) -> (Indices, Keys) {
    let indices: Indices = [arg[at], arg[at + 1], arg[at + 2], arg[at + 3]];
    (indices, indices.map(|i| values[i as usize]))
}

/// the smallest and biggest keys a partition saw, which tell whether each side still needs sorting.
#[derive(Clone, Copy)]
struct Extremes {
    smallest: f64,
    biggest: f64,
}

impl Extremes {
    const EMPTY: Self = Self { smallest: f64::INFINITY, biggest: f64::NEG_INFINITY };
}

/// [`Extremes`] kept per lane while partitioning a vector at a time.
struct LaneExtremes {
    min: Keys,
    max: Keys,
}

impl LaneExtremes {
    fn new(seen: Extremes) -> Self {
        Self { min: [seen.smallest; 4], max: [seen.biggest; 4] }
    }

    /// the lanes reduced back to one pair.
    fn reduce(&self) -> Extremes {
        Extremes {
            smallest: self.min.iter().fold(f64::INFINITY, |a, b| a.min(*b)),
            biggest: self.max.iter().fold(f64::NEG_INFINITY, |a, b| a.max(*b)),
        }
    }
}

/// the scalar lead in: whatever does not fill a register goes to its side one by one.
fn partition_lead(
    values: &[f64],
    arg: &mut [u64],
    left: &mut usize,
    right: &mut usize,
    count: usize,
    pivot: f64,
    seen: &mut Extremes,
) {
    for _ in 0..count {
        let value = values[arg[*left] as usize];
        if value < seen.smallest {
            seen.smallest = value;
        }
        if seen.biggest < value {
            seen.biggest = value;
        }
        if value >= pivot {
            *right -= 1;
            arg.swap(*left, *right);
        } else {
            *left += 1;
        }
    }
}

/// `argpartition_unrolled<vtype, argtype, unroll>`, `argpartition` itself when `unroll` is 1.
fn argpartition(
    values: &[f64],
    arg: &mut [u64],
    mut left: usize,
    mut right: usize,
    pivot: f64,
    seen: &mut Extremes,
    unroll: usize,
) -> usize {
    if unroll > 1 && right - left <= 8 * unroll * 4 {
        return argpartition(values, arg, left, right, pivot, seen, 1);
    }
    let step = unroll * 4;
    let lead = (right - left) % step;
    partition_lead(values, arg, &mut left, &mut right, lead, pivot, seen);
    if left == right {
        return left;
    }
    let mut lanes = LaneExtremes::new(*seen);
    if unroll == 1 && right - left == 4 {
        let (arg_vec, vec) = load(values, arg, left);
        let ge = partition_vec(arg, left, left, arg_vec, vec, pivot, &mut lanes);
        *seen = lanes.reduce();
        return left + (4 - ge);
    }
    let lefts: Vec<(Indices, Keys)> = (0..unroll).map(|ii| load(values, arg, left + 4 * ii)).collect();
    let rights: Vec<(Indices, Keys)> = (0..unroll).map(|ii| load(values, arg, right - 4 * (unroll - ii))).collect();
    let mut r_store = right - 4;
    let mut l_store = left;
    left += step;
    right -= step;
    while right != left {
        let current: Vec<(Indices, Keys)> = if (r_store + 4) - right < left - l_store {
            right -= step;
            (0..unroll).map(|ii| load(values, arg, right + ii * 4)).collect()
        } else {
            let loaded = (0..unroll).map(|ii| load(values, arg, left + ii * 4)).collect();
            left += step;
            loaded
        };
        for (arg_vec, vec) in current {
            let ge = partition_vec(arg, l_store, r_store, arg_vec, vec, pivot, &mut lanes);
            l_store += 4 - ge;
            r_store -= ge;
        }
    }
    for (arg_vec, vec) in lefts.into_iter().chain(rights) {
        let ge = partition_vec(arg, l_store, r_store, arg_vec, vec, pivot, &mut lanes);
        l_store += 4 - ge;
        r_store = r_store.wrapping_sub(ge);
    }
    *seen = lanes.reduce();
    l_store
}

fn argsort_range(values: &[f64], arg: &mut [u64], left: usize, right: usize, max_iters: i64) {
    if max_iters <= 0 {
        // `std_argsort`, which only runs when the partitions stop shrinking.
        arg[left..=right]
            .sort_by(|a, b| values[*a as usize].partial_cmp(&values[*b as usize]).unwrap_or(std::cmp::Ordering::Equal));
        return;
    }
    if right + 1 - left <= 256 {
        argsort_n(values, &mut arg[left..=right]);
        return;
    }
    // `get_pivot_64bit`: the third of four samples.
    let size = (right - left) / 4;
    let mut samples = [1, 2, 3, 4].map(|k| values[arg[left + k * size] as usize]);
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let pivot = samples[2];
    let mut seen = Extremes::EMPTY;
    let pivot_index = argpartition(values, arg, left, right + 1, pivot, &mut seen, 4);
    if pivot != seen.smallest {
        argsort_range(values, arg, left, pivot_index - 1, max_iters - 1);
    }
    if pivot != seen.biggest {
        argsort_range(values, arg, pivot_index, right, max_iters - 1);
    }
}

/// `np.argsort(values)` for float64 without nans.
pub fn argsort_f64(values: &[f64]) -> Vec<usize> {
    let n = values.len();
    let mut arg: Vec<u64> = (0..n as u64).collect();
    if n > 1 && !values.windows(2).all(|w| w[1] >= w[0]) {
        argsort_range(values, &mut arg, 0, n - 1, 2 * (n as f64).log2() as i64);
    }
    arg.into_iter().map(|i| i as usize).collect()
}

/// `np.exp` on float32, numpy's avx2 and fma3 `simd_exp_FLOAT`: cody and waite's reduction, a
/// rational polynomial through fused multiply adds, then the exponent added in.
pub fn expf(x: f32) -> f32 {
    const XMAX: f32 = 88.722_84;
    const XMIN: f32 = -103.972_084;
    const MAGIC: f32 = 12582912.0;
    const C1: f32 = -6.931_457_5e-1;
    const C2: f32 = -1.428_606_8e-6;
    const P: [f32; 6] = [1.0, 7.257_665e-1, 2.473_615_4e-1, 5.114_512e-2, 6.757_897e-3, 5.082_763e-4];
    const Q: [f32; 3] = [1.0, -2.742_335_5e-1, 2.159_509_4e-2];
    if x.is_nan() {
        return f32::NAN;
    }
    if x >= XMAX {
        return f32::INFINITY;
    }
    if x <= XMIN {
        return 0.0;
    }
    let quadrant = (x * std::f32::consts::LOG2_E + MAGIC) - MAGIC;
    let mut r = quadrant.mul_add(C1, x);
    r = quadrant.mul_add(C2, r);
    r = quadrant.mul_add(0.0, r);
    let mut num = P[5].mul_add(r, P[4]);
    for p in [P[3], P[2], P[1], P[0]] {
        num = num.mul_add(r, p);
    }
    let den = Q[2].mul_add(r, Q[1]).mul_add(r, Q[0]);
    let poly = num / den;
    // `avx2_scalef_ps`: the quadrant goes into the exponent bits, through a division for denormals.
    if quadrant <= -125.0 {
        let diff = -(quadrant - -125.0);
        let two_power_diff = 1i32.wrapping_shl(diff.round_ties_even() as u32);
        let scaled = f32::from_bits((poly.to_bits() as i32).wrapping_add(-125i32 << 23) as u32);
        scaled / two_power_diff as f32
    } else {
        f32::from_bits((poly.to_bits() as i32).wrapping_add((quadrant as i32) << 23) as u32)
    }
}

/// `FLOAT_pairwise_sum`: under 8 values one by one, up to 128 with 8 running sums, above that
/// the halves, split on a multiple of 8.
pub fn pairwise_sum(values: &[f32]) -> f32 {
    let n = values.len();
    if n < 8 {
        let mut sum = 0f32;
        for value in values {
            sum += *value;
        }
        sum
    } else if n <= 128 {
        let mut r: [f32; 8] = values[..8].try_into().unwrap_or([0.0; 8]);
        let mut i = 8;
        while i < n - (n % 8) {
            for (j, partial) in r.iter_mut().enumerate() {
                *partial += values[i + j];
            }
            i += 8;
        }
        let mut sum = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        for value in &values[i..] {
            sum += *value;
        }
        sum
    } else {
        let mut half = n / 2;
        half -= half % 8;
        pairwise_sum(&values[..half]) + pairwise_sum(&values[half..])
    }
}

/// `add.reduce` of a float32 row: the identity, plus the pairwise sum of the row.
pub fn sum(values: &[f32]) -> f32 {
    0.0 + pairwise_sum(values)
}

/// `np.linalg.solve` for one float32 system. numpy's `_commonType` computes in double for any float
/// input, so this is openblas 0.3.31's `dgesv` as numpy bundles it for haswell, cast back to
/// float32: the left looking `getf2_k` with its `ddot`, `dgemv_n` and `iamax` kernels, then `getrs`
/// with the two `trsv` over `daxpy`. `a` is row major, openblas sees it column major.
pub fn solve<const N: usize>(a: [[f32; N]; N], b: [f32; N]) -> [f32; N] {
    // `col[j][i]` is the element in row i, column j.
    let mut col = [[0f64; N]; N];
    for (i, row) in a.iter().enumerate() {
        for (j, value) in row.iter().enumerate() {
            col[j][i] = *value as f64;
        }
    }
    let mut rhs = b.map(|v| v as f64);
    let m = N;
    let mut ipiv = [0usize; N];
    for j in 0..N {
        // the earlier interchanges, applied to this column now.
        for (i, &ip) in ipiv.iter().enumerate().take(j) {
            if ip != i {
                col[j].swap(i, ip);
            }
        }
        // `b[i] -= DOTU_K(i, a + i, lda, b, 1)`: row i of l, strided, so the paired loop.
        for i in 1..j {
            let mut dot = 0f64;
            let mut k = 0;
            while k + 1 < i {
                let (y0, x0, y1, x1) = (col[j][k], col[k][i], col[j][k + 1], col[k + 1][i]);
                dot += y0 * x0 + y1 * x1;
                k += 2;
            }
            if k < i {
                dot += col[j][k] * col[k][i];
            }
            col[j][i] -= dot;
        }
        // `GEMV_N(m - j, j, -1, a + j, lda, b, 1, b + j, 1)`: rows in fours through the kernels,
        // columns 4, then 2, then 1 at a time, then the leftover rows one by one.
        let rows = m - j;
        let block = rows & !3;
        let x: Vec<f64> = col[j][..j].to_vec();
        let mut c0 = 0;
        if j & 4 != 0 {
            for r in j..j + block {
                let mut t4 = col[c0][r] * x[c0];
                let mut t5 = col[c0 + 1][r] * x[c0 + 1];
                t4 = col[c0 + 2][r].mul_add(x[c0 + 2], t4);
                t5 = col[c0 + 3][r].mul_add(x[c0 + 3], t5);
                col[j][r] += -(t4 + t5);
            }
            c0 += 4;
        }
        if j & 2 != 0 {
            let (x0, x1) = (-x[c0], -x[c0 + 1]);
            for r in j..j + block {
                col[j][r] = (col[j][r] + col[c0][r] * x0) + col[c0 + 1][r] * x1;
            }
            c0 += 2;
        }
        if j & 1 != 0 {
            let x0 = -x[c0];
            for r in j..j + block {
                col[j][r] += col[c0][r] * x0;
            }
        }
        if j > 0 {
            for r in j + block..m {
                let mut temp = 0f64;
                for (k, xk) in x.iter().enumerate() {
                    temp += col[k][r] * *xk;
                }
                col[j][r] += -temp;
            }
        }
        // `IAMAX_K`: the first largest magnitude.
        let column = &col[j];
        let mut jp = j;
        for (r, value) in column.iter().enumerate().take(m).skip(j + 1) {
            if value.abs() > column[jp].abs() {
                jp = r;
            }
        }
        ipiv[j] = jp;
        let pivot = col[j][jp];
        if pivot != 0.0 && pivot.abs() >= f64::MIN_POSITIVE {
            let inverse = 1.0 / pivot;
            if jp != j {
                for column in col.iter_mut().take(j + 1) {
                    column.swap(j, jp);
                }
            }
            for value in col[j].iter_mut().take(m).skip(j + 1) {
                *value *= inverse;
            }
        }
    }

    // `getrs`: the interchanges, then `TRSV_NLU` and `TRSV_NUN`, each column through `saxpy`.
    for (i, ip) in ipiv.iter().enumerate() {
        if *ip != i {
            rhs.swap(i, *ip);
        }
    }
    for i in 0..N {
        let da = -rhs[i];
        for k in i + 1..N {
            rhs[k] += da * col[i][k];
        }
    }
    for r in (0..N).rev() {
        rhs[r] /= col[r][r];
        let da = -rhs[r];
        for k in 0..r {
            rhs[k] += da * col[r][k];
        }
    }
    rhs.map(|v| v as f32)
}

/// python's `str.splitlines()`, without the line ends and without a last empty line.
pub fn splitlines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::take(&mut current));
            }
            '\n' | '\u{0b}' | '\u{0c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                lines.push(std::mem::take(&mut current));
            }
            _ => current.push(c),
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// `np.clip` for one value, `min(max(x, lo), hi)` with numpy's comparisons, so a `-0.0` clipped at
/// `0.0` comes back as `0.0` where `f32::clamp` keeps its sign.
pub fn clip(x: f32, lo: f32, hi: f32) -> f32 {
    let x = if x.is_nan() || x > lo { x } else { lo };
    if x.is_nan() || x < hi { x } else { hi }
}

#[cfg(test)]
mod tests {
    fn gunzip(bytes: &[u8]) -> String {
        use std::io::Read;
        let mut text = String::new();
        flate2::read::GzDecoder::new(bytes).read_to_string(&mut text).unwrap();
        text
    }

    use serde_json::Value;

    #[test]
    fn row_sums_match_numpy() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("../tests/np_pairwise_sum.json")).unwrap();
        for case in cases {
            for (row, expected) in case["rows"].as_array().unwrap().iter().zip(case["sums"].as_array().unwrap()) {
                let values: Vec<f32> =
                    row.as_array().unwrap().iter().map(|v| f32::from_bits(v.as_u64().unwrap() as u32)).collect();
                assert_eq!(super::sum(&values).to_bits(), expected.as_u64().unwrap() as u32, "length {}", values.len());
            }
        }
    }

    #[test]
    fn argsort_f64_matches_numpy() {
        let cases: Vec<Value> =
            serde_json::from_str(&gunzip(include_bytes!("../tests/np_argsort_f64.json.gz"))).unwrap();
        for case in cases {
            let values: Vec<f64> = case["values"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
            let expected: Vec<usize> =
                case["order"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as usize).collect();
            assert_eq!(super::argsort_f64(&values), expected, "length {}", values.len());
        }
    }

    #[test]
    fn expf_matches_numpy() {
        let fixture: Value = serde_json::from_str(&gunzip(include_bytes!("../tests/np_expf.json.gz"))).unwrap();
        let (xs, ys) = (fixture["x"].as_array().unwrap(), fixture["y"].as_array().unwrap());
        for (x, y) in xs.iter().zip(ys) {
            let x = f32::from_bits(x.as_u64().unwrap() as u32);
            assert_eq!(super::expf(x).to_bits(), y.as_u64().unwrap() as u32, "exp({x})");
        }
    }

    #[test]
    fn splits_like_python() {
        assert_eq!(super::splitlines("a\nb\r\nc\rd\u{2028}e\n"), vec!["a", "b", "c", "d", "e"]);
        assert_eq!(super::splitlines("a\n\nb"), vec!["a", "", "b"]);
        assert!(super::splitlines("").is_empty());
    }

    #[test]
    fn argsort_breaks_ties_like_numpy() {
        assert_eq!(super::argsort4([5.0, 1.0, 5.0, 9.0]), [1, 0, 2, 3]);
        assert_eq!(super::argsort4([1.0, 1.0, 1.0, 1.0]), [0, 1, 2, 3]);
    }
}
