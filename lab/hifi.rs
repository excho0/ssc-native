//! The rates follow the Fold6 SSC HiFi table. Queue thresholds are Linux
//! policy, not measurements from the phone. Each observation spans 18 ms.
#[derive(Default)]
pub struct HiFi {
    level: usize,
    congested: u8,
    clear: u8,
}

impl HiFi {
    pub fn observe(&mut self, queued_bytes: u32) -> u32 {
        const RATES: [u32; 3] = [192000, 128000, 88000];
        // Avoid reacting to ordinary one-packet bursts or a missing sample.
        if queued_bytes >= 4 * 496 && queued_bytes != u32::MAX {
            self.clear = 0;
            self.congested += 1;
            if self.congested >= 6 {
                self.level = (self.level + 1).min(2);
                self.congested = 0;
            }
        } else if queued_bytes <= 496 {
            self.congested = 0;
            self.clear += 1;
            if self.clear >= 56 {
                self.level = self.level.saturating_sub(1);
                self.clear = 0;
            }
        } else {
            self.clear = 0;
            self.congested = 0;
        }
        RATES[self.level]
    }
}
