//! Standard stereo 48 kHz high-frequency extension for the 864-sample mode.
use super::{fixed::band_amplitude, frame_header};

pub const CHANNEL: usize = 864;
pub const HIGH_START: usize = 672;
pub const HIGH_END: usize = 816;
const WIDTH: usize = 36;
pub type Bands = [[i32; 4]; 2];

/// Measure four subdivisions of the last band on both channels, prior
/// to the in-place normalization step. Input is planar, not interleaved.
pub fn upper_bands(spectrum: &[i32]) -> Option<Bands> {
    if spectrum.len() != 2 * CHANNEL {
        return None;
    }
    Some(core::array::from_fn(|ch| {
        core::array::from_fn(|b| {
            let start = ch * CHANNEL + HIGH_START + b * WIDTH;
            band_amplitude(&spectrum[start..start + WIDTH])
        })
    }))
}

/// The lowest group is implicit. The remaining groups are checked from
/// highest frequency to lowest. The threshold comparison is strict.
pub fn extension(bands: &Bands) -> u8 {
    (1..4)
        .rev()
        .find(|&i| bands[0][i].wrapping_add(bands[1][i]) > 30001)
        .unwrap_or(0) as u8
}

pub fn stereo_header(rate: u32, sequence: u8, bands: &Bands) -> Option<[u8; 4]> {
    let flag = match rate {
        88000 | 96000 | 128000 | 192000 | 229000 => extension(bands),
        256000 | 328000 => 0,
        _ => return None,
    };
    let mut prefix = frame_header(rate, sequence, 1, false);
    prefix[2] |= flag << 2;
    Some(prefix)
}
