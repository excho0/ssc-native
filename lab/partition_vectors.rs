//! Shared deterministic partition vectors. The host compares the native
//! encoder against unmodified ARM routines in the isolated probe.
pub const CASES: usize = 256;
pub fn cases(
    edges: &[i16; 23],
    mut run: impl FnMut(usize, usize, usize, i32, i32, Option<i32>, &mut [i16]),
) {
    let mut seed = 12345u32;
    for band in 0..22 {
        let n = (edges[band + 1] - edges[band]) as usize * 8;
        for id in 0..CASES {
            let bits = match id % 16 {
                0 => 0,
                1 => 16,
                2 => 55,
                3 => 128,
                4 => 200,
                5 => 256,
                6 => 268,
                7 => 301,
                _ => (seed % ((n * 60) as u32)) as i32,
            };
            let remaining = match id % 16 {
                0 => -1,
                1 if id % 32 == 1 => -8,
                _ if id % 7 == 0 => bits / 3,
                _ => bits + 16,
            };
            let blocks = 1 << ((id / 4) % 4);
            let mut samples = [0i16; 144];
            for (i, x) in samples[..n].iter_mut().enumerate() {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                *x = match id % 13 {
                    0 => 0,
                    1 if i < n / 2 => 0,
                    2 if i >= n / 2 => 0,
                    _ => (seed as i32 >> 20) as i16,
                };
            }
            let mut original = samples;
            run(
                band,
                (id / 16) % 4,
                blocks,
                bits,
                remaining,
                None,
                &mut samples[..n],
            );
            let (blocks, tf) = if id % 2 == 0 {
                (1, -((id / 2 % 4) as i32))
            } else {
                (8, (id / 2 % 5) as i32 - 1)
            };
            run(
                band,
                (id / 16) % 4,
                blocks,
                bits,
                remaining,
                Some(tf),
                &mut original[..n],
            );
        }
    }
}
