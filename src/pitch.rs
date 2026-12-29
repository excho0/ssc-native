//! Pitch analysis in the standard 48 kHz stereo mode.

fn dot(x: &[i16], y: &[i16]) -> i32 {
    x.iter().zip(y).fold(0i32, |s, (&a, &b)| {
        s.wrapping_add(i32::from(a) * i32::from(b))
    })
}

/// Five lags with a fixed-length overlap. Used before the tail correction.
pub fn five_lags(x: &[i16; 940], y: &[i16; 944]) -> [i32; 5] {
    core::array::from_fn(|i| dot(x, &y[i..]))
}

/// Compute the coarse search in groups of four lags and eight samples.
/// As in the ARM kernel, partial groups are left untouched.
pub fn search_correlations(x: &[i16], y: &[i16], out: &mut [i32]) -> Option<i32> {
    let n = x.len() / 8 * 8;
    let lags = out.len() / 4 * 4;
    let mut best = 1;
    if lags == 0 {
        return Some(best);
    }
    if y.len() < n.checked_add(lags - 1)? {
        return None;
    }
    for (i, v) in out[..lags].iter_mut().enumerate() {
        *v = dot(&x[..n], &y[i..]);
        best = best.max(*v);
    }
    Some(best)
}

/// Return normalized autocorrelations for lags 0..=4 and their common
/// binary exponent. Rounding happens before computing the dot products.
pub fn autocorrelation(input: &[i16; 944]) -> ([i32; 5], i32) {
    let energy = input
        .iter()
        .fold(0x1d801u32, |s, &v| s + ((i32::from(v).pow(2) as u32) >> 9));
    let shift = 11u32.saturating_sub(energy.leading_zeros()) / 2;
    let mut exponent = 2 * shift as i32;
    let bias = (1 << shift) >> 1;
    let scaled = input.map(|v| ((i32::from(v) + bias) >> shift) as i16);
    let mut ac = five_lags(scaled.first_chunk().unwrap(), &scaled);
    for (lag, value) in ac.iter_mut().enumerate() {
        *value = value.wrapping_add(dot(&scaled[940..], &scaled[940 + lag..]));
    }
    if exponent == 0 {
        ac[0] = ac[0].wrapping_add(1);
    }
    if ac[0] < 1 << 28 {
        let left = ac[0].leading_zeros().wrapping_sub(3);
        exponent = exponent.wrapping_sub(left as i32);
        ac = ac.map(|v| v.wrapping_shl(left));
    } else if ac[0] >= 1 << 29 {
        let right = if ac[0] >= 1 << 30 { 2 } else { 1 };
        exponent += right;
        ac = ac.map(|v| v >> right);
    }
    (ac, exponent)
}

fn mul31(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b)) >> 31) as i32
}

/// Normalized fractional division for the LPC reflection coefficients.
fn fraction(num: i32, den: i32) -> i32 {
    let shift = den.leading_zeros() as i32 - 2;
    let normalize = |v: i32| if shift >= 0 { v << shift } else { v >> -shift };
    let n = normalize(num);
    let d = normalize(den);
    let r = (super::fixed::reciprocal((d + 32768) >> 16).unwrap() + 4) >> 3;
    let scale = |v: i32| ((i64::from(v) * i64::from(r)) >> 15) as i32;
    let first = scale(n);
    let residual = (n.wrapping_add(2) >> 2).wrapping_sub(mul31(first, d));
    let q = first.wrapping_add(scale(residual) << 2);
    (i64::from(q) * 4).clamp(-2147483647, 2147483647) as i32
}

/// Fourth-order linear prediction with Q12 output.
pub fn lpc(ac: [i32; 5]) -> [i16; 4] {
    let mut error = ac[0];
    let mut coeff = [0i32; 4];
    if !(1..1 << 30).contains(&error) {
        return [0; 4];
    }
    for i in 0..4 {
        let mut residual = ac[i + 1];
        for j in 0..i {
            residual = residual.wrapping_add(mul31(ac[i - j], coeff[j]) << 3);
        }
        let k = -fraction(residual & !7, error);
        let old = coeff;
        for j in 0..i {
            coeff[j] = old[j].wrapping_add(mul31(k, old[i - 1 - j]));
        }
        coeff[i] = k >> 3;
        error -= mul31(mul31(k, k), error);
        if error == 0 || error < ac[0] >> 10 {
            break;
        }
    }
    coeff.map(|v| (v.wrapping_add(32768) >> 16) as i16)
}

