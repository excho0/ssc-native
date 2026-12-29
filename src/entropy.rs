//! SSC range writer. Arithmetic symbols grow from the front, bypass bits
//! from the end. Discard the writer on an error.
const TOP: u32 = 1 << 23;
const BOTTOM: u32 = TOP >> 8;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Error {
    InvalidSymbol,
    NoSpace,
    UnreservedPrefix,
}
pub type Result<T> = core::result::Result<T, Error>;

pub struct Encoder<'a> {
    pub(crate) buf: &'a mut [u8],
    pub(crate) head: usize,
    pub(crate) tail: usize,
    pub(crate) low: u32,
    pub(crate) range: u32,
    pub(crate) total: u32,
    pub(crate) pending: Option<u8>,
    pub(crate) deferred: usize,
    pub(crate) window: u32,
    pub(crate) used: u32,
}
impl<'a> Encoder<'a> {
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self {
            buf,
            head: 0,
            tail: 0,
            low: 0,
            range: TOP,
            total: 25,
            pending: None,
            deferred: 0,
            window: 0,
            used: 0,
        }
    }
    pub fn tell_frac(&self) -> u32 {
        super::tell_frac(self.total, self.range).expect("normalized range")
    }
    pub fn tell(&self) -> u32 {
        self.total.wrapping_sub(self.range.ilog2() + 1)
    }
    fn push(&mut self, b: u8) -> Result<()> {
        if self.head + self.tail >= self.buf.len() {
            return Err(Error::NoSpace);
        }
        self.buf[self.head] = b;
        self.head += 1;
        Ok(())
    }
    fn flush_byte(&mut self) -> Result<()> {
        if self.head + self.tail >= self.buf.len() {
            return Err(Error::NoSpace);
        }
        self.tail += 1;
        self.buf[self.buf.len() - self.tail] = self.window as u8;
        self.window >>= 8;
        self.used -= 8;
        Ok(())
    }
    // A run of 0xff bytes has no known value until the next carry.
    fn carry(&mut self, unit: u32) -> Result<()> {
        if unit == 255 {
            self.deferred += 1;
            return Ok(());
        }
        let extra = (unit >> 8) as u8;
        if let Some(prev) = self.pending {
            self.push(prev.wrapping_add(extra))?;
        }
        while self.deferred > 0 {
            self.push(extra.wrapping_sub(1))?;
            self.deferred -= 1;
        }
        self.pending = Some(unit as u8);
        Ok(())
    }
    pub fn interval(&mut self, lo: u32, hi: u32, total: u32) -> Result<()> {
        if lo >= hi || hi > total || total > self.range {
            return Err(Error::InvalidSymbol);
        }
        let step = self.range / total;
        let upper = self.range - step * (total - hi);
        let lower = if lo == 0 {
            0
        } else {
            self.range - step * (total - lo)
        };
        self.low += lower;
        self.range = upper - lower;
        while self.range <= BOTTOM {
            self.carry(self.low >> 15)?;
            self.low = (self.low & 0x7fff) << 8;
            self.range <<= 8;
            self.total = self.total.wrapping_add(8);
        }
        Ok(())
    }
    pub fn binary(&mut self, lo: u32, hi: u32, bits: u32) -> Result<()> {
        self.interval(lo, hi, 1u32.checked_shl(bits).ok_or(Error::InvalidSymbol)?)
    }
    pub fn bit_logp(&mut self, one: bool, logp: u32) -> Result<()> {
        if !(1..=15).contains(&logp) {
            return Err(Error::InvalidSymbol);
        }
        let n = 1 << logp;
        if one {
            self.interval(n - 1, n, n)
        } else {
            self.interval(0, n - 1, n)
        }
    }
    pub fn icdf(&mut self, index: usize, table: &[u8], bits: u32) -> Result<()> {
        if index >= table.len() || !(1..=8).contains(&bits) {
            return Err(Error::InvalidSymbol);
        }
        let n = 1u32 << bits;
        let prev = if index == 0 {
            n
        } else {
            table[index - 1] as u32
        };
        let curr = table[index] as u32;
        if prev > n || curr >= prev {
            return Err(Error::InvalidSymbol);
        }
        self.interval(n - prev, n - curr, n)
    }
    pub fn raw(&mut self, value: u32, bits: u32) -> Result<()> {
        if bits > 25 || value >> bits != 0 {
            return Err(Error::InvalidSymbol);
        }
        if bits == 0 {
            return Ok(());
        }
        if self.used + bits > 32 {
            while self.used >= 8 {
                self.flush_byte()?;
            }
        }
        self.window |= value << self.used;
        self.used += bits;
        self.total = self.total.wrapping_add(bits);
        Ok(())
    }
    pub fn uint(&mut self, x: u32, count: u32) -> Result<()> {
        if count < 2 || x >= count {
            return Err(Error::InvalidSymbol);
        }
        let split = (32 - (count - 1).leading_zeros()).saturating_sub(8);
        let hi = x >> split;
        self.interval(hi, hi + 1, ((count - 1) >> split) + 1)?;
        self.raw(x & ((1 << split) - 1), split)
    }
    /// Encode a two-sided geometrically decaying distribution. Return the
    /// signed value that the decoder can represent after tail saturation.
    pub fn laplace(&mut self, x: i32, zero: u32, decay: u32) -> Result<i32> {
        if !(1..=32736).contains(&zero) || decay > 11456 {
            return Err(Error::InvalidSymbol);
        }
        if x == 0 {
            self.binary(0, zero, 15)?;
            return Ok(0);
        }
        let mut start = zero;
        let mut mass = ((32736 - zero) * (16384 - decay)) >> 15;
        let mut mag = 1;
        while mag < x.unsigned_abs() && mass != 0 {
            start += 2 * (mass + 1);
            mass = (mass * decay) >> 14;
            mag += 1;
        }
        if mass == 0 {
            let room = (32768 + u32::from(x < 0))
                .checked_sub(start)
                .ok_or(Error::InvalidSymbol)?
                / 2;
            if room == 0 {
                return Err(Error::InvalidSymbol);
            }
            let extra = (x.unsigned_abs() - mag).min(room - 1);
            mag += extra;
            start += extra * 2;
        }
        if x > 0 {
            start += mass + 1;
        }
        self.binary(start, start + mass + 1, 15)?;
        Ok(if x < 0 { -(mag as i32) } else { mag as i32 })
    }
    /// Replace an initial prefix that the caller reserved using equiprobable bits.
    pub fn patch(&mut self, value: u8, bits: u32) -> Result<()> {
        if !(1..=8).contains(&bits) || (value as u32) >> bits != 0 {
            return Err(Error::InvalidSymbol);
        }
        let mask = u8::MAX << (8 - bits);
        let v = value << (8 - bits);
        if self.head != 0 {
            self.buf[0] = (self.buf[0] & !mask) | v
        } else if let Some(prev) = self.pending {
            self.pending = Some((prev & !mask) | v)
        } else if self.range <= TOP >> bits {
            self.low = (self.low & !((mask as u32) << 15)) | ((v as u32) << 15)
        } else {
            return Err(Error::UnreservedPrefix);
        }
        Ok(())
    }
    pub fn shrink(&mut self, size: usize) -> Result<()> {
        let old = self.buf.len();
        if size > old || size < self.head + self.tail {
            return Err(Error::NoSpace);
        }
        self.buf.copy_within(old - self.tail.., size - self.tail);
        self.buf = &mut core::mem::take(&mut self.buf)[..size];
        Ok(())
    }
    pub fn finish(mut self) -> Result<&'a [u8]> {
        // Select the shortest aligned binary interval inside the final range.
        let mut bits = self.range.leading_zeros() - 8;
        let mut mask = (TOP - 1) >> bits;
        let mut end = (self.low + mask) & !mask;
        if (end | mask) >= self.low + self.range {
            bits += 1;
            mask >>= 1;
            end = (self.low + mask) & !mask;
        }
        let spare = (8 - bits % 8) % 8;
        for _ in 0..bits.div_ceil(8) {
            self.carry(end >> 15)?;
            end = (end & 0x7fff) << 8;
        }
        if self.pending.is_some() || self.deferred != 0 {
            self.carry(0)?;
        }
        while self.used >= 8 {
            self.flush_byte()?;
        }
        let stop = self.buf.len() - self.tail;
        self.buf[self.head..stop].fill(0);
        if self.used > 0 {
            if stop == 0 || (stop == self.head && self.used > spare) {
                return Err(Error::NoSpace);
            }
            self.buf[stop - 1] |= self.window as u8;
        }
        Ok(self.buf)
    }
}

impl Encoder<'_> {
    /// Duplicate the state for a trial coding pass without touching the live stream.
    pub(crate) fn trial<'b>(&self, storage: &'b mut [u8]) -> Result<Encoder<'b>> {
        let buf = storage.get_mut(..self.buf.len()).ok_or(Error::NoSpace)?;
        buf.copy_from_slice(self.buf);
        Ok(Encoder {
            buf,
            head: self.head,
            tail: self.tail,
            low: self.low,
            range: self.range,
            total: self.total,
            pending: self.pending,
            deferred: self.deferred,
            window: self.window,
            used: self.used,
        })
    }
}
