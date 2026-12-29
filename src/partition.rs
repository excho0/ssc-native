//! Recursive mono shape partitioning for the 864-bin SSC transform.
//! All bit costs and balances use eighths of a bit.
use super::{
    entropy::{Encoder, Error, Result},
    fixed,
    mode::{EDGES, LOG_WIDTH},
    pulses,
};

const fn pulse_count(index: usize) -> usize {
    if index < 8 {
        index
    } else {
        (8 + (index & 7)) << ((index >> 3) - 1)
    }
}

#[derive(Clone, Copy)]
struct Costs {
    values: [i32; 41],
    last: usize,
}

// Compute ceil(8 log2 n) without floating point. Squaring the normalized
// significand three times yields the three fractional bits.
const fn cost(n: u32) -> i32 {
    let whole = n.ilog2();
    let mut bits = whole as i32;
    let mut x = (n as u128) << (63 - whole);
    let mut i = 0;
    while i < 3 {
        x = (x * x) >> 63;
        bits *= 2;
        if x >= 1 << 64 {
            x >>= 1;
            bits += 1;
        }
        i += 1;
    }
    bits + (!n.is_power_of_two()) as i32
}

const fn costs(n: usize) -> Costs {
    let mut row = Costs {
        values: [0; 41],
        last: 0,
    };
    let mut i = 1;
    while i <= 40 {
        let k = pulse_count(i);
        let (small, big) = if n < k { (n, k) } else { (k, n) };
        if small >= 16 {
            break;
        }
        let u = pulses::COUNTS[small][big];
        let v = if n <= k {
            pulses::COUNTS[n][k + 1]
        } else if k + 1 < 16 {
            pulses::COUNTS[k + 1][n]
        } else {
            break;
        };
        let Some(size) = u.checked_add(v) else {
            break;
        };
        row.values[i] = cost(size);
        row.last = i;
        i += 1;
    }
    row
}

const WIDTHS: [usize; 17] = [
    2, 3, 4, 6, 8, 9, 12, 16, 18, 24, 32, 36, 48, 64, 72, 96, 144,
];
static COSTS: [Costs; 17] = {
    let mut rows = [costs(2); 17];
    let mut i = 0;
    while i < 17 {
        rows[i] = costs(WIDTHS[i]);
        i += 1;
    }
    rows
};

fn row(n: usize) -> Result<&'static Costs> {
    let i = WIDTHS.binary_search(&n).map_err(|_| Error::InvalidSymbol)?;
    Ok(&COSTS[i])
}

impl Costs {
    fn select(&self, bits: i32, remaining: i32) -> (usize, i32) {
        let values = &self.values[..=self.last];
        let mut index = values.partition_point(|&x| x < bits).min(self.last);
        if index > 0 && bits - values[index - 1] <= values[index] - bits {
            index -= 1;
        }
        while index > 0 && values[index] > remaining {
            index -= 1;
        }
        (pulse_count(index), values[index])
    }
}

/// Nominal pulse count and cost for a leaf partition. A deficit in the
/// frame balance reduces the count before any symbols are written.
pub fn pulse_budget(n: usize, bits: i32, remaining: i32) -> Result<(usize, i32)> {
    Ok(row(n)?.select(bits.max(0), remaining))
}

pub(crate) fn resolution(bits: i32, log_n: i32, dimensions: i32) -> i32 {
    const EXP: [i32; 8] = [16384, 17866, 19483, 21247, 23170, 25267, 27554, 30048];
    let qb = (((log_n / 2 - 4) * dimensions + bits) / dimensions)
        .min(bits - log_n - 32)
        .min(64);
    if qb < 4 {
        return 1;
    }
    ((EXP[(qb & 7) as usize] >> (14 - (qb >> 3))) + 1) & !1
}

fn angle(a: &[i16], b: &[i16]) -> Result<i32> {
    let amplitude = |x: &[i16]| {
        fixed::sqrt(x.iter().fold(1u32, |s, &v| {
            s.wrapping_add((i32::from(v) * i32::from(v)) as u32)
        })) as i32
    };
    angle_from_amplitudes(amplitude(a), amplitude(b))
}