fn whiten(samples: &mut [i16; 944]) {
    let (mut ac, _) = autocorrelation(samples);
    ac[0] += ac[0] >> 13;
    for (i, lag) in ac.iter_mut().enumerate().skip(1) {
        *lag -= ((i64::from(*lag) * (i * i) as i64) >> 14) as i32;
    }
    let mut coeff = [0; 5];
    for (i, (v, weight)) in lpc(ac)
        .into_iter()
        .zip([29490, 26540, 23885, 21496])
        .enumerate()
    {
        let tap = (i32::from(v) * weight) >> 15;
        coeff[i] += tap;
        coeff[i + 1] = (tap * 26214) >> 15;
    }
    coeff[0] += 3277;
    for i in (0..samples.len()).rev() {
        let mut sum = 2048i32;
        for j in 0..i.min(5) {
            sum = sum.wrapping_add(i32::from(samples[i - 1 - j]) * i32::from(coeff[j] as i16));
        }
        samples[i] = samples[i].wrapping_add((sum >> 12) as i16);
    }
}

/// Mix and decimate two contiguous 1,888-sample planes, then whiten the signal.
pub fn downsample(input: &[[i32; 1888]; 2]) -> [i16; 944] {
    let peak = input
        .as_flattened()
        .iter()
        .map(|v| v.wrapping_abs())
        .fold(1, i32::max);
    let shift = 21u32.saturating_sub(peak.leading_zeros()) + 1;
    let mut out = core::array::from_fn(|i| {
        let k = i * 2;
        let channel = |x: &[i32; 1888]| {
            let prev = if k == 0 { 0 } else { x[k - 1] };
            let sides = prev.wrapping_add(x[k + 1]) >> 1;
            (x[k].wrapping_add(sides) >> 1) >> shift
        };
        (channel(&input[0]) + channel(&input[1])) as i16
    });
    whiten(&mut out);
    out
}

/// Rank two lags by squared positive correlation over sliding energy.
/// The Q15 products must be truncated independently before comparing.
fn rank(y: &[i16], n: usize, values: &[i32], peak: i32, shift: u32) -> [usize; 2] {
    let square = |v: i16| i32::from(v).pow(2) >> shift;
    let mut energy = y[..n].iter().fold(1i32, |s, &v| s.wrapping_add(square(v)));
    let mut indices = [0, 1];
    let mut num = [-1; 2];
    let mut den = [0; 2];
    let scale = peak.leading_zeros() as i32 - 17;
    let product = |a: i32, b: i32| ((i64::from(a) * i64::from(b)) >> 15) as i32;
    for (i, &v) in values.iter().enumerate() {
        if v > 0 {
            let normalized = if scale < 0 { v >> -scale } else { v << scale };
            let score = normalized.pow(2) >> 15;
            let better = |j: usize| product(score, den[j]) > product(num[j], energy);
            if better(1) {
                if better(0) {
                    indices.swap(0, 1);
                    num.swap(0, 1);
                    den.swap(0, 1);
                    indices[0] = i;
                    num[0] = score;
                    den[0] = energy;
                } else {
                    indices[1] = i;
                    num[1] = score;
                    den[1] = energy;
                }
            }
        }
        energy = energy.wrapping_add(square(y[n + i]) - square(y[i])).max(1);
    }
    indices
}

// When the correlation has regularly spaced peaks, favor the latest pair.
fn tone(values: &[i32; 245], best: [usize; 2], peak: i32) -> [usize; 2] {
    let threshold = ((i64::from(peak) * 30512) >> 15) as i32;
    let lo = best[0].min(best[1]);
    let hi = best[0].max(best[1]);
    if values[lo] < threshold || values[hi] < threshold || hi - lo < 5 {
        return best;
    }
    let mut spacing = hi - lo - usize::from(values[hi + 1] <= values[hi - 1]);
    if spacing < 5 {
        return best;
    }
    for d in 2..spacing {
        let i = lo + d;
        if values[i] > threshold {
            spacing = d - usize::from(values[i] > values[i + 1] && values[i - 1] > values[i + 1]);
            break;
        }
    }
    if !(5..=122).contains(&spacing) {
        return best;
    }
    let mut last = hi;
    let mut next = hi + spacing;
    while next < 243 {
        let i = next;
        if values[i].max(values[i + 1]) < threshold {
            return best;
        }
        last = i;
        next = i + spacing + usize::from(values[i] <= values[i + 1]);
    }
    let mut pos = hi;
    while pos > spacing {
        let i = pos - spacing;
        if values[i].max(values[i - 1]) < threshold {
            return best;
        }
        pos = i - usize::from(values[i] <= values[i - 1]);
    }
    if last <= spacing {
        return best;
    }
    let prev = last - spacing;
    [last, prev - usize::from(values[prev] <= values[prev - 1])]
}

