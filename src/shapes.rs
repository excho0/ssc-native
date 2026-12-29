//! Stereo shape coding for the 864-sample mode. Costs use eighth-bits.
use super::{
    entropy::{Encoder, Error, Result},
    fixed,
    mode::{EDGES, LOG_WIDTH},
    partition::{self, Partition},
};

pub struct Shapes<'a> {
    pub end: usize,
    pub coded: usize,
    pub intensity: usize,
    pub dual: bool,
    pub short: bool,
    pub spread: usize,
    pub balance: i32,
    pub total: i32,
    pub budgets: &'a [i32; 22],
    pub tf: &'a [i8; 22],
    pub amplitudes: &'a [i32; 44],
}
fn angle(l: &[i16], r: &[i16]) -> Result<i32> {
    let (mut mid, mut side) = (1u32, 1u32);
    for (&x, &y) in l.iter().zip(r) {
        let (a, b) = (i32::from(x >> 1), i32::from(y >> 1));
        mid = mid.wrapping_add(((a + b) * (a + b)) as u32);
        side = side.wrapping_add(((a - b) * (a - b)) as u32);
    }
    partition::angle_from_amplitudes(fixed::sqrt(mid) as i32, fixed::sqrt(side) as i32)
}
fn intensity(l: &mut [i16], r: &[i16], a: i32, b: i32) {
    let shift = 13 - a.max(b).max(1).ilog2() as i32;
    let norm = |x: i32| if shift < 0 { x >> -shift } else { x << shift };
    let (a, b) = (norm(a), norm(b));
    let length = 1 + fixed::sqrt((1 + a * a + b * b) as u32) as i32;
    let (a, b) = ((a << 14) / length, (b << 14) / length);
    for (x, &y) in l.iter_mut().zip(r) {
        *x = (((i32::from(*x) * a) >> 14) + ((i32::from(y) * b) >> 14)) as i16;
    }
}
impl Shapes<'_> {
    pub fn encode(
        &self,
        enc: &mut Encoder<'_>,
        channels: &mut [[i16; 864]; 2],
    ) -> Result<[[u8; 2]; 22]> {
        if self.end > 22
            || self.coded > self.end
            || self.intensity > self.end
            || !(0..=262144).contains(&self.total)
            || self.balance.unsigned_abs() > 262144
            || self.budgets.iter().any(|v| v.unsigned_abs() > 32768)
            || self.amplitudes.iter().any(|&x| x < 0)
        {
            return Err(Error::InvalidSymbol);
        }
        let [left, right] = channels;
        let mut masks = [[0; 2]; 22];
        let mut balance = self.balance;
        let blocks = if self.short { 8 } else { 1 };
        for (i, mask) in masks.iter_mut().enumerate().take(self.end) {
            let tell = enc.tell_frac() as i32;
            if i != 0 {
                balance -= tell;
            }
            let space = self.total - tell;
            let bits = if i < self.coded {
                (self.budgets[i] + balance / (self.coded - i).min(3) as i32)
                    .min(space)
                    .clamp(0, 16383)
            } else {
                0
            };
            let mut part = Partition {
                band: i,
                spread: self.spread,
                remaining: space - 1,
            };
            let range = EDGES[i] as usize * 8..EDGES[i + 1] as usize * 8;
            let (l, r) = (&mut left[range.clone()], &mut right[range]);
            let tf = i32::from(self.tf[i]);
            if self.dual && i < self.intensity {
                mask[0] = part.encode_band(enc, l, bits / 2, blocks, tf)? as u8;
                mask[1] = part.encode_band(enc, r, bits / 2, blocks, tf)? as u8;
            } else {
                let width = l.len() as i32;
                let qn = partition::resolution(bits, i32::from(LOG_WIDTH[i]) + 24, 2 * width - 1);
                let raw = angle(l, r)?;
                let theta = if i < self.intensity && qn > 1 {
                    let index = (raw * qn + 8192) >> 14;
                    let start = if index <= qn / 2 {
                        3 * index
                    } else {
                        qn + 2 + index
                    };
                    let size = if index <= qn / 2 { 3 } else { 1 };
                    enc.interval(start as u32, (start + size) as u32, (2 * qn + 3) as u32)?;
                    (index << 14) / qn
                } else {
                    let invert = raw > 8192;
                    if invert {
                        for y in r.iter_mut() {
                            *y = y.wrapping_neg();
                        }
                    }
                    if bits >= 17 && part.remaining >= 17 {
                        enc.bit_logp(invert, 2)?;
                    }
                    0
                };
                if theta == 0 {
                    intensity(l, r, self.amplitudes[i], self.amplitudes[i + 22]);
                } else {
                    for (x, y) in l.iter_mut().zip(r.iter_mut()) {
                        let (a, b) = ((i32::from(*x) * 23170) >> 15, (i32::from(*y) * 23170) >> 15);
                        *x = (a + b) as i16;
                        *y = (b - a) as i16;
                    }
                }
                let cost = enc.tell_frac() as i32 - tell;
                part.remaining -= cost;
                let delta = partition::offset(theta, width, 3, 1);
                let available = bits - cost;
                let mid = ((available - delta) / 2).min(available).max(0);
                let side = available - mid;
                let (first, second, large, small, allow) = if mid >= side {
                    (l, r, mid, side, theta != 0)
                } else {
                    (r, l, side, mid, theta != 16384)
                };
                let before = part.remaining;
                let first_mask = part.encode_band(enc, first, large, blocks, tf)?;
                let bonus = if allow {
                    (large + part.remaining - before - 24).max(0)
                } else {
                    0
                };
                let second_mask = part.encode_band(enc, second, small + bonus, blocks, tf)?;
                *mask = [(first_mask | second_mask) as u8; 2];
            }
            balance += tell + self.budgets[i];
        }
        Ok(masks)
    }
}
