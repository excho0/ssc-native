//! Dynamic allocation for the 48 kHz stereo mode.
//! Requests count increments. Signaled offsets and their cost use eighth-bits.
use super::{
    entropy::{Encoder, Error, Result},
    mode::{EDGES, LOG_WIDTH},
    spectral::MEANS,
};

/// Log energies in Q10 before switching windows, after switching windows
/// and after coarse quantization respectively.
pub struct Analysis<'a> {
    pub long: &'a [i16; 44],
    pub current: &'a [i16; 44],
    pub history: &'a [i16; 44],
    pub short: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Boosts {
    pub offsets: [i32; 22],
    /// Reserved before high-band propagation. Use for the trim budget.
    pub reserved: i32,
}

fn width(i: usize) -> i32 {
    i32::from(EDGES[i + 1] - EDGES[i]) * 16
}

impl Analysis<'_> {
    fn requests(&self, end: usize, bytes: i32) -> [i32; 22] {
        let mut requests = [0; 22];
        let mut long = self.long.map(i32::from);
        if self.short {
            for x in &mut long {
                *x = (*x + 1536) as i16 as i32;
            }
        }
        if bytes > 50 {
            let mut envelope = [0; 44];
            let mut rise = 0;
            for base in [0, 22] {
                let values = &long[base..base + end];
                let env = &mut envelope[base..base + end];
                env[0] = values[0];
                for i in 1..end {
                    if values[i] > values[i - 1] + 512 {
                        rise = i;
                    }
                    env[i] = values[i].min(env[i - 1] + 1536);
                }
                for i in (0..rise).rev() {
                    env[i] = env[i].min(env[i + 1] + 2048);
                }
                for (i, x) in env.iter_mut().enumerate() {
                    let floor = 6 * (i as i32 + 5).pow(2)
                        + 64 * (i32::from(LOG_WIDTH[i]) - MEANS[i])
                        - 6656;
                    *x = (*x).max(floor);
                }
            }
            let mut reserved = 0;
            for i in 0..end {
                let r = envelope[i + 22].max(envelope[i] - 4096);
                let l = envelope[i].max(r - 4096);
                let left = (i32::from(self.current[i]) - l).max(0);
                let right = (i32::from(self.current[i + 22]) - r).max(0);
                let energy = (left + right) >> if self.short { 1 } else { 2 };
                let emphasis = match i {
                    0..=7 => energy << 1,
                    8..=11 => energy,
                    _ => energy >> 1,
                };
                let emphasis = (emphasis as i16 as i32).min(4096);
                let w = width(i);
                let (count, quantum) = if w < 64 {
                    ((w * emphasis / 6) >> 10, 48)
                } else {
                    (emphasis >> 7, w)
                };
                let next = reserved + count * quantum;
                if next >> 6 > bytes >> 2 {
                    requests[i] = bytes * 16 - reserved;
                    return requests;
                }
                requests[i] = count;
                reserved = next;
            }
        }
        // A peak must be present on both channels.
        let fall = |i: usize, j: usize| (long[i] - long[j]).min(long[i + 22] - long[j + 22]);
        let peak = |i: usize, threshold: i32| long[i].min(long[i + 22]) - threshold;
        let scale = |x: i32| ((x >> 3) * 5243) >> 17;
        let level = peak(0, 6500);
        let gap = fall(0, 1);
        if level > 0 && gap > 0 {
            let extra = ((gap.max(1500) - 1500) >> 7) + scale(level);
            requests[0] = requests[0].max(extra.min(10));
        }
        let level = peak(1, 6100);
        let gap = fall(1, 2);
        if level > 0 && gap > 0 && fall(1, 0) > 0 {
            let extra = (gap - 1700) / 160 + scale(level);
            requests[1] = requests[1].max(extra.min(10));
        }
        requests
    }

    /// Emit unary boost flags, then extend strong high-band offsets for
    /// allocation. The copied offset does not incur a second signaling cost.
    pub fn encode(&self, writer: &mut Encoder<'_>, limits: &[i32]) -> Result<Boosts> {
        let end = limits.len();
        if !(3..=22).contains(&end) || writer.buf.len() > 4096 {
            return Err(Error::InvalidSymbol);
        }
        let bytes = writer.buf.len() as i32;
        let requests = self.requests(end, bytes);
        let mut out = Boosts::default();
        let mut logp = 6;
        for (i, &limit) in limits.iter().enumerate() {
            let mut cost = logp;
            let quantum = width(i).max(48);
            let mut count = 0;
            while (writer.tell_frac() as i32) + 8 * cost < bytes * 64 - out.reserved
                && out.offsets[i] < limit
            {
                let one = count < requests[i];
                writer.bit_logp(one, cost as u32)?;
                if !one {
                    break;
                }
                out.offsets[i] += quantum;
                out.reserved += quantum;
                count += 1;
                cost = 1;
            }
            if count > 0 {
                logp = (logp - 1).max(2);
            }
        }
        for i in 19..end {
            if out.offsets[i - 1] > 1000 && out.offsets[i] == 0 {
                if self.history[i] > 7000 || self.history[i] > (self.history[i - 1] >> 1) {
                    out.offsets[i] = out.offsets[i - 1];
                }
                break;
            }
        }
        Ok(out)
    }
}