#[derive(Default)]
pub struct Search {
    // At the upper boundary tone detection can inspect the next slot
    // in the same correlation workspace reused by the two passes.
    neighbor: i32,
}
impl Search {
    /// Find an offset in original sample units, before period conversion.
    pub fn offset(&mut self, history: &[i16; 944]) -> i32 {
        let x = &history[512..];
        let reduced: [i16; 216] = core::array::from_fn(|i| x[2 * i]);
        let past: [i16; 460] = core::array::from_fn(|i| history[2 * i]);
        let mut coarse = [0; 245];
        coarse[244] = self.neighbor;
        let peak = search_correlations(&reduced, &past, &mut coarse[..244]).unwrap();
        let best = tone(&coarse, rank(&past, 216, &coarse[..244], peak, 0), peak);
        let mut fine = [0; 489];
        let mut max = 1;
        for (i, value) in fine.iter_mut().enumerate() {
            if best.iter().any(|&lag| i.abs_diff(2 * lag) <= 2) {
                *value = dot(x, &history[i..]).max(-1);
                max = max.max(*value);
            }
        }
        self.neighbor = fine[244];
        let i = rank(history, 432, &fine, max, 1)[0];
        let mut offset = (i * 2) as i32;
        if i > 0 && i + 1 < fine.len() {
            offset -= interpolate(fine[i - 1], fine[i], fine[i + 1]);
        }
        offset
    }
}

/// Period in original PCM samples and its unscaled Q15 predictor gain.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Estimate {
    pub period: i32,
    pub gain: i16,
}

fn normalized_gain(correlation: i32, energy: i32, delayed: i64, paired: bool) -> i16 {
    let power = ((i64::from(energy) * delayed) >> (32 - u32::from(paired))) as i32;
    let p = power.wrapping_add(1);
    let log = 31 - p.leading_zeros() as i32;
    let shift = (log - 14) & !1;
    let m = if shift > 0 { p >> shift } else { p << -shift };
    let inv = super::fixed::rsqrt_norm(m as u16);
    let scaled = ((i64::from(correlation) * i64::from(inv)) >> 15) as i32;
    (scaled >> ((log >> 1) + 1)).min(32767) as i16
}

fn interpolate(left: i32, center: i32, right: i32) -> i32 {
    let adjust = |a: i32, b: i32| {
        b.wrapping_sub(a) > ((i64::from(center.wrapping_sub(a)) * 22938) >> 15) as i32
    };
    if adjust(left, right) {
        1
    } else if adjust(right, left) {
        -1
    } else {
        0
    }
}

/// Check shorter periods against the initial lag, with a bias for continuity.
/// The previous gain is the encoder's stored gain, after its gain scaling.
pub fn refine(history: &[i16; 944], offset: i32, previous: Estimate) -> Option<Estimate> {
    if !(0..=977).contains(&offset) {
        return None;
    }
    let initial = (((1024 - offset) / 2) as usize).min(511);
    let x = &history[512..];
    let corr = |lag: usize| dot(x, &history[512 - lag..]);
    let mut energies = [0i32; 513];
    let energy = dot(x, x);
    energies[0] = energy;
    for i in 1..=512 {
        let a = i32::from(history[512 - i]);
        let b = i32::from(history[944 - i]);
        energies[i] = energies[i - 1].wrapping_add(a * a).wrapping_sub(b * b);
    }
    let mut lag = initial;
    let mut xy = corr(initial);
    let mut yy = energies[initial];
    let mut gain = normalized_gain(xy, energy, i64::from(yy), false);
    let base = i32::from(gain);
    for k in 2..=15 {
        let divide = |factor: usize| (2 * initial * factor + k) / (2 * k);
        let candidate = divide(1);
        if candidate < 7 {
            break;
        }
        let other = if k == 2 {
            if initial + candidate > 512 {
                initial
            } else {
                initial + candidate
            }
        } else {
            divide(if k % 2 == 1 {
                2
            } else if k % 3 != 0 {
                3
            } else {
                5
            })
        };
        let cross = corr(candidate).wrapping_add(corr(other));
        let power = i64::from(energies[candidate]) + i64::from(energies[other]);
        let score = normalized_gain(cross, energy, power, true);
        let continuity = match (candidate as i32).abs_diff(previous.period >> 1) {
            0 | 1 => i32::from(previous.gain),
            2 if 5 * k * k < initial => i32::from(previous.gain) >> 1,
            _ => 0,
        };
        let (floor, weight) = if candidate < 21 {
            (13107, 27853)
        } else {
            (9830, 22938)
        };
        let threshold = floor.max(((base * weight) >> 15) - continuity);
        if score > threshold as i16 {
            lag = candidate;
            xy = cross;
            yy = power as i32;
            gain = score;
        }
    }
    let cap = if yy <= xy.max(0) {
        32767
    } else {
        (fraction(xy.max(0), yy.saturating_add(1)) >> 16) as i16
    };
    let delta = interpolate(corr(lag - 1), corr(lag), corr(lag + 1));
    Some(Estimate {
        period: (2 * lag as i32 + delta).max(15),
        gain: gain.min(cap),
    })
}

