//! Integer approximations used in the encoder's fixed-point signal path.

fn q15(a: i32, b: i32) -> i32 {
    (a * b) >> 15
}

/// Q15 mantissa polynomial after normalization by an even power of two.
pub fn sqrt(x: u32) -> u32 {
    match x {
        0 => 0,
        0x40000000.. => 32767,
        _ => {
            let half = x.leading_zeros() / 2;
            let v = ((x << (half * 2)) >> 16) as i32 - 32768;
            let p = 1699 + q15(v, -664);
            let p = -3011 + q15(v, p);
            let p = 11561 + q15(v, p);
            let p = 23175 + q15(v, p);
            p as u32 >> (half - 1)
        }
    }
}
/// Reciprocal for a positive signed input. Two fixed-point refinement steps.
pub fn reciprocal(x: i32) -> Option<i32> {
    if x <= 0 {
        return None;
    }
    let zeros = x.leading_zeros();
    let m = (((x as u32) << zeros) >> 16) as i32 - 32768;
    // Retain the floor of the signed product in the initial estimate.
    let mut estimate = 30840 + ((-30840 * m) >> 16);
    let error = |y: i32| (y + q15(y, m) - 32768) as i16 as i32;
    estimate -= q15(estimate, error(estimate));
    estimate -= q15(estimate, error(estimate)) + 1;
    Some(if zeros >= 15 {
        estimate << (zeros - 15)
    } else {
        estimate >> (15 - zeros)
    })
}
/// Low signed half-word of the normalized inverse square root.
pub fn rsqrt_norm(x: u16) -> i16 {
    let m = x as i32 - 32768;
    let base = 23557 + q15(m, -13490 + q15(m, 6713));
    let sq = q15(base, base) as i16 as i32;
    let error = (2 * (sq + q15(sq, m)) - 32768) as i16 as i32;
    let refine = -16384 + ((24576 * error) >> 16);
    (base + q15(base, q15(refine, error))) as i16
}
/// Magnitude of a spectral band, including the nonzero floor for silence.
pub fn band_amplitude(band: &[i32]) -> i32 {
    let peak = band.iter().map(|x| x.wrapping_abs()).fold(0, i32::max);
    if peak == 0 {
        return 1;
    }
    let shift = peak.leading_zeros() as i32 - 21;
    let mut power = 0u32;
    for &x in band {
        let y = (if shift >= 0 { x << shift } else { x >> -shift }) as i16 as i32;
        power = power.wrapping_add((y * y) as u32);
    }
    let root = sqrt(power) as i32;
    (if shift >= 0 {
        root >> shift
    } else {
        root << -shift
    })
    .wrapping_add(1)
}

/// Normalize one band of fixed-point frequency coefficients using the
/// channel's measured amplitude. All results are signed 16-bit values.
pub fn normalize(input: &[i32], out: &mut [i16], amplitude: i32) -> Option<()> {
    if input.len() != out.len() || amplitude <= 0 {
        return None;
    }
    let zeros = amplitude.leading_zeros();
    let mantissa = (((amplitude as u32) << zeros) >> 18) as i32;
    let gain = reciprocal(mantissa << 3)? as i16 as i32;
    let shift = zeros as i32 - 17;
    for (&x, dest) in input.iter().zip(out) {
        let scaled = (if shift >= 0 { x << shift } else { x >> -shift }) as i16 as i32;
        *dest = q15(scaled, gain) as i16;
    }
    Some(())
}
