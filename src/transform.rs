//! Fixed-point transforms for SSC frames with 108 samples of overlap.
pub type Pair = [i32; 2];
include!(concat!(env!("OUT_DIR"), "/table.rs"));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Length,
    Stride,
}
type Result<T> = core::result::Result<T, Error>;

fn add([x, y]: Pair, [a, b]: Pair) -> Pair {
    [x.wrapping_add(a), y.wrapping_add(b)]
}
fn sub([x, y]: Pair, [a, b]: Pair) -> Pair {
    [x.wrapping_sub(a), y.wrapping_sub(b)]
}
fn clockwise([x, y]: Pair) -> Pair {
    [y, x.wrapping_neg()]
}
fn dot(x: i32, a: i32, y: i32, b: i32) -> i32 {
    let sum = (x as i64 * a as i64).wrapping_add(y as i64 * b as i64);
    (sum.wrapping_add(1 << 30) >> 31) as i32
}
fn scale(x: Pair, v: i32) -> Pair {
    x.map(|x| dot(x, v, 0, 0))
}
fn twiddle([x, y]: Pair, j: usize, quarter: bool) -> Pair {
    let [a, b] = TW[j];
    let r = |v: i32, w: i32| {
        let t = (v as i64 * a as i64).wrapping_add(w as i64 * b as i64);
        if quarter {
            (t.saturating_add(1 << 32) >> 33) as i32
        } else {
            (t.wrapping_add(1 << 30) >> 31) as i32
        }
    };
    [r(x, y.wrapping_neg()), r(y, x)]
}
/// Digit reversal in the mixed-radix order, followed by normalized butterflies.
/// No allocation. Both slices have 54 or 432 complex samples.
pub fn fft(input: &[Pair], out: &mut [Pair]) -> Result<()> {
    let n = input.len();
    let factors: &[usize] = match n {
        54 => &[3, 3, 3, 2],
        432 => &[3, 3, 3, 4, 4],
        _ => return Err(Error::Length),
    };
    if out.len() != n {
        return Err(Error::Length);
    }
    for (i, &x) in input.iter().enumerate() {
        let mut digit = i;
        let mut dst = 0;
        for &base in factors.iter().rev() {
            dst = dst * base + digit % base;
            digit /= base;
        }
        out[dst] = x;
    }
    let mut m = 1;
    for &radix in factors {
        let span = m * radix;
        let step = 432 / span;
        for group in out.chunks_exact_mut(span) {
            for i in 0..m {
                let k = i * step;
                match radix {
                    3 => {
                        let third = |v| scale(v, 715827883);
                        let rotate = |v, j| {
                            if j == 0 {
                                third(v)
                            } else {
                                twiddle(third(v), j, false)
                            }
                        };
                        let a = third(group[i]);
                        let b = rotate(group[i + m], k);
                        let c = rotate(group[i + 2 * m], 2 * k);
                        let sum = add(b, c);
                        let mid = sub(a, sum.map(|v| v >> 1));
                        let cross = clockwise(scale(sub(b, c), -1859775393));
                        group[i] = add(a, sum);
                        group[i + m] = sub(mid, cross);
                        group[i + 2 * m] = add(mid, cross);
                    }
                    4 => {
                        let a = group[i].map(|v| v.wrapping_add(2) >> 2);
                        let b = twiddle(group[i + m], k, true);
                        let c = twiddle(group[i + 2 * m], k * 2, true);
                        let d = twiddle(group[i + 3 * m], k * 3, true);
                        let even = add(a, c);
                        let odd = add(b, d);
                        let cross = clockwise(sub(b, d));
                        group[i] = add(even, odd);
                        group[i + m] = add(sub(a, c), cross);
                        group[i + 2 * m] = sub(even, odd);
                        group[i + 3 * m] = sub(sub(a, c), cross);
                    }
                    _ => {
                        let a = group[i];
                        let b = twiddle(group[i + m], k, false);
                        let half = |v: i32| ((v as i64 + 1) >> 1) as i32;
                        group[i] = add(a, b).map(half);
                        group[i + m] = sub(a, b).map(half);
                    }
                }
            }
        }
        m = span;
    }
    Ok(())
}

/// Orthogonal two-point butterfly on interleaved signed bands.
pub fn haar(values: &mut [i16], stride: usize) -> Result<()> {
    if stride == 0 || !values.len().is_multiple_of(stride) {
        return Err(Error::Stride);
    }
    for pair in values.chunks_exact_mut(stride.checked_mul(2).ok_or(Error::Stride)?) {
        let (a, b) = pair.split_at_mut(stride);
        for (x, y) in a.iter_mut().zip(b) {
            let u = (*x as i32 * 46340) >> 16;
            let v = (*y as i32 * 46340) >> 16;
            *x = (u + v) as i16;
            *y = (u - v) as i16;
        }
    }
    Ok(())
}
fn rotate([x, y]: Pair, [c, s]: Pair, reverse: bool) -> Pair {
    if reverse {
        [dot(x.wrapping_neg(), c, y, s), dot(y, c, x, s)]
    } else {
        [dot(x, c, y, s), dot(y.wrapping_neg(), c, x, s)]
    }
}
/// Transform a long (972 inputs) or short (216 inputs) window. Output
/// slots between coefficients are preserved for interleaved short frames.
pub fn mdct(input: &[i32], out: &mut [i32], stride: usize) -> Result<()> {
    let (n, step, angle) = match input.len() {
        972 => (864, 1, ROT[1]),
        216 => (108, 8, ROT[0]),
        _ => return Err(Error::Length),
    };
    if stride == 0 || out.is_empty() || (out.len() - 1) / stride < n - 1 {
        return Err(Error::Stride);
    }
    let mut folded = [[0; 2]; 432];
    let mut freq = [[0; 2]; 432];
    let phase = |i: usize| [TRIG[i * step], TRIG[432 - i * step]];
    for (i, f) in folded.iter_mut().enumerate().take(n / 2) {
        let front = 54 + 2 * i;
        let back = n + 53 - 2 * i;
        let pair = if i < 27 {
            let c = WINDOW[54 + 2 * i];
            let s = WINDOW[53 - 2 * i];
            [
                dot(input[back], c, input[front + n], s),
                dot(input[front], c, input[back - n], -s),
            ]
        } else if i < n / 2 - 27 {
            [input[back], input[front]]
        } else {
            let j = 2 * (i - (n / 2 - 27));
            let c = WINDOW[107 - j];
            let s = WINDOW[j];
            [
                dot(input[back], c, input[front - n], -s),
                dot(input[front], c, input[back + n], s),
            ]
        };
        *f = rotate(rotate(pair, phase(i), false), angle, true);
    }
    fft(&folded[..n / 2], &mut freq[..n / 2])?;
    for (i, &v) in freq.iter().enumerate().take(n / 2) {
        let [a, b] = rotate(v, phase(i), false);
        let [c, s] = angle;
        let x = dot(a, c, b, -s);
        let y = dot(b, c, a, s);
        out[2 * i * stride] = x;
        out[(n - 1 - 2 * i) * stride] = y;
    }
    Ok(())
}
