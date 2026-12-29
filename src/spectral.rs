//! Energy conversion and short-window decision for standard stereo.
pub(crate) const MEANS: [i32; 22] = [
    103, 100, 92, 85, 81, 77, 72, 70, 78, 75, 73, 71, 78, 74, 69, 72, 70, 74, 76, 71, 60, 60,
];

/// Fixed-point log amplitudes in Q10, relative to each band's mean.
pub fn log_bands(input: &[i32; 44]) -> [i16; 44] {
    core::array::from_fn(|i| {
        let x = input[i] << 2;
        (log_q10(x) - (MEANS[i % 22] << 6)) as i16
    })
}
pub(crate) fn log_q10(x: i32) -> i32 {
    let exponent = 18 - x.leading_zeros() as i32;
    let mantissa = (if exponent > 2 {
        x >> (exponent - 2)
    } else {
        x << (2 - exponent)
    })
    .wrapping_sub(49152);
    let mut v = -1401i32;
    for c in [2545, -5217, 15746, -6793] {
        v = ((v.wrapping_mul(mantissa) >> 15) + c) as i16 as i32;
    }
    (v >> 4) + (exponent << 10)
}

/// Look for a sudden increase over the smoothed stereo energy history.
pub fn short_blocks(current: &[i16; 22], previous: &[i16; 44], end: usize) -> Option<bool> {
    if !(15..=22).contains(&end) {
        return None;
    }
    let mut envelope = [0i32; 22];
    for i in 13..end {
        let peak = i32::from(previous[i].max(previous[i + 22]));
        envelope[i] = if i == 13 {
            peak
        } else {
            peak.max(envelope[i - 1] - 1024)
        };
    }
    for i in (13..end - 1).rev() {
        envelope[i] = envelope[i].max(envelope[i + 1] - 1024);
    }
    let sum: i32 = (13..end - 1)
        .map(|i| (i32::from(current[i]) - envelope[i].max(0)).max(0))
        .sum();
    Some(sum / (end as i32 - 14) > 1024)
}

/// Apply the 48 kHz headroom ramps to one 864-bin channel.
/// Unsupported bit rates leave the spectrum untouched.
pub fn headroom(bins: &mut [i32; 864], rate: u32) -> Option<()> {
    fn scale(x: &mut i32, gain: i32) {
        *x = ((i64::from(*x) * i64::from(gain)) >> 15) as i32;
    }
    match rate {
        88000 => {
            for (i, x) in bins[320..561].iter_mut().enumerate() {
                scale(x, 32767 - 3 * i as i32);
            }
            for (i, x) in bins[561..816].iter_mut().enumerate() {
                scale(x, 29844 - 5 * i as i32);
            }
        }
        96000 | 128000 | 192000 | 229000 => {
            for (i, x) in (68..240).zip(&mut bins[644..816]) {
                let gain = match i {
                    68..=95 => 29125 + 7 * (95 - i),
                    239 => 26990,
                    _ => 29125 - ((i - 95) * 74 + 2) / 5,
                };
                scale(x, gain);
            }
        }
        152000 if super::mode::UHQ => {
            for x in &mut bins[288..313] {
                scale(x, 30920);
            }
            for x in &mut bins[313..350] {
                scale(x, 30750);
            }
            for x in &mut bins[350..] {
                scale(x, 30620);
            }
        }
        291000 | 584000 if super::mode::UHQ => {
            for x in &mut bins[288..313] {
                scale(x, 30920);
            }
            for x in &mut bins[313..354] {
                scale(x, 30820);
            }
            for x in &mut bins[354..400] {
                scale(x, 30720);
            }
            for x in &mut bins[400..] {
                scale(x, 30620);
            }
        }
        256000 | 328000 => {
            // The two passes overlap. Preserve the truncation between them.
            for x in &mut bins[384..409] {
                scale(x, 30920);
            }
            let start = if rate == 256000 {
                350
            } else {
                for x in &mut bins[354..400] {
                    scale(x, 30720);
                }
                400
            };
            for x in &mut bins[start..] {
                scale(x, 30620);
            }
        }
        _ => return None,
    }
    Some(())
}

/// Running statistics used to choose pulse spreading and high-band tap set.
/// The caller stores the returned spread after coding the frame.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SpreadState {
    pub average: i32,
    pub high_average: i32,
    pub tap: i32,
}

impl SpreadState {
    pub fn decide(
        &mut self,
        normalized: &[[i16; 864]; 2],
        end: usize,
        previous: i32,
        update_tap: bool,
    ) -> Option<i32> {
        let edges = super::mode::EDGES.get(..=end)?;
        let mut sum = 0;
        let mut count = 0;
        let mut high = 0;
        for (i, edge) in edges.windows(2).enumerate().skip(8) {
            let start = edge[0] as usize * 8;
            let stop = edge[1] as usize * 8;
            let width = (stop - start) as i32;
            if width < 16 {
                continue;
            }
            for channel in normalized {
                let mut below = [0; 3];
                for &value in &channel[start..stop] {
                    let x = i32::from(value);
                    let power = ((x * x) >> 15) * width;
                    for (n, threshold) in below.iter_mut().zip([128, 512, 2048]) {
                        *n += 2 * i32::from(power < threshold);
                    }
                }
                if i >= 19 {
                    high += ((below[1] + below[2]) << 5) / width;
                }
                sum += 256 * below.iter().filter(|&&n| n >= width).count() as i32;
                count += 1;
            }
        }
        if update_tap {
            self.high_average = self.high_average.wrapping_add(high >> 3) >> 1;
            let bias = match self.tap {
                0 => -4,
                2 => 4,
                _ => 0,
            };
            self.tap = match self.high_average + bias {
                ..=18 => 0,
                19..=22 => 1,
                _ => 2,
            };
        }
        self.average = self.average.wrapping_add(sum / count.max(1)) >> 1;
        let score = self
            .average
            .wrapping_mul(3)
            .wrapping_sub(previous << 7)
            .wrapping_add(448);
        Some(match score {
            ..=317 => 3,
            318..=1021 => 2,
            1022..=1533 => 1,
            _ => 0,
        })
    }
}
