//! One independent, native SSC stream at 48 kHz with 24-bit stereo input.
use super::{
    analysis::Analysis,
    energy,
    entropy::{Encoder, Error, Result},
    frame::{self, PrefixState, Prior},
    history::{FrameEnd, History},
    shapes::Shapes,
};

#[derive(Default)]
pub struct Codec {
    analysis: Analysis,
    prefix: PrefixState,
    history: History,
}

impl Codec {
    /// Encode 864 interleaved pairs of signed 24-bit samples. The limiter
    /// may modify the input. Reset the stream after an internal coding error.
    /// Invalid rate, packet capacity or input samples leave state unchanged.
    pub fn encode(&mut self, pcm: &mut [i32; 1728], rate: u32, packet: &mut [u8]) -> Result<usize> {
        let len = frame::payload_bytes(rate).ok_or(Error::InvalidSymbol)? + 4;
        let dest = packet.get_mut(..len).ok_or(Error::NoSpace)?;
        if pcm.iter().any(|v| !(-8388608..8388608).contains(v)) {
            return Err(Error::InvalidSymbol);
        }
        let analysis = self
            .analysis
            .process(pcm, rate)
            .ok_or(Error::InvalidSymbol)?;
        let (header, payload) = dest.split_at_mut(4);
        payload.fill(0);
        let mut enc = Encoder::new(payload);
        let prior = Prior {
            rate,
            sequence: self.history.sequence,
            previous_coded: self.history.previous_coded,
            energy: &mut self.history.energy,
        };
        let mut prepared = if super::mode::UHQ {
            self.prefix
                .prepare_with_history(&analysis, prior, &mut enc, self.history.omitted)?
        } else {
            self.prefix.prepare(&analysis, prior, &mut enc)?
        };
        let a = prepared.allocation;
        let n = prepared.end;
        let fine = a.fine.map(|v| v as u32);
        let shapes = Shapes {
            end: n,
            coded: a.coded,
            intensity: a.intensity as usize,
            dual: a.dual,
            short: prepared.short,
            spread: prepared.spread,
            balance: a.carry,
            total: prepared.band_budget,
            budgets: &a.pulses,
            tf: &prepared.resolution,
            amplitudes: &prepared.amplitudes,
        };
        shapes.encode(&mut enc, &mut prepared.normalized)?;
        if prepared.anti_collapse_reserved {
            enc.raw(u32::from(self.history.anti_collapse()), 1)?;
        }
        let left = prepared.budget_bits.saturating_sub(enc.tell());
        energy::finalise(
            &mut enc,
            &mut self.history.energy,
            &prepared.residual,
            &fine[..n],
            &a.priority[..n],
            left,
        )?;
        let range = enc.range;
        enc.finish()?;
        self.history.complete(FrameEnd {
            coded: a.coded,
            end: n,
            silent: analysis.silent,
            short: prepared.short,
            pre_analysis_bits: prepared.pre_analysis_bits,
            budget_bits: prepared.budget_bits,
            range,
        })?;
        header.copy_from_slice(&prepared.header);
        Ok(len)
    }
}
