//! Stereo allocation in eighths of a bit for the 864-sample mode.
use super::entropy::{Encoder, Error, Result};
const INTENSITY: [i32; 23] = [
    0, 8, 13, 16, 19, 21, 23, 24, 26, 27, 28, 29, 30, 31, 32, 32, 33, 34, 34, 35, 36, 36, 37,
];
const N: usize = 22;

pub struct Budget<'a> {
    pub total: i32,
    pub end: usize,
    pub previous: i32,
    pub intensity: i32,
    pub dual: bool,
    pub trim: i32,
    pub limits: &'a [i32],
    pub boosts: &'a [i32],
    pub edges: &'a [i16; 23],
    pub log_width: &'a [i16; 22],
    pub curves: &'a [[u8; 22]],
}
#[derive(Debug, Default)]
pub struct Allocation {
    pub coded: usize,
    pub intensity: i32,
    pub dual: bool,
    pub carry: i32,
    pub pulses: [i32; N],
    pub fine: [i32; N],
    pub priority: [i32; N],
}

pub fn allocate(b: &Budget<'_>, writer: &mut Encoder<'_>) -> Result<Allocation> {
    let n = b.end;
    if !(1..=N).contains(&n)
        || b.curves.len() < 2
        || b.limits.len() < n
        || b.boosts.len() < n
        || b.edges[0] != 0
        || b.edges.windows(2).any(|v| v[0] >= v[1])
        || b.edges[N] > 108
        || !(0..=16).contains(&b.trim)
        || !(0..=22).contains(&b.intensity)
        || !(0..=100000).contains(&b.total.max(0))
        || b.limits[..n]
            .iter()
            .chain(&b.boosts[..n])
            .any(|v| !(0..=100000).contains(v))
    {
        return Err(Error::InvalidSymbol);
    }
    let mut r = Allocation::default();
    let mut budget = b.total.max(0);
    let skip = if budget >= 8 { 8 } else { 0 };
    budget -= skip;
    let mut intensity = if budget >= INTENSITY[n] {
        INTENSITY[n]
    } else {
        0
    };
    budget -= intensity;
    let mut stereo = if intensity != 0 && budget >= 8 { 8 } else { 0 };
    budget -= stereo;

    let edge = |i: usize| i32::from(b.edges[i]);
    let width = |i| edge(i + 1) - edge(i);
    let threshold = |i| 16.max(width(i) * 12);
    let curve = |row: usize, i: usize| {
        let raw = if row == b.curves.len() {
            b.limits[i]
        } else {
            width(i) * 4 * i32::from(b.curves[row][i])
        };
        if raw == 0 {
            0
        } else {
            (raw + width(i) * (n - i - 1) as i32 * (2 * b.trim - 16)).max(0)
        }
    };
    let cost = |values: &[i32; N], dest: &mut [i32; N]| {
        let mut total = 0;
        let mut active = false;
        for i in (0..n).rev() {
            active |= values[i] >= threshold(i);
            let bits = if active {
                values[i]
            } else if values[i] >= 16 {
                16
            } else {
                0
            };
            dest[i] = bits.min(b.limits[i]);
            total += dest[i];
        }
        total
    };
    let mut scratch = [0; N];
    let mut trial = [0; N];
    let (mut low, mut high) = (1, b.curves.len());
    while low < high {
        let row = (low + high) / 2;
        for (i, t) in trial[..n].iter_mut().enumerate() {
            *t = curve(row, i) + b.boosts[i];
        }
        if cost(&trial, &mut scratch) > budget {
            high = row;
        } else {
            low = row + 1;
        }
    }
    let mut base = [0; N];
    let mut delta = [0; N];
    let mut last_boost = 0;
    for i in 0..n {
        base[i] = curve(low - 1, i) + if low > 1 { b.boosts[i] } else { 0 };
        delta[i] = (curve(low, i) + b.boosts[i] - base[i]).max(0);
        if b.boosts[i] > 0 {
            last_boost = i;
        }
    }
    let interpolate = |factor: i32, dst: &mut [i32; N]| {
        for i in 0..n {
            dst[i] = base[i] + ((delta[i] * factor) >> 6);
        }
    };
    let (mut a, mut z) = (0, 64);
    for _ in 0..6 {
        let mid = (a + z) / 2;
        interpolate(mid, &mut trial);
        if cost(&trial, &mut scratch) > budget {
            z = mid;
        } else {
            a = mid;
        }
    }
    interpolate(a, &mut trial);
    let mut used = cost(&trial, &mut r.pulses);
    let mut coded = n;
    while coded - 1 > last_boost {
        let i = coded - 1;
        let left = budget - used;
        let mut available =
            r.pulses[i] + width(i) * (left / edge(coded)) + (left % edge(coded) - edge(i)).max(0);
        if available >= threshold(i).max(24) {
            let minimum = if coded as i32 > b.previous { 36 } else { 28 };
            let keep = coded < 3 || available > width(i) * minimum;
            writer.bit_logp(keep, 1)?;
            if keep {
                break;
            }
            used += 8;
            available -= 8;
        }
        let smaller = if intensity > 0 { INTENSITY[i] } else { 0 };
        used += smaller - intensity - r.pulses[i];
        intensity = smaller;
        r.pulses[i] = if available >= 16 { 16 } else { 0 };
        used += r.pulses[i];
        coded -= 1;
    }
    if coded - 1 == last_boost {
        budget += skip;
    }
    r.coded = coded;
    if intensity > 0 {
        r.intensity = b.intensity.min(coded as i32);
        writer.uint(r.intensity as u32, coded as u32 + 1)?;
        if r.intensity > 0 && stereo > 0 {
            r.dual = b.dual;
            writer.bit_logp(r.dual, 1)?;
            stereo = 0;
        }
    }
    let left = budget + stereo - used;
    let per_bin = left / edge(coded);
    let mut extra = left % edge(coded);
    for i in 0..coded {
        let add = extra.min(width(i));
        r.pulses[i] += width(i) * per_bin + add;
        extra -= add;
    }
    for i in 0..coded {
        let incoming = r.pulses[i] + r.carry;
        let excess = (incoming - b.limits[i]).max(0);
        let bits = incoming - excess;
        let dimensions = width(i) * 16 + i32::from(!r.dual && (i as i32) < r.intensity);
        let log = (i32::from(b.log_width[i]) + 24) * dimensions;
        let offset = (log >> 1) - 21 * dimensions;
        let mut adjusted = bits + offset;
        if adjusted < 16 * dimensions {
            adjusted += log >> 2;
        } else if adjusted < 24 * dimensions {
            adjusted += log >> 3;
        }
        let fine = ((adjusted + 4 * dimensions) / (8 * dimensions))
            .max(0)
            .min(bits >> 4)
            .min(8);
        r.fine[i] = fine;
        r.priority[i] = i32::from(fine * 8 * dimensions >= adjusted);
        r.pulses[i] = bits - 16 * fine;
        if excess > 0 {
            let more = (excess >> 4).min(8 - fine);
            r.priority[i] = i32::from(16 * more >= excess - r.carry);
            r.fine[i] += more;
            r.carry = excess - 16 * more;
        } else {
            r.carry = 0;
        }
    }
    for i in coded..n {
        r.fine[i] = r.pulses[i] >> 4;
        r.priority[i] = i32::from(r.pulses[i] < 16);
        r.pulses[i] = 0;
    }
    Ok(r)
}

