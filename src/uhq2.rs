//! Experimental 96 kHz, stereo SSC encoder.
#![allow(
    clippy::duplicate_mod,
    reason = "Each DSP module binds to different band geometry and mode-specific state through super"
)]
// Compile the shared DSP stages against a private set of band tables.
// Keeping these paths private prevents callers from mixing the two modes.
use super::{energy, entropy, fixed, history, pitch, pulses, transform};
#[path = "allocation.rs"]
mod allocation;
#[allow(dead_code)] // The diagnostic ceiling is used only by the 48 kHz probe.
#[path = "analysis.rs"]
mod analysis;
#[path = "boosts.rs"]
mod boosts;
#[path = "codec.rs"]
mod codec;
#[path = "frame.rs"]
mod frame;
#[path = "uhq_mode.rs"]
mod mode;
mod frontend {
    use super::super::frontend::{Limiter, biquad, power, taps};

    #[derive(Default)]
    pub struct Frontend {
        history: [i64; 10],
        limiter: Limiter,
    }
    impl Frontend {
        pub fn process(&mut self, pcm: &mut [i32; 1728], rate: u32) -> Option<i32> {
            super::frame::payload_bytes(rate)?;
            let mut filtered = [0; 1728];
            // The 96 kHz analysis uses the same narrow filter as the 88 kbps mode.
            biquad(pcm, &mut filtered, &taps(88000), &mut self.history)?;
            let low = power(&filtered)?;
            let total = power(pcm)?;
            let above = |threshold: i64| low >= ((i64::from(total) * threshold) >> 16) as i32;
            let gain = if above(0xf0a4) {
                31564
            } else if above(0xeb85) {
                if rate == 152000 { 31314 } else { 31233 }
            } else if above(0xe666) {
                if rate == 152000 { 31084 } else { 30964 }
            } else if above(0xcccc) {
                if rate == 152000 { 30864 } else { 30814 }
            } else {
                30164
            };
            let ceiling = gain << 8;
            for block in pcm.as_chunks_mut::<216>().0 {
                self.limiter.apply(block, ceiling)?;
            }
            Some(ceiling)
        }
    }
}
#[allow(dead_code)] // Public low-level probes in the shared partition implementation.
#[path = "partition.rs"]
mod partition;
#[path = "shapes.rs"]
mod shapes;
#[path = "spectral.rs"]
mod spectral;
#[path = "time_frequency.rs"]
mod time_frequency;

pub const SAMPLE_RATE: u32 = 96_000;
pub const BITRATE: u32 = 584_000;
pub const PAIRS: usize = 864;
pub const PACKET_BYTES: usize = 660;
#[derive(Default)]
pub struct Encoder(codec::Codec);
impl Encoder {
    /// Encode one frame without resetting stream history when the bitrate changes.
    pub fn encode_at(
        &mut self,
        pcm: &mut [i32; PAIRS * 2],
        rate: u32,
        out: &mut [u8],
    ) -> entropy::Result<usize> {
        self.0.encode(pcm, rate, out)
    }
    /// Consume 864 interleaved signed 24-bit stereo pairs, one 9 ms packet.
    /// The limiter may change the input. Use one encoder per stream.
    pub fn encode(
        &mut self,
        pcm: &mut [i32; PAIRS * 2],
        out: &mut [u8; PACKET_BYTES],
    ) -> entropy::Result<()> {
        self.0.encode(pcm, BITRATE, out).map(|_| ())
    }
}

mod header {
    use super::fixed;
    pub fn upper_bands(s: &[i32]) -> Option<(u8, u8)> {
        if s.len() != 1728 {
            return None;
        }
        // Scan four 144-bin high bands from the top. Each has eight
        // 18-bin subdivisions. The first one above threshold sets the cutoff.
        for group in 0..4 {
            for bin in (0..8).rev() {
                let start = 720 - 144 * group + 18 * bin;
                let power = |offset: usize| fixed::band_amplitude(&s[offset..offset + 18]);
                if power(start).wrapping_add(power(start + 864)) > 12001 {
                    return Some((group as u8, bin as u8));
                }
            }
        }
        Some((3, 0))
    }
    pub fn stereo_header(rate: u32, seq: u8, &(group, bin): &(u8, u8)) -> Option<[u8; 4]> {
        let tag = match rate {
            584000 => 3,
            291000 => 0,
            152000 => 6,
            _ => return None,
        };
        let (group, bin) = if rate == 152000 { (0, 7) } else { (group, bin) };
        Some([
            0xff,
            0xe0 | (seq >> 4),
            (seq << 4) | (group << 2) | 1,
            (bin << 5) | tag,
        ])
    }
}

/// Queue feedback for 9 ms UHQ2 packets. This policy is independent of DSP history.
#[derive(Default)]
pub struct Adaptive {
    level: usize,
    congested: u8,
    clear: u8,
}

impl Adaptive {
    pub fn rate(&self) -> u32 {
        [BITRATE, 291_000, 152_000][self.level]
    }

    /// Observe the previous transport queue in bytes. Missing readings interrupt both runs.
    pub fn observe(&mut self, queued: u32) -> u32 {
        let packet = [672, 342, 186][self.level]; // includes 12 RTP bytes
        if queued != u32::MAX && queued >= 4 * packet && self.level < 2 {
            self.clear = 0;
            self.congested += 1;
            if self.congested == 12 {
                self.level += 1;
                self.congested = 0;
            }
        } else if queued <= packet && self.level > 0 {
            self.congested = 0;
            self.clear += 1;
            if self.clear == 112 {
                self.level -= 1;
                self.clear = 0;
            }
        } else {
            self.congested = 0;
            self.clear = 0;
        }
        self.rate()
    }
}
