//! Combinatorial indexing of signed vectors with a fixed L1 norm.
use super::entropy::{Encoder, Error, Result};

const ROWS: usize = 16;
const COLS: usize = 178;
// Symmetric recurrence for signed pulse compositions. Saturated entries
// cannot participate in an alphabet representable by a u32.
const fn counts() -> [[u32; COLS]; ROWS] {
    let mut table = [[0u32; COLS]; ROWS];
    table[0][0] = 1;
    let mut r = 1;
    while r < ROWS {
        let mut c = 1;
        while c < COLS {
            table[r][c] = table[r - 1][c]
                .saturating_add(table[r][c - 1])
                .saturating_add(table[r - 1][c - 1]);
            c += 1;
        }
        r += 1;
    }
    table
}
pub(crate) static COUNTS: [[u32; COLS]; ROWS] = counts();
fn u(n: usize, k: usize) -> Result<u32> {
    COUNTS
        .get(n.min(k))
        .and_then(|row| row.get(n.max(k)))
        .copied()
        .ok_or(Error::InvalidSymbol)
}
/// The number of representable vectors for a positive pulse budget.
pub fn alphabet(dim: usize, pulses: usize) -> Result<u32> {
    if !(2..COLS).contains(&dim) || !(1..COLS - 1).contains(&pulses) {
        return Err(Error::InvalidSymbol);
    }
    u(dim, pulses)?
        .checked_add(u(dim, pulses + 1)?)
        .ok_or(Error::InvalidSymbol)
}
/// Compute the zero-based ordinal and the size of its alphabet.
pub fn rank(values: &[i32]) -> Result<(u32, u32)> {
    let (&last, prefix) = values.split_last().ok_or(Error::InvalidSymbol)?;
    let mut weight = last.unsigned_abs() as usize;
    let mut index = u32::from(last < 0);
    for (i, &value) in prefix.iter().rev().enumerate() {
        let n = i + 2;
        index = index
            .checked_add(u(n, weight)?)
            .ok_or(Error::InvalidSymbol)?;
        weight = weight
            .checked_add(value.unsigned_abs() as usize)
            .ok_or(Error::InvalidSymbol)?;
        if value < 0 {
            let next = weight.checked_add(1).ok_or(Error::InvalidSymbol)?;
            index = index.checked_add(u(n, next)?).ok_or(Error::InvalidSymbol)?;
        }
    }
    let total = alphabet(values.len(), weight)?;
    if index >= total {
        return Err(Error::InvalidSymbol);
    }
    Ok((index, total))
}
pub fn encode(enc: &mut Encoder<'_>, values: &[i32]) -> Result<()> {
    let (index, count) = rank(values)?;
    enc.uint(index, count)
}

pub(crate) fn cosine(angle: i32) -> i32 {
    let x = (angle * angle + 16384) >> 15;
    let round = |v: i32| (v + 16384) >> 15;
    let y = 8277 + round(-626 * x);
    let y = -7651 + round(x * y);
    (32768 - x + round(x * y)).min(32767)
}

fn rotate(v: &mut [i16], stride: usize, c: i32, s: i32) {
    let n = v.len();
    let mut pair = |i: usize| {
        let a = i32::from(v[i]);
        let b = i32::from(v[i + stride]);
        v[i] = ((a * c - b * s) >> 15) as i16;
        v[i + stride] = ((b * c + a * s) >> 15) as i16;
    };
    for i in 0..n - stride {
        pair(i);
    }
    for i in (0..n.saturating_sub(2 * stride)).rev() {
        pair(i);
    }
}

/// Spread sparse bands, then select a signed integer vector of L1 norm k.
/// Returns the mask of nonempty temporal blocks. The spread coefficients
/// remain in the input, as required by the encoder's in-place band path.
pub fn select(
    x: &mut [i16],
    k: usize,
    spread: usize,
    blocks: usize,
    out: &mut [i32],
) -> Result<u32> {
    let n = x.len();
    if !(2..=144).contains(&n)
        || out.len() != n
        || !(1..=176).contains(&k)
        || spread > 3
        || !(1..=32).contains(&blocks)
        || !n.is_multiple_of(blocks)
    {
        return Err(Error::InvalidSymbol);
    }
    let width = n / blocks;
    if 2 * k < n && spread != 0 {
        let divisor = n + [0, 15, 10, 5][spread] * k;
        let inv = super::fixed::reciprocal(divisor as i32).unwrap();
        let ratio = ((i64::from(inv) * n as i64 * 32767) >> 31) as i32;
        let angle = (ratio * ratio) >> 16;
        let c = cosine(angle);
        let s = cosine(32767 - angle);
        for chunk in x.chunks_exact_mut(width) {
            rotate(chunk, 1, c, -s);
            if width >= 8 {
                let mut step = 1;
                while step * (step + 1) * blocks + blocks / 4 < n {
                    step += 1;
                }
                rotate(chunk, step, s, -c);
            }
        }
    }
    let mut signs = [1; 144];
    for (v, sign) in x.iter_mut().zip(&mut signs) {
        if *v <= 0 {
            *sign = -1;
            *v = v.wrapping_neg();
        }
    }
    out.fill(0);
    let mut remaining = k as i32;
    let mut xy = 0i32;
    let mut yy = 0i32;
    if k > n / 2 {
        let mut sum = x.iter().map(|&v| i32::from(v)).sum::<i32>();
        if sum <= k as i32 {
            x.fill(0);
            x[0] = 16384;
            sum = 16384;
        }
        let scale =
            ((i64::from(super::fixed::reciprocal(sum).unwrap()) * (k as i64 - 1)) >> 16) as i16;
        for (&a, y) in x.iter().zip(out.iter_mut()) {
            *y = (i32::from(a) * i32::from(scale)) >> 15;
            xy += i32::from(a) * *y;
            yy += *y * *y;
            remaining -= *y;
        }
    }
    if remaining > n as i32 + 3 {
        out[0] += remaining;
    } else {
        for pulse in (k as i32 - remaining + 1)..=k as i32 {
            let shift = 32 - pulse.leading_zeros();
            let (mut best, mut score, mut energy) = (0, -32767i64, 0i64);
            yy += 1;
            for (i, (&a, &y)) in x.iter().zip(out.iter()).enumerate() {
                let corr = i64::from(((xy + i32::from(a)) >> shift) as i16);
                let num = (corr * corr) >> 7;
                let den = i64::from((yy + 2 * y) as i16);
                if num * energy > den * score {
                    best = i;
                    score = num;
                    energy = den;
                }
            }
            xy += i32::from(x[best]);
            yy += 2 * out[best];
            out[best] += 1;
        }
    }
    let mut mask = 0;
    for (i, (a, y)) in x.iter_mut().zip(out).enumerate() {
        *a = a.wrapping_mul(signs[i]);
        *y *= i32::from(signs[i]);
        if *y != 0 {
            mask |= 1 << (i / width);
        }
    }
    Ok(mask)
}
