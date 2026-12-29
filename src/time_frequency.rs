//! Per-band time/frequency resolution for the 48 kHz stereo encoder.
//! Analysis uses only the first normalized channel. Signaling follows
//! coarse energy coding, when the exact remaining budget is known.

use super::{
    entropy::{Encoder, Result},
    mode::EDGES,
    transform::haar,
};

const BANDS: usize = 22;
const LEVELS: [[[i8; 2]; 2]; 2] = [[[0, -2], [0, -3]], [[3, 0], [1, -1]]];

fn weighted_l1(values: &[i16], bias: i32) -> i32 {
    let sum = values.iter().map(|&x| i32::from(x).abs()).sum::<i32>();
    sum + ((i64::from(sum) * i64::from(bias)) >> 15) as i32
}

/// Signed half-steps. Narrow bands cannot use the extra Haar pass.
fn metric(input: &[i16], short: bool) -> i32 {
    let narrow = input.len() == 8;
    let bias = ((8192 - if short { 3277 } else { 0 }) * 1311) >> 14;
    let mut score = weighted_l1(input, if short { 3 * bias } else { 0 });
    let mut best = 0;
    let mut storage = [0; 144];
    let tmp = &mut storage[..input.len()];
    if short && !narrow {
        tmp.copy_from_slice(input);
        haar(tmp, 8).unwrap();
        let cost = weighted_l1(tmp, 4 * bias);
        if cost < score {
            best = -1;
            score = cost;
        }
    }
    tmp.copy_from_slice(input);
    for step in 0..if short || narrow { 3 } else { 4 } {
        haar(tmp, 1 << step).unwrap();
        let cost = weighted_l1(tmp, bias * if short { 2 - step } else { 1 + step });
        if cost < score {
            best = step + 1;
            score = cost;
        }
    }
    let value = best * if short { 2 } else { -2 };
    value - i32::from(narrow && matches!(value, 0 | -6))
}

/// Minimize distortion plus a fixed penalty per switch. The first band
/// supplies the starting state, subsequent bands contribute distortion.
fn path(
    metrics: &[i32; BANDS],
    levels: [i8; 2],
    short: bool,
    penalty: i32,
) -> (i32, [bool; BANDS]) {
    let mut costs = [0, if short { 0 } else { penalty }];
    let mut parent = [[false; 2]; BANDS];
    for i in 1..BANDS {
        let [a, b] = costs;
        parent[i] = [a >= b + penalty, a + penalty >= b];
        costs = [a.min(b + penalty), b.min(a + penalty)];
        for (cost, level) in costs.iter_mut().zip(levels) {
            *cost += (metrics[i] - 2 * i32::from(level)).abs();
        }
    }
    let mut flags = [false; BANDS];
    flags[BANDS - 1] = costs[0] >= costs[1];
    for i in (1..BANDS).rev() {
        flags[i - 1] = parent[i][flags[i] as usize];
    }
    flags[..2].fill(short);
    (costs[0].min(costs[1]), flags)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    flags: [bool; BANDS],
    alternate: bool,
    short: bool,
    uhq: bool,
}

impl Decision {
    /// Analyze a normalized plane with a payload size excluding the header.
    pub fn analyze(plane: &[i16; 864], short: bool, uhq: bool, bytes: usize) -> Self {
        if uhq || bytes < 30 {
            return Self {
                flags: [short; BANDS],
                alternate: false,
                short,
                uhq,
            };
        }
        let penalty = match bytes {
            0..40 => 24,
            40..60 => 12,
            60..100 => 8,
            _ => 6,
        };
        let metrics = core::array::from_fn(|i| {
            let start = EDGES[i] as usize * 8;
            let end = EDGES[i + 1] as usize * 8;
            metric(&plane[start..end], short)
        });
        let [standard, other] = LEVELS[short as usize];
        let (cost, mut flags) = path(&metrics, standard, short, penalty);
        let mut alternate = false;
        if short {
            let (second, choices) = path(&metrics, other, short, penalty);
            if second < cost {
                alternate = true;
                flags = choices;
            }
        }
        Self {
            flags,
            alternate,
            short,
            uhq,
        }
    }

    /// Encode transition flags and return the actual signed resolution
    /// changes, including any repeated flags after the budget runs out.
    pub fn encode(self, writer: &mut Encoder<'_>) -> Result<[i8; BANDS]> {
        if self.uhq {
            return Ok([0; BANDS]);
        }
        let capacity = (writer.buf.len() as u32).saturating_mul(8);
        let first = if self.short { 2 } else { 4 };
        let reserved = writer.tell() + first < capacity;
        let budget = capacity - u32::from(reserved);
        let mut current = false;
        let mut any = false;
        let mut coded = [false; BANDS];
        for (i, (&flag, dest)) in self.flags.iter().zip(&mut coded).enumerate() {
            let logp = if i == 0 {
                first
            } else if self.short {
                4
            } else {
                5
            };
            if writer.tell() + logp <= budget {
                writer.bit_logp(flag != current, logp)?;
                current = flag;
            }
            *dest = current;
            any |= current;
        }
        let [standard, other] = LEVELS[self.short as usize];
        let levels = if reserved && standard[any as usize] != other[any as usize] {
            writer.bit_logp(self.alternate, 1)?;
            if self.alternate { other } else { standard }
        } else {
            standard
        };
        Ok(coded.map(|flag| levels[flag as usize]))
    }
}
