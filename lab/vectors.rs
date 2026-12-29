//! Signal fixtures with no dependency on either transform implementation.
pub const CASES: usize = 128;
pub fn signal(id: usize, n: usize) -> Vec<i32> {
    let mut state = (id + 1) as u32;
    (0..n)
        .map(|i| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            match id {
                0 => 0,
                1..=4 => {
                    if i == [0, 1, n / 2, n - 1][id - 1] {
                        1 << 23
                    } else {
                        0
                    }
                }
                5 => {
                    if i % 2 == 0 {
                        1 << 22
                    } else {
                        -(1 << 22)
                    }
                }
                6 => 1 << 24,
                _ => (state as i32) >> (3 + id % 15),
            }
        })
        .collect()
}

pub fn thresholds() -> impl Iterator<Item = (i32, i32, u32)> {
    [
        88000, 96000, 96001, 128000, 128001, 192000, 229000, 256000, 328000,
    ]
    .into_iter()
    .flat_map(|rate| {
        [i32::MIN, -65536, -1, 0, 1, 65536, 1234567, i32::MAX]
            .into_iter()
            .flat_map(move |reference| {
                [0x4000, 0xcccc, 0xe666]
                    .into_iter()
                    .flat_map(move |q: i64| {
                        let boundary = ((i64::from(reference) * q) >> 16) as i32;
                        (-1..=1).map(move |delta| (boundary + delta, reference, rate))
                    })
            })
    })
}

pub fn limiter_block(id: usize) -> [i32; 216] {
    let mut block = [0; 216];
    match id {
        0..=2 => block[..24 + id].fill(8388607),
        3 => block.fill(-8388608),
        4..=10 => (),
        _ => {
            for (x, v) in block.iter_mut().zip(signal(id, 216)) {
                *x = v.clamp(-8388608, 8388607);
            }
        }
    }
    block
}

pub const RATES: [u32; 7] = [88000, 96000, 128000, 192000, 229000, 256000, 328000];
pub fn pcm(id: usize) -> [i32; 1728] {
    let mut pcm = [0; 1728];
    for (i, (x, v)) in pcm.iter_mut().zip(signal(id, 1728)).enumerate() {
        *x = match id % 8 {
            0 => 0,
            1 => {
                if i % 4 < 2 {
                    8388607
                } else {
                    -8388608
                }
            }
            2 => ((i as i32 % 128) - 64) * 131071,
            3 => {
                if i % 64 < 2 {
                    8388607
                } else {
                    0
                }
            }
            _ => v.clamp(-8388608, 8388607),
        };
    }
    pcm
}

pub fn pitch(id: usize) -> [i16; 944] {
    let mut x = [0; 944];
    for (i, (a, v)) in x.iter_mut().zip(signal(id, 944)).enumerate() {
        *a = match id {
            0 => 0,
            1 => i16::MIN,
            2 => i16::MAX,
            3 => {
                if i == 943 {
                    1
                } else {
                    0
                }
            }
            4 => {
                if i % 2 == 0 {
                    i16::MAX
                } else {
                    i16::MIN
                }
            }
            _ => (v as i16) >> (id % 12),
        };
    }
    x
}

pub fn planes(id: usize) -> [[i32; 1888]; 2] {
    let mut planes = [[0; 1888]; 2];
    planes.as_flattened_mut().copy_from_slice(&signal(id, 3776));
    planes
}

pub const SEARCH_CASES: usize = 8192;
pub fn search_history(id: usize) -> [i16; 944] {
    let mut seed = (id as u32 + 1) * 3571;
    let period = 5 + id % 507 + id / 4056;
    core::array::from_fn(|i| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (seed as i32 >> 23) as i16;
        let phase = std::f64::consts::TAU * i as f64 / period as f64;
        let tone = (phase.sin() * 800.) as i16;
        match id % 8 {
            0 => noise,
            1 => tone,
            2 => tone + (noise >> 5),
            3 => {
                if i % period == 0 {
                    900
                } else {
                    0
                }
            }
            4 => {
                if i < 512 {
                    noise
                } else {
                    tone
                }
            }
            5 => {
                if i % period < period / 2 {
                    512
                } else {
                    -512
                }
            }
            6 => noise >> (id % 10),
            _ => {
                if i < period {
                    0
                } else {
                    tone + (noise >> 2)
                }
            }
        }
    })
}

pub fn previous(id: usize) -> (i32, i16) {
    if id.is_multiple_of(3) {
        (0, 0)
    } else {
        ((15 + id * 37 % 1008) as i32, (id * 91 % 22938) as i16)
    }
}
pub fn budget(id: usize) -> i32 {
    [24, 25, 34, 35, 224, 806][id % 6]
}

pub fn comb_case(id: usize) -> (i32, i32, i16, i16) {
    let p = 15 + (id * 31 % 1008) as i32;
    let q = 1022 - (id * 97 % 1008) as i32;
    let a = -3072 * ((id / 5 % 8 + 1) as i16);
    let b = -3072 * ((id / 7 % 8 + 1) as i16);
    match id % 5 {
        0 => (p, q, 0, 0),
        1 => (p, q, 0, b),
        2 => (p, q, a, 0),
        3 => (p, p, a, b),
        _ => (p, q, a, b),
    }
}

pub fn spread_input(id: usize) -> [[i16; 864]; 2] {
    let data = signal(id, 1728);
    std::array::from_fn(|ch| std::array::from_fn(|i| (data[ch * 864 + i] as i16) >> (id % 8)))
}