/// Compare the L1 cost of left/right coding with mid/side coding over
/// the first 13 bands. Both estimates start at one, including on silence.
pub fn dual_stereo(channels: &[[i16; 864]; 2]) -> bool {
    let bins = super::mode::EDGES[13] as usize * 8;
    let mut separate = 1i64;
    let mut joint = 1i64;
    for (&l, &r) in channels[0][..bins].iter().zip(&channels[1]) {
        let (l, r) = (i64::from(l), i64::from(r));
        separate += l.abs() + r.abs();
        joint += (l + r).abs() + (l - r).abs();
    }
    let joint = (joint * 23170) >> 15;
    let width = 2 * bins as i64;
    (joint * (width + 13)) >> 15 > (separate * width) >> 15
}

/// Reserve one eighth-bit for rounding and, when possible, one raw bit
/// for the anti-collapse flag on short blocks.
pub fn remaining(bytes: usize, cost: u32, short: bool) -> Option<(i32, bool)> {
    let available = i32::try_from(bytes.checked_mul(64)?)
        .ok()?
        .checked_sub(i32::try_from(cost).ok()?)?
        .checked_sub(1)?;
    let reserve = short && available >= 40;
    Some((available - 8 * i32::from(reserve), reserve))
}

pub const TRIM_ICDF: [u8; 11] = [126, 124, 119, 109, 87, 41, 19, 9, 4, 2, 0];

/// Allocation tilt from the correlation of the eight lowest bands and
/// the slope of the log energies, excluding the final active band.
pub fn trim(channels: &[[i16; 864]; 2], logs: &[i16; 44], end: usize, short: bool) -> Option<i32> {
    if !(2..=22).contains(&end) {
        return None;
    }
    let mut correlation = 0;
    for start in (0..64).step_by(8) {
        let dot = (start..start + 8).fold(0i32, |sum, i| {
            sum.wrapping_add(i32::from(channels[0][i]) * i32::from(channels[1][i]))
        });
        correlation += dot >> 18;
    }
    let c = ((correlation as i16 as i32) >> 3).abs().min(1024);
    let x = 1049625 - c * c;
    let log = super::spectral::log_q10(x);
    let stereo = ((((log - 6 * 1024 + 2) >> 2) * 3) >> 2).max(-1024);
    let mut slope = 0;
    for i in 0..end - 1 {
        slope += (i32::from(logs[i]) + i32::from(logs[i + 22])) * (2 + 2 * i as i32 - end as i32);
    }
    let tilt = slope / (2 * (end as i32 - 1));
    let spectral = (-((tilt + 1024) >> 2) / 6).clamp(-512, 512);
    let transient = if short { 3277 >> 5 } else { 0 };
    Some(((1280 + stereo + spectral - transient + 128) >> 8).clamp(0, 10))
}

/// A trim symbol requires six bits of headroom after reserving boosts.
pub fn trim_fits(writer: &Encoder<'_>, reserved: i32) -> bool {
    i64::from(writer.tell_frac()) + 48 + i64::from(reserved) <= writer.buf.len() as i64 * 64
}
