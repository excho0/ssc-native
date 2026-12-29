//! Independent frame analysis and energy allocation for 48 kHz stereo.
use super::{
    allocation::{self, Allocation, Budget},
    analysis, boosts, energy,
    entropy::{Encoder, Error, Result},
    fixed, header, mode, spectral,
    time_frequency::Decision,
};

/// Payload excludes the four-byte SSC header. The Fold6 encoder sizes
/// packets with a 44,100 Hz nominal rate and a Q7 overhead in its
/// standard modes, then rounds the payload down to an even byte count.
pub fn payload_bytes(rate: u32) -> Option<usize> {
    if mode::UHQ {
        return match rate {
            584000 => Some(656),
            291000 => Some(326),
            152000 => Some(170),
            _ => None,
        };
    }
    let rate = match rate {
        88000 | 96000 | 128000 | 192000 | 229000 | 256000 | 328000 => rate,
        _ => return None,
    };
    let bytes = (rate * 864 / (44100 * 8)) as usize;
    let bytes = bytes + if rate <= 229000 { (bytes * 3) >> 7 } else { 0 };
    Some(bytes & !1)
}

/// Predictor and allocation state supplied by the previously completed frame.
pub struct Prior<'a> {
    pub rate: u32,
    pub sequence: u8,
    pub previous_coded: usize,
    pub energy: &'a mut [i16; 44],
}

/// Native stages up to and including fine energy, immediately before
/// pulse quantization. Bit budgets and carry use eighths of a bit.
pub struct Prepared {
    pub header: [u8; 4],
    pub normalized: [[i16; 864]; 2],
    pub amplitudes: [i32; 44],
    pub allocation: Allocation,
    pub residual: [i16; 44],
    pub end: usize,
    pub short: bool,
    pub pre_analysis_bits: u32,
    pub budget_bits: u32,
    pub band_budget: i32,
    pub spread: usize,
    pub resolution: [i8; 22],
    pub anti_collapse_reserved: bool,
}

#[derive(Debug, Clone)]
pub struct PrefixState {
    pub spread: spectral::SpreadState,
    pub previous_spread: usize,
    pub delayed_distortion: i32,
}
impl Default for PrefixState {
    fn default() -> Self {
        Self {
            spread: spectral::SpreadState {
                average: 256,
                high_average: 0,
                tap: 0,
            },
            previous_spread: 2,
            delayed_distortion: 1,
        }
    }
}

fn amplitudes(spectrum: &[[i32; 864]; 2]) -> [i32; 44] {
    core::array::from_fn(|i| {
        let band = i % 22;
        let begin = mode::EDGES[band] as usize * 8;
        let end = mode::EDGES[band + 1] as usize * 8;
        fixed::band_amplitude(&spectrum[i / 22][begin..end])
    })
}

impl PrefixState {
    /// Encode the prefix of a prepared PCM frame with an empty range writer.
    /// On success, energy contains its fine-quantized predictor values.
    pub fn prepare(
        &mut self,
        frame: &analysis::Frame,
        prior: Prior<'_>,
        writer: &mut Encoder<'_>,
    ) -> Result<Prepared> {
        self.prepare_with_history(frame, prior, writer, 0)
    }

