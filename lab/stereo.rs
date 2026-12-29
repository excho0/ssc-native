//! Synthetic stereo, using identical inputs for both bridges. Each 64-frame
//! group starts with fresh encoder state, each level lasts eight frames.
pub const SIGNALS: [&str; 11] = [
    "mono",
    "opposite",
    "left",
    "quarter-turn",
    "noise",
    "transient",
    "chirp",
    "high",
    "band-sweep",
    "level-up",
    "level-reset",
];
pub fn sample(frame: i32, j: i32, scenario: usize, seed: &mut u32) -> i32 {
    let right = j % 2 != 0;
    let t = frame * 864 + j / 2;
    let level = 1i32 << [6, 10, 14, 17, 19, 21, 22, 23][frame as usize / 8];
    let phase = std::f64::consts::TAU * t as f64 / 48.;
    let v = match scenario {
        0 => phase.sin(),
        1 => {
            if right {
                -phase.sin()
            } else {
                phase.sin()
            }
        }
        2 => {
            if right {
                0.
            } else {
                phase.sin()
            }
        }
        3 => {
            if right {
                phase.cos()
            } else {
                phase.sin()
            }
        }
        4 => super::random(seed) as i32 as f64 / 2147483648.,
        5 => {
            if t % 997 == 0 || (right && t % 251 == 0) {
                1.
            } else {
                0.
            }
        }
        6 => (phase * (0.02 + t as f64 / 6500.) * (if right { 1.1 } else { 1. })).sin(),
        7 => {
            if (t + right as i32) % 2 == 0 {
                1.
            } else {
                -1.
            }
        }
        8 => {
            let hz = [
                18200., 19100., 20100., 21100., 22100., 21700., 20700., 19700.,
            ][frame as usize / 8];
            (phase * hz / 1000.).sin()
        }
        9 | 10 => {
            // Identical post-transition PCM, different preceding level.
            let a = if frame < 32 {
                if scenario == 9 { 0. } else { 0.98 }
            } else {
                0.05
            };
            return ((phase * 21.25).sin() * a * 8388607.).round() as i32;
        }
        _ => unreachable!(),
    };
    ((v * level as f64).round() as i32).clamp(-8388608, 8388607)
}
