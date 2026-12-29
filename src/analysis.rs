//! Stateful 48 kHz PCM to planar transform windows.
use super::{
    frontend::Frontend,
    pitch::{Estimate, Search, comb},
};

#[derive(Default)]
pub struct Analysis {
    frontend: Frontend,
    pitch: Search,
    previous: Estimate,
    history: [Channel; 2],
}
struct Channel {
    unfiltered: [i32; 1024],
    overlap: [i32; 108],
}
impl Default for Channel {
    fn default() -> Self {
        Self {
            unfiltered: [0; 1024],
            overlap: [0; 108],
        }
    }
}
pub struct Frame {
    pub ceiling: i32,
    pub silent: bool,
    pub pitch: Estimate,
    pub gain_index: Option<u8>,
    pub windows: [[i32; 972]; 2],
}
impl Analysis {
    /// Process one interleaved signed 24-bit frame. The limiter updates
    /// the PCM in place. Channel history remains private to this stream.
    pub fn process(&mut self, pcm: &mut [i32; 1728], rate: u32) -> Option<Frame> {
        let ceiling = self.frontend.process(pcm, rate)?;
        let silent = pcm.iter().all(|&x| x == 0)
            && self
                .history
                .iter()
                .all(|c| c.unfiltered[916..].iter().all(|&x| x == 0));
        let mut input = [[0; 1888]; 2];
        for (ch, plane) in input.iter_mut().enumerate() {
            plane[..1024].copy_from_slice(&self.history[ch].unfiltered);
            for (v, pair) in plane[1024..].iter_mut().zip(pcm.chunks_exact(2)) {
                *v = pair[ch] << 4;
            }
        }
        // Every supported bitrate is above the 35-byte threshold.
        let (pitch, gain_index) = if silent {
            (
                Estimate {
                    period: 15,
                    gain: 0,
                },
                None,
            )
        } else {
            self.pitch.analyze(&input, self.previous, 35)
        };
        let invert = |v: Estimate| Estimate {
            period: v.period.max(15),
            gain: -v.gain,
        };
        let mut windows = [[0; 972]; 2];
        for ((channel, plane), window) in self
            .history
            .iter_mut()
            .zip(input.iter())
            .zip(windows.iter_mut())
        {
            let filtered = comb(plane, invert(self.previous), invert(pitch))?;
            window[..108].copy_from_slice(&channel.overlap);
            window[108..].copy_from_slice(&filtered);
            channel.overlap.copy_from_slice(&filtered[756..]);
            channel.unfiltered.copy_from_slice(&plane[864..]);
        }
        self.previous = pitch;
        Some(Frame {
            ceiling,
            silent,
            pitch,
            gain_index,
            windows,
        })
    }
}

impl Frame {
    /// Write the silence symbol and, for active frames, the pitch side data.
    /// The caller handles the separate packet budget adjustment for silence.
    pub fn write_pitch(
        &self,
        writer: &mut super::entropy::Encoder<'_>,
    ) -> super::entropy::Result<()> {
        writer.bit_logp(self.silent, 15)?;
        if self.silent {
            return Ok(());
        }
        writer.bit_logp(self.gain_index.is_some(), 1)?;
        if let Some(index) = self.gain_index {
            let code = (self.pitch.period as u32).wrapping_add(1);
            if !(16..1024).contains(&code) || index > 7 {
                return Err(super::entropy::Error::InvalidSymbol);
            }
            let bits = code.ilog2();
            writer.uint(bits - 4, 6)?;
            writer.raw(code - (1 << bits), bits)?;
            writer.raw(u32::from(index), 3)?;
        }
        Ok(())
    }
}

impl Frame {
    /// Produce planar, shaped spectra for the long analysis pass or the
    /// eight interleaved short blocks selected on a transient.
    pub fn spectrum(&self, rate: u32, short: bool) -> Option<[[i32; 864]; 2]> {
        use super::{mode::EDGES, spectral::headroom, transform::mdct};
        let mut output = [[0; 864]; 2];
        for (window, bins) in self.windows.iter().zip(&mut output) {
            if short {
                for block in 0..8 {
                    let start = block * 108;
                    mdct(&window[start..start + 216], &mut bins[block..], 8).ok()?;
                }
            } else {
                mdct(window, bins, 1).ok()?;
            }
            if rate < 192000 {
                bins[EDGES[21] as usize * 8..].fill(0);
            }
            headroom(bins, rate)?;
        }
        Some(output)
    }
}
