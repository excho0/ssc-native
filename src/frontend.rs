//! Fixed-point stereo analysis for the gain limiter.

/// Interleaved input and output, with right then left channel history.
/// Each history stores the two input delays, two feedback delays and carry.
pub fn biquad(
    input: &[i32],
    output: &mut [i32],
    coeff: &[i32; 5],
    state: &mut [i64; 10],
) -> Option<()> {
    if input.len() != output.len() || input.is_empty() || !input.len().is_multiple_of(4) {
        return None;
    }
    for (src, dst) in input.chunks_exact(2).zip(output.chunks_exact_mut(2)) {
        for ch in 0..2 {
            let h = &mut state[(1 - ch) * 5..][..5];
            let x = src[ch] << 7;
            let terms = [x, h[0] as i32, h[1] as i32, h[2] as i32, h[3] as i32];
            let sum = terms.into_iter().zip(coeff).fold(h[4], |s, (v, &c)| {
                s.wrapping_add(i64::from(v) * i64::from(c))
            });
            let hi = (sum >> 32) as i32;
            dst[ch] = hi.wrapping_add(8) >> 4;
            h[1] = h[0];
            h[0] = x.into();
            h[3] = h[2];
            h[2] = (hi << 3).into();
            h[4] = (sum as u32).into();
        }
    }
    // Carries are unsigned within a block and sign extended at its boundary.
    for i in [4, 9] {
        state[i] = i64::from(state[i] as i32);
    }
    Some(())
}

/// Sample the first pair of each 32-pair block, preserving fixed-point truncation.
pub fn power(input: &[i32]) -> Option<i32> {
    if !input.len().is_multiple_of(64) {
        return None;
    }
    let mut sum = 0u64;
    for block in input.chunks_exact(64) {
        for &x in &block[..2] {
            let square = i64::from(x) * i64::from(x);
            sum = sum.wrapping_add(((square as u64 >> 16) & !1) << 4);
        }
    }
    Some((sum >> 9) as i32)
}

/// Gain in Q15 for the 48 kHz encoder. The reference power may be
/// the unfiltered power or its difference from the filtered power.
pub fn limit_gain(filtered: i32, reference: i32, rate: u32) -> i32 {
    let above = |q: i64| filtered >= ((i64::from(reference) * q) >> 16) as i32;
    let (high, mid, low) = match rate {
        ..=96000 => (30400, 30320, 30320),
        96001..=128000 => (30900, 30140, 30140),
        _ => (31380, 30387, 29725),
    };
    if above(0xe666) {
        high
    } else if rate > 128000 && above(0xcccc) {
        mid
    } else if filtered < reference >> 2 {
        32768
    } else {
        low
    }
}

/// 48 kHz analysis filter taps for the two bitrate ranges.
pub fn taps(rate: u32) -> [i32; 5] {
    if rate <= 96000 || matches!(rate, 256000 | 328000) {
        [179736481, 359472962, 179736481, -87442742, -94632269]
    } else {
        [244098132, 488196263, 244098132, -314486606, -125035009]
    }
}

const UNITY: i32 = 1 << 22;
/// Linked stereo peak limiter. Each encoder owns its envelope history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limiter {
    envelope: i32,
    start: i32,
    previous: i32,
}

impl Default for Limiter {
    fn default() -> Self {
        Self {
            envelope: UNITY,
            start: UNITY,
            previous: 1 << 29,
        }
    }
}
impl Limiter {
    pub fn history(&self) -> [i32; 3] {
        [self.envelope, self.start, self.previous]
    }
    /// Process 108 stereo pairs at a time with a positive Q23 ceiling.
    pub fn apply(&mut self, pcm: &mut [i32; 216], ceiling: i32) -> Option<()> {
        if ceiling <= 0 {
            return None;
        }
        let mut peak = 0;
        let mut count = 0;
        for x in pcm.iter() {
            let a = x.wrapping_abs();
            peak = peak.max(a);
            count += usize::from(a > ceiling);
        }
        let target = if count >= 25 {
            (((i64::from(ceiling) << 31) / i64::from(peak)) as i32) >> 9
        } else {
            UNITY
        };
        let weight = if target > self.envelope {
            3974305i64
        } else {
            0
        };
        self.envelope = ((weight * i64::from(self.envelope)
            + (i64::from(UNITY) - weight) * i64::from(target))
            >> 22) as i32;
        let end = self.previous.min(self.envelope);
        let step = (end - self.start) / 108;
        let mut gain = i64::from(self.start);
        for pair in pcm.chunks_exact_mut(2) {
            for sample in pair {
                *sample = ((i64::from(*sample) * gain) >> 22) as i32;
            }
            gain += i64::from(step);
        }
        self.start = end;
        self.previous = self.envelope;
        Some(())
    }
}

/// Persistent 48 kHz, signed 24-bit stereo input processing.
#[derive(Default)]
pub struct Frontend {
    history: [i64; 10],
    limiter: Limiter,
}
impl Frontend {
    /// Reduce peaks in place and return the selected ceiling. Invalid input
    /// leaves both the sample buffer and the analysis history unchanged.
    pub fn process(&mut self, pcm: &mut [i32; 1728], rate: u32) -> Option<i32> {
        if !matches!(
            rate,
            88000 | 96000 | 128000 | 192000 | 229000 | 256000 | 328000
        ) || pcm.iter().any(|&x| !(-8388608..8388608).contains(&x))
        {
            return None;
        }
        let mut filtered = [0; 1728];
        biquad(pcm, &mut filtered, &taps(rate), &mut self.history)?;
        let low = power(&filtered)?;
        let total = power(pcm)?;
        let reference = if matches!(rate, 256000 | 328000) {
            total
        } else {
            total.wrapping_sub(low)
        };
        let ceiling = limit_gain(low, reference, rate) << 8;
        for block in pcm.as_chunks_mut::<216>().0 {
            self.limiter.apply(block, ceiling)?;
        }
        Some(ceiling)
    }
}