pub(crate) fn angle_from_amplitudes(a: i32, b: i32) -> Result<i32> {
    if !(0..=32767).contains(&a) || !(0..=32767).contains(&b) {
        return Err(Error::InvalidSymbol);
    }
    let rcp = fixed::reciprocal(a.max(b)).ok_or(Error::InvalidSymbol)?;
    let x = ((i64::from(a.min(b)) * i64::from(rcp)) >> 16).min(32767) as i32;
    let y = (-11943) + ((9872 * x + 32768) >> 16);
    let y = -21 + ((y * x + 16384) >> 15);
    let y = 32767 + ((y * x + 16384) >> 15);
    let t = (y * x + 16384) >> 16;
    let t = if b >= a { 25736 - t } else { t };
    Ok((t * 20861) >> 15)
}

fn log_tan(theta: i32) -> i32 {
    let log = |a: i32| {
        let x = pulses::cosine(2 * a);
        let shift = x.leading_zeros() as i32 - 17;
        let x = x << shift;
        let y = 7932 + ((-2597 * x + 16384) >> 15);
        ((y * x + 16384) >> 15) - (shift << 11)
    };
    log(16384 - theta) - log(theta)
}

fn write_angle(enc: &mut Encoder<'_>, theta: i32, qn: i32, blocks: usize) -> Result<i32> {
    if qn == 1 {
        return Ok(theta);
    }
    let index = (theta * qn + 8192) >> 14;
    if blocks > 1 {
        enc.uint(index as u32, (qn + 1) as u32)?;
    } else {
        let total = (qn / 2 + 1).pow(2);
        let width = index.min(qn - index) + 1;
        let start = if index <= qn / 2 {
            index * width / 2
        } else {
            total - width * (width + 1) / 2
        };
        enc.interval(start as u32, (start + width) as u32, total as u32)?;
    }
    Ok((index << 14) / qn)
}

pub(crate) fn offset(theta: i32, half: i32, level: i32, blocks: usize) -> i32 {
    if theta == 0 {
        return -16384;
    }
    if theta == 16384 {
        return 16384;
    }
    let mut delta = ((half - 1) * 128 * log_tan(theta) + 16384) >> 15;
    if blocks > 1 {
        if theta > 8192 {
            delta -= delta >> (5 - level);
        } else {
            delta = (delta + (half >> (3 - level))).min(0);
        }
    }
    delta
}

// Successive Walsh-Hadamard stages append a low and high coefficient
// in mirrored order. The lowest-frequency coefficient goes last.
fn hadamard_order(lane: usize, stride: usize) -> usize {
    if stride == 1 {
        return 0;
    }
    let low = stride / 2 + hadamard_order(lane / 2, stride / 2);
    if lane.is_multiple_of(2) {
        low
    } else {
        stride - 1 - low
    }
}

/// Parameters shared by both children of a frequency or time split.
pub struct Partition {
    pub band: usize,
    pub spread: usize,
    /// Signed frame balance. An exhausted prior partition can leave a
    /// deficit, in which case subsequent leaves use zero pulses.
    pub remaining: i32,
}
impl Partition {
    /// Transform interleaved coefficients and encode the resulting shape.
    /// Pass one block for a long window or eight for a transient. Negative
    /// adjustments split temporal blocks while positive ones merge them.
    pub fn encode_band(
        &mut self,
        enc: &mut Encoder<'_>,
        x: &mut [i16],
        bits: i32,
        blocks: usize,
        tf: i32,
    ) -> Result<u32> {
        if !matches!((blocks, tf), (1, -3..=0) | (8, -1..=3)) {
            return Err(Error::InvalidSymbol);
        }
        self.validate(x, bits, blocks)?;
        let mut groups = blocks;
        for level in 0..tf {
            super::transform::haar(x, 1 << level).map_err(|_| Error::InvalidSymbol)?;
            groups /= 2;
        }
        if tf < 0 {
            for _ in tf..0 {
                if !x.len().is_multiple_of(groups * 2) {
                    break;
                }
                super::transform::haar(x, groups).map_err(|_| Error::InvalidSymbol)?;
                groups *= 2;
            }
        }
        if groups > 1 {
            // Merged short blocks retain the original eight-way stride.
            let stride = groups << tf.max(0);
            let width = x.len() / stride;
            let mut planar = [0i16; 144];
            for lane in 0..stride {
                let dest = if blocks == 1 {
                    hadamard_order(lane, stride)
                } else {
                    lane
                };
                for i in 0..width {
                    planar[dest * width + i] = x[lane + stride * i];
                }
            }
            x.copy_from_slice(&planar[..x.len()]);
        }
        self.recurse(enc, x, bits, groups, 3)
    }