/// Q15 activation threshold for the pitch prefilter.
pub fn threshold(previous: Estimate, period: i32, bytes: i32) -> i16 {
    let base = if i64::from(previous.period.abs_diff(period)) * 10 > i64::from(period) {
        13108
    } else {
        6554
    };
    let budget = if bytes < 25 {
        6554
    } else if bytes < 35 {
        3277
    } else {
        0
    };
    let discount = if previous.gain > 18022 {
        6554
    } else if previous.gain > 13107 {
        3277
    } else {
        0
    };
    (base + budget - discount).max(6554)
}

/// Return the 3-bit gain index and reconstructed Q15 gain when enabled.
pub fn quantize(previous: i16, threshold: i16, gain: i16) -> Option<(u8, i16)> {
    if gain < threshold {
        return None;
    }
    let stable = if gain.abs_diff(previous) < 3277 {
        previous
    } else {
        gain
    };
    let index = if stable < 1536 {
        0
    } else {
        (((((i32::from(stable) + 1536) >> 10) * 86) >> 8) - 1).min(7)
    };
    Some((index as u8, ((index + 1) * 3072) as i16))
}

impl Search {
    /// Analyze one pitch history and apply encoder gain scaling and hysteresis.
    pub fn analyze(
        &mut self,
        input: &[[i32; 1888]; 2],
        previous: Estimate,
        bytes: i32,
    ) -> (Estimate, Option<u8>) {
        let samples = downsample(input);
        let offset = self.offset(&samples);
        let raw = refine(&samples, offset, previous).unwrap();
        let period = raw.period.min(1022);
        let scaled = ((i32::from(raw.gain) * 22938) >> 15) as i16;
        let minimum = threshold(previous, period, bytes);
        let index = quantize(previous.gain, minimum, scaled);
        (
            Estimate {
                period,
                gain: index.map_or(0, |v| v.1),
            },
            index.map(|v| v.0),
        )
    }
}

/// Apply the pitch prefilter to the last 864 samples of a channel.
/// Gains are signed coefficients (negative for the encoder).
pub fn comb(input: &[i32; 1888], old: Estimate, new: Estimate) -> Option<[i32; 864]> {
    for setting in [old, new] {
        if setting.gain != 0 && !(15..=1022).contains(&setting.period) {
            return None;
        }
    }
    let taps = |gain: i16| [10048, 7112, 4248].map(|t| (t * i32::from(gain)) >> 15);
    let old_taps = taps(old.gain);
    let new_taps = taps(new.gain);
    Some(core::array::from_fn(|i| {
        let current = 1024 + i;
        let contribution = |setting: Estimate, coeff: [i32; 3], window: Option<i32>| {
            if setting.gain == 0 {
                return 0i64;
            }
            let center = current - setting.period as usize;
            let values = [
                input[center],
                input[center - 1].wrapping_add(input[center + 1]),
                input[center - 2].wrapping_add(input[center + 2]),
            ];
            coeff
                .into_iter()
                .zip(values)
                .fold(0i64, |sum, (tap, sample)| {
                    let weight =
                        window.map_or(i64::from(tap), |w| (i64::from(tap) * i64::from(w)) >> 15);
                    sum.wrapping_add(weight * i64::from(sample))
                })
        };
        let filtered = if i < 108 {
            let w = super::transform::SQUARED[i];
            let a = contribution(old, old_taps, Some(i32::MAX - w));
            let b = contribution(new, new_taps, Some(w));
            a.wrapping_add(b).wrapping_add(1 << 30) >> 31
        } else {
            (contribution(new, new_taps, None) + 16384) >> 15
        };
        input[current].wrapping_add(filtered as i32)
    }))
}
