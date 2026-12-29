//! Stereo energy refinement. Bands are contiguous within each channel.
//! Residuals and predictions are signed Q10 values.
use super::entropy::{Encoder, Error, Result};

fn layout(energy: &[i16], residual: &[i16], bits: &[u32]) -> Result<usize> {
    let bands = energy.len() / 2;
    if energy.len() != 2 * bands
        || energy.len() != residual.len()
        || bits.len() > bands
        || bits.iter().any(|&x| x > 8)
    {
        return Err(Error::InvalidSymbol);
    }
    Ok(bands)
}
pub fn fine(
    enc: &mut Encoder<'_>,
    energy: &mut [i16],
    residual: &mut [i16],
    bits: &[u32],
) -> Result<()> {
    let bands = layout(energy, residual, bits)?;
    for (band, &width) in bits.iter().enumerate() {
        if width == 0 {
            continue;
        }
        for i in [band, band + bands] {
            let index = ((i32::from(residual[i]) + 512) >> (10 - width)).clamp(0, (1 << width) - 1);
            enc.raw(index as u32, width)?;
            let delta = ((((index << 10) + 512) >> width) - 512) as i16;
            energy[i] = energy[i].wrapping_add(delta);
            residual[i] = residual[i].wrapping_sub(delta);
        }
    }
    Ok(())
}
/// Spend spare bits in priority order, one bit per channel at a time.
/// Returns the unused budget.
pub fn finalise(
    enc: &mut Encoder<'_>,
    energy: &mut [i16],
    residual: &[i16],
    bits: &[u32],
    priorities: &[i32],
    mut budget: u32,
) -> Result<u32> {
    let bands = layout(energy, residual, bits)?;
    if priorities.len() != bits.len() {
        return Err(Error::InvalidSymbol);
    }
    for priority in [0, 1] {
        for (band, &width) in bits.iter().enumerate() {
            if budget < 2 {
                return Ok(budget);
            }
            if width == 8 || priorities[band] != priority {
                continue;
            }
            for i in [band, band + bands] {
                let up = residual[i] >= 0;
                enc.raw(u32::from(up), 1)?;
                let delta = if up { 512i16 } else { -512i16 };
                energy[i] = energy[i].wrapping_add(delta >> (width + 1));
            }
            budget -= 2;
        }
    }
    Ok(budget)
}

// Probability of zero and decay parameters for the first 21 bands.
const INDEPENDENT: [[u8; 2]; 21] = [
    [22, 178],
    [63, 114],
    [74, 82],
    [84, 83],
    [92, 82],
    [103, 62],
    [96, 72],
    [96, 67],
    [101, 73],
    [107, 72],
    [113, 55],
    [118, 52],
    [125, 52],
    [118, 52],
    [117, 55],
    [135, 49],
    [137, 39],
    [157, 32],
    [145, 29],
    [97, 33],
    [77, 40],
];
const PREDICTED: [[u8; 2]; 21] = [
    [42, 121],
    [96, 66],
    [108, 43],
    [111, 40],
    [117, 44],
    [123, 32],
    [120, 36],
    [119, 33],
    [127, 33],
    [134, 34],
    [139, 21],
    [147, 23],
    [152, 20],
    [158, 25],
    [154, 26],
    [166, 21],
    [173, 16],
    [184, 13],
    [184, 10],
    [150, 13],
    [139, 15],
];

pub struct Coarse<'a> {
    pub current: &'a [i16; 44],
    pub bands: usize,
    pub budget: i32,
    pub available_bytes: i32,
    pub force_intra: bool,
}

impl Coarse<'_> {
    fn pass(
        &self,
        enc: &mut Encoder<'_>,
        history: &mut [i16; 44],
        residual: &mut [i16; 44],
        intra: bool,
    ) -> Result<i32> {
        if enc.tell() as i32 + 3 <= self.budget {
            enc.bit_logp(intra, 3)?;
        }
        let max_drop = self.available_bytes.clamp(0, 128) * 128;
        let (model, beta) = if intra {
            (&INDEPENDENT, 4915)
        } else {
            (&PREDICTED, 6554)
        };
        let mut drift = [0; 2];
        let mut penalty = 0;
        for i in 0..self.bands {
            let [zero, decay] = model[i.min(20)];
            for (ch, prev) in drift.iter_mut().enumerate() {
                let j = ch * 22 + i;
                let old = i32::from(history[j]);
                let target = i32::from(self.current[j]);
                let prediction = *prev + if intra { 0 } else { old.max(-9216) * 64 };
                let delta = (target << 7) - prediction;
                let mut ideal = (delta + 65536) >> 17;
                if ideal < 0 {
                    let drop = (old - max_drop).max(-28672) - target;
                    if drop > 0 {
                        ideal = (ideal + (drop >> 10)).min(0);
                    }
                }
                let left = self.budget - enc.tell() as i32;
                let spare = left - 6 * (self.bands - i) as i32;
                let mut q = ideal;
                if i > 0 && spare <= 23 {
                    q = q.min(1);
                    if spare <= 15 {
                        q = q.max(-1);
                    }
                }
                q = match left {
                    15.. => enc.laplace(q, u32::from(zero) << 7, u32::from(decay) << 6)?,
                    2..=14 => {
                        q = q.clamp(-1, 1);
                        enc.icdf(((q << 1) ^ (q >> 31)) as usize, &[2, 1, 0], 2)?;
                        q
                    }
                    1 => {
                        enc.bit_logp(q < 0, 1)?;
                        q.min(0)
                    }
                    _ => -1,
                };
                residual[j] = (((delta + 64) >> 7) - (q << 10)) as i16;
                history[j] = (((prediction + (q << 17)).max(-3670016) + 64) >> 7) as i16;
                *prev += (q << 17) - beta * (q << 2);
                penalty += (ideal - q).abs();
            }
        }
        Ok(penalty)
    }

    /// Select the lower-error prediction, breaking ties by fractional bit cost.
    pub fn encode(
        &self,
        writer: &mut Encoder<'_>,
        history: &mut [i16; 44],
        residual: &mut [i16; 44],
        delayed: &mut i32,
    ) -> Result<bool> {
        if !(1..=22).contains(&self.bands) || !(0..=32768).contains(&self.budget) {
            return Err(Error::InvalidSymbol);
        }
        let distance = self
            .current
            .iter()
            .zip(history.iter())
            .take(self.bands * 2)
            .map(|(&a, &b)| (i32::from(a >> 3) - i32::from(b >> 3)).pow(2) as u32)
            .sum::<u32>();
        let distortion = ((distance >> 14) as i32).min(200);
        let can_signal = writer.tell() as i32 + 3 <= self.budget;
        let mut intra = can_signal && self.force_intra;
        if can_signal && !intra {
            let mut scratch = [0; 4096];
            let mut trial = writer.trial(&mut scratch)?;
            let mut tmp = [0; 44];
            let mut trial_history = *history;
            let a = self.pass(&mut trial, &mut trial_history, &mut tmp, true)?;
            let cost = trial.tell_frac();
            let fits = trial.head - writer.head <= 149;
            let mut trial = writer.trial(&mut scratch)?;
            trial_history = *history;
            let b = self.pass(&mut trial, &mut trial_history, &mut tmp, false)?;
            intra = fits && (a, cost) < (b, trial.tell_frac());
        }
        self.pass(writer, history, residual, intra)?;
        *delayed = distortion + if intra { 0 } else { *delayed >> 2 };
        Ok(intra)
    }
}
