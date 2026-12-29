#![forbid(unsafe_code)]
#![no_std]
//! Native SSC stereo encoder. No hardware access, heap allocations or foreign calls.

/// Tentative labels for the rate values recognized by the Fold6 header writer.
/// This is not a guarantee that a device supports these profiles.
pub const RATES: [u32; 14] = [
    88_000, 96_000, 128_000, 152_000, 192_000, 229_000, 250_000, 256_000, 291_000, 308_000,
    328_000, 442_000, 584_000, 886_000,
];

/// The binary falls back to 0xf3 for an unrecognized parameter.
pub const fn rate_tag(rate: u32) -> u8 {
    match rate {
        88000 => 0xf0,
        96000 => 0xf1,
        128000 => 0xf2,
        152000 => 0xe6,
        229000 => 0xf4,
        250000 => 0xe5,
        256000 => 0xf6,
        291000 => 0xe0,
        308000 => 0xe1,
        328000 => 0xf5,
        442000 => 0xe2,
        584000 => 0xe3,
        886000 => 0xe4,
        _ => 0xf3,
    }
}

/// Names describe the observed bit layout. The meaning of the flags is unknown.
pub const fn frame_header(rate: u32, field: u8, flags: u8, extended: bool) -> [u8; 4] {
    [
        0xff,
        if extended { 0xe0 | (field >> 4) } else { 0xee },
        (field << 4) | (flags & 3),
        rate_tag(rate),
    ]
}

/// Update an existing four-byte prefix without disturbing the other fields.
pub fn patch_header(header: &mut [u8; 4], tag: u8, field: u8, extended: bool) {
    header[3] = tag;
    if extended {
        header[1] = 0xe0 | (field >> 4);
    }
}

/// Signed high half of a widening multiply, interpreted as a signed word.
pub const fn mul_high(a: i32, b: i32) -> i32 {
    ((a as i64 * b as i64) >> 32) as i32
}

/// Return the bin above all thresholds <= sample, with a dead band around
/// the previous bin. The caller supplies sorted (threshold, margin) pairs.
pub fn hysteresis(sample: i16, bands: &[(i16, u16)], previous: usize) -> Option<usize> {
    if previous > bands.len() {
        return None;
    }
    let next = bands.partition_point(|&(limit, _)| limit <= sample);
    let keep = if next > previous {
        let (limit, m) = bands[previous];
        i32::from(sample) < i32::from(limit) + i32::from(m)
    } else if next < previous {
        let (limit, m) = bands[previous - 1];
        i32::from(sample) > i32::from(limit) - i32::from(m)
    } else {
        true
    };
    Some(if keep { previous } else { next })
}

/// Fractional entropy cost in eighths of a bit. The range must have at least
/// 16 significant bits. Arithmetic on the running total is modulo 2^32.
pub fn tell_frac(total_bits: u32, range: u32) -> Option<u32> {
    let bits = u32::BITS - range.leading_zeros();
    let mut r = range >> bits.checked_sub(16)?;
    let mut log = bits;
    for _ in 0..3 {
        let square = r * r;
        let carry = square >> 31;
        r = square >> (15 + carry);
        log = log * 2 + carry;
    }
    Some((total_bits << 3).wrapping_sub(log))
}

pub mod allocation;
pub mod analysis;
pub mod boosts;
pub mod codec;
pub mod energy;
pub mod entropy;
pub mod fixed;
pub mod frame;
pub mod frontend;
pub mod header;
pub mod history;
pub mod mode;
pub mod partition;
pub mod pitch;
pub mod pulses;
pub mod shapes;
pub mod spectral;
pub mod time_frequency;
pub mod transform;

pub mod uhq2;