    pub(crate) fn prepare_with_history(
        &mut self,
        frame: &analysis::Frame,
        prior: Prior<'_>,
        writer: &mut Encoder<'_>,
        omitted: usize,
    ) -> Result<Prepared> {
        let bytes = payload_bytes(prior.rate).ok_or(Error::InvalidSymbol)?;
        if writer.buf.len() != bytes
            || writer.tell() != 1
            || omitted > if mode::UHQ { 4 } else { 3 }
            || prior.previous_coded > 22
        {
            return Err(Error::InvalidSymbol);
        }
        let budget_bits = bytes as u32 * 8;
        let end = 22;
        frame.write_pitch(writer)?;
        if frame.silent {
            // The silence symbol consumes the remaining frame budget.
            writer.total += budget_bits - writer.tell();
        }
        let pre_analysis_bits = writer.tell();
        let mut spectrum = frame
            .spectrum(prior.rate, false)
            .ok_or(Error::InvalidSymbol)?;
        let mut magnitudes = amplitudes(&spectrum);
        let long = spectral::log_bands(&magnitudes);
        let can_signal_short = pre_analysis_bits + 3 <= budget_bits;
        let first = long[..22].try_into().unwrap();
        let short =
            can_signal_short && spectral::short_blocks(first, prior.energy, end - omitted).unwrap();
        if can_signal_short {
            writer.bit_logp(short, 3)?;
        }
        let current = if short {
            spectrum = frame
                .spectrum(prior.rate, true)
                .ok_or(Error::InvalidSymbol)?;
            magnitudes = amplitudes(&spectrum);
            spectral::log_bands(&magnitudes)
        } else {
            long
        };
        let upper = header::upper_bands(spectrum.as_flattened()).ok_or(Error::InvalidSymbol)?;
        let header = header::stereo_header(prior.rate, prior.sequence, &upper)
            .ok_or(Error::InvalidSymbol)?;
        // UHQ2 signals the omitted band count in bits 2 and 3.
        let end = if mode::UHQ && prior.rate == 152000 {
            18
        } else if mode::UHQ {
            22 - ((header[2] >> 2) & 3) as usize
        } else {
            end
        };

        let mut normalized = [[0; 864]; 2];
        for band in 0..end {
            let begin = mode::EDGES[band] as usize * 8;
            let end = mode::EDGES[band + 1] as usize * 8;
            for ch in 0..2 {
                fixed::normalize(
                    &spectrum[ch][begin..end],
                    &mut normalized[ch][begin..end],
                    magnitudes[ch * 22 + band],
                )
                .ok_or(Error::InvalidSymbol)?;
            }
        }
        let mut residual = [0; 44];
        energy::Coarse {
            current: &current,
            bands: end,
            budget: budget_bits as i32,
            available_bytes: bytes as i32,
            force_intra: false,
        }
        .encode(
            writer,
            prior.energy,
            &mut residual,
            &mut self.delayed_distortion,
        )?;
        let resolution = Decision::analyze(
            &normalized[0],
            short,
            mode::UHQ || prior.rate > 229000,
            bytes,
        )
        .encode(writer)?;
        if writer.tell() + 4 <= budget_bits {
            let spread = if short || bytes < 20 {
                2
            } else {
                self.spread
                    .decide(
                        &normalized,
                        end,
                        self.previous_spread as i32,
                        frame.gain_index.is_some(),
                    )
                    .ok_or(Error::InvalidSymbol)? as usize
            };
            writer.icdf(spread, &[25, 23, 2, 0], 5)?;
            self.previous_spread = spread;
        }
        let boosts = boosts::Analysis {
            long: &long,
            current: &current,
            history: prior.energy,
            short,
        }
        .encode(writer, &mode::LIMITS[..end])?;
        let trim = if allocation::trim_fits(writer, boosts.reserved) {
            let trim =
                allocation::trim(&normalized, &current, end, short).ok_or(Error::InvalidSymbol)?;
            writer.icdf(trim as usize, &allocation::TRIM_ICDF, 7)?;
            trim
        } else {
            5
        };
        let (total, anti_collapse_reserved) =
            allocation::remaining(bytes, writer.tell_frac(), short).ok_or(Error::InvalidSymbol)?;
        let allocation = allocation::allocate(
            &Budget {
                total,
                end,
                previous: prior.previous_coded as i32,
                intensity: end as i32,
                dual: allocation::dual_stereo(&normalized),
                trim,
                limits: &mode::LIMITS,
                boosts: &boosts.offsets,
                edges: &mode::EDGES,
                log_width: &mode::LOG_WIDTH,
                curves: if prior.rate > 192000 {
                    &mode::ALTERNATE
                } else {
                    &mode::CURVES
                },
            },
            writer,
        )?;
        energy::fine(
            writer,
            prior.energy,
            &mut residual,
            &allocation.fine.map(|x| x as u32)[..end],
        )?;
        let band_budget = bytes as i32 * 64 - 8 * i32::from(anti_collapse_reserved);
        Ok(Prepared {
            header,
            normalized,
            amplitudes: magnitudes,
            allocation,
            residual,
            end,
            short,
            pre_analysis_bits,
            budget_bits,
            band_budget,
            spread: self.previous_spread,
            resolution,
            anti_collapse_reserved,
        })
    }
}
