//! Persistent predictor and allocation state for the standard 48 kHz stereo mode.
use super::entropy::{Error, Result};

const BANDS: usize = 22;
const STEREO: usize = 2 * BANDS;
const FLOOR: i16 = -28672;

/// Predictor state carried across frame boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct History {
    /// Quantized log-energies, including coarse and fine refinement, Q10.
    pub energy: [i16; STEREO],
    /// Minimum log-energy across consecutive short blocks, Q10.
    pub older: [i16; STEREO],
    /// Smoothed number of bands requested from allocation.
    pub previous_coded: usize,
    /// Consecutive short-window or exhausted pre-analysis budget frames.
    pub transient_count: u32,
    /// Number of highest bands omitted in the last frame.
    pub omitted: usize,
    /// Range state retained after coding, before flushing the packet.
    pub range: u32,
    /// Packet sequence number, incremented after finalization.
    pub sequence: u8,
}

impl Default for History {
    fn default() -> Self {
        Self {
            energy: [0; STEREO],
            older: [0; STEREO],
            previous_coded: 0,
            transient_count: 0,
            omitted: 0,
            range: 0,
            sequence: 0,
        }
    }
}

/// Inputs available immediately after the final energy refinement.
pub struct FrameEnd {
    pub coded: usize,
    pub end: usize,
    pub silent: bool,
    pub short: bool,
    pub pre_analysis_bits: u32,
    pub budget_bits: u32,
    pub range: u32,
}

/// Limit the allocation history to a one-band change per frame once initialized.
pub fn smooth_coded(previous: usize, coded: usize) -> Option<usize> {
    if previous > BANDS || !(1..=BANDS).contains(&coded) {
        return None;
    }
    Some(if previous == 0 {
        coded
    } else {
        coded.clamp(previous - 1, previous + 1)
    })
}

impl History {
    /// Value of the raw anti-collapse flag on transient frames when allocation
    /// reserved a bit for it. The flag depends on earlier frames.
    pub fn anti_collapse(&self) -> bool {
        self.transient_count < 2
    }

    /// Update the predictor after final energy refinement.
    /// The sequence advances modulo 256 for the next frame.
    pub fn complete(&mut self, frame: FrameEnd) -> Result<()> {
        if !(1..=BANDS).contains(&frame.end) || frame.coded > frame.end {
            return Err(Error::InvalidSymbol);
        }
        self.previous_coded =
            smooth_coded(self.previous_coded, frame.coded).ok_or(Error::InvalidSymbol)?;
        if frame.silent {
            self.energy.fill(FLOOR);
        }
        for channel in self.energy.chunks_exact_mut(BANDS) {
            channel[frame.end..].fill(FLOOR);
        }
        for (older, &energy) in self.older.iter_mut().zip(&self.energy) {
            *older = if frame.short {
                (*older).min(energy)
            } else {
                energy
            };
        }
        self.transient_count = if frame.short
            || frame.silent
            || frame.pre_analysis_bits.saturating_add(3) > frame.budget_bits
        {
            self.transient_count.wrapping_add(1)
        } else {
            0
        };
        self.omitted = BANDS - frame.end;
        self.range = frame.range;
        self.sequence = self.sequence.wrapping_add(1);
        Ok(())
    }
}