    /// Input coefficients must already be grouped by temporal block.
    /// Returns a mask of occupied blocks and updates the shared balance.
    pub fn encode(
        &mut self,
        enc: &mut Encoder<'_>,
        x: &mut [i16],
        bits: i32,
        blocks: usize,
    ) -> Result<u32> {
        self.validate(x, bits, blocks)?;
        self.recurse(enc, x, bits, blocks, 3)
    }
    fn validate(&self, x: &[i16], bits: i32, blocks: usize) -> Result<()> {
        if self.band >= 22
            || self.spread > 3
            || !(0..=32768).contains(&bits)
            || !(-262144..=262144).contains(&self.remaining)
            || x.len() != 8 * (EDGES[self.band + 1] - EDGES[self.band]) as usize
            || !blocks.is_power_of_two()
            || blocks > 32
            || !x.len().is_multiple_of(blocks)
        {
            return Err(Error::InvalidSymbol);
        }
        Ok(())
    }

    fn recurse(
        &mut self,
        enc: &mut Encoder<'_>,
        x: &mut [i16],
        bits: i32,
        blocks: usize,
        level: i32,
    ) -> Result<u32> {
        // The two highest bands share the wider band's pulse model.
        let model = if self.band == 20 && !super::mode::UHQ {
            x.len() * 3 / 2
        } else {
            x.len()
        };
        let costs = row(model)?;
        if level < 0 || x.len() <= 2 || bits <= costs.values[costs.last] + 11 {
            let (k, cost) = costs.select(bits, self.remaining);
            if k == 0 {
                return Ok(0);
            }
            self.remaining -= cost;
            let mut scratch = [0; 144];
            let y = &mut scratch[..x.len()];
            let mask = pulses::select(x, k, self.spread, blocks, y)?;
            pulses::encode(enc, y)?;
            return Ok(mask);
        }
        let half = x.len() / 2;
        let log_n = i32::from(LOG_WIDTH[self.band]) + 8 * (level - 1);
        let qn = resolution(bits, log_n, 2 * half as i32 - 1);
        let (a, b) = x.split_at_mut(half);
        let before = enc.tell_frac();
        let theta = write_angle(enc, angle(a, b)?, qn, blocks)?;
        let cost = (enc.tell_frac() - before) as i32;
        let available = bits - cost;
        self.remaining -= cost;
        let delta = offset(theta, half as i32, level, blocks);
        let left = ((available - delta) >> 1).clamp(0, available);
        let right = available - left;
        let child_blocks = blocks.div_ceil(2);
        let before = self.remaining;
        // Code the larger child first. Transfer savings above three bits
        // only to a child that has nonzero energy.
        let (first, second, larger, smaller, can_transfer) = if left >= right {
            (a, b, left, right, theta != 0)
        } else {
            (b, a, right, left, theta != 16384)
        };
        let first_mask = self.recurse(enc, first, larger, child_blocks, level - 1)?;
        let extra = if can_transfer {
            (larger + self.remaining - before - 24).max(0)
        } else {
            0
        };
        let second_mask = self.recurse(enc, second, smaller + extra, child_blocks, level - 1)?;
        let (ma, mb) = if left >= right {
            (first_mask, second_mask)
        } else {
            (second_mask, first_mask)
        };
        Ok(ma | (mb << (blocks / 2)))
    }
}
