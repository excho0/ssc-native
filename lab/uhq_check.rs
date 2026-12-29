//! Compare continuous native UHQ2 output against a local ARM64 reference.
use super::{Command, Read, Result, Stdio, Write, paths, random, sample, stereo};
use ssc_native::uhq2::*;
pub fn check() -> Result<()> {
    for (rate, size) in [(584000, 660), (291000, 330), (152000, 174)] {
        check_rate(rate, size)?;
    }
    Ok(())
}
fn check_rate(rate: u32, size: usize) -> Result<()> {
    println!("UHQ2 at {rate} bps");
    let (lib, dir) = paths()?;
    let mut mismatches = 0;
    let mut total = 0;
    let mut headers = std::collections::BTreeSet::new();
    let extra = [
        "baseline",
        "continuous",
        "sweep-96k",
        "correlated",
        "rails",
        "square",
        "quiet",
        "level-steps",
        "low-tones",
        "upper-bands",
    ];
    for (scenario, name) in stereo::SIGNALS.iter().chain(extra.iter()).enumerate() {
        let mut child = Command::new("qemu-aarch64")
            .arg("-E")
            .arg(format!("LD_LIBRARY_PATH={}", dir.join("shims").display()))
            .arg(dir.join("aarch64/ssc_blob_helper"))
            .arg(&lib)
            .args(["96000", "2", "24", &rate.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut tx = child.stdin.take().unwrap();
        let mut rx = child.stdout.take().unwrap();
        let mut word = [0; 4];
        rx.read_exact(&mut word)?;
        if word != [0; 4] {
            return Err("initialization failed".into());
        }
        let mut enc = Encoder::default();
        let mut seed = 17;
        let mut failed = 0;
        let count = match scenario {
            0..=11 => 64,
            12 => 1024,
            _ => 512,
        };
        for i in 0..count {
            let mut pcm = std::array::from_fn(|j| {
                let t = (i as usize * PAIRS + j / 2) as f64;
                let tone = |hz: f64, level: f64| {
                    (level * (std::f64::consts::TAU * t * hz / SAMPLE_RATE as f64).sin()).round()
                        as i32
                };
                match scenario {
                    20 => return tone(16_500. + 1000. * ((i / 16) % 32) as f64, 7000.),
                    13 => {
                        return tone(
                            (i % 256 + 1) as f64 * SAMPLE_RATE as f64 / 514.,
                            if j % 2 == 0 { 8388607. } else { 4052609. },
                        );
                    }
                    14 => {
                        if j % 2 == 0 {
                            random(&mut seed);
                        }
                        let v = (seed as i32) >> 8;
                        return if i % 2 == 0 && j % 2 != 0 { !v } else { v };
                    }
                    15 => {
                        return if random(&mut seed) >> 31 == 0 {
                            -8388608
                        } else {
                            8388607
                        };
                    }
                    16 => {
                        return if (t as usize / 47).is_multiple_of(2) {
                            -8388608
                        } else {
                            8388607
                        };
                    }
                    17 => return (random(&mut seed) as i32) >> if j % 2 == 0 { 31 } else { 24 },
                    18 => return (random(&mut seed) as i32) >> (31 - i % 23),
                    19 => {
                        return tone(
                            [20., 40., 80., 160., 220., 880., 2000., 12000.][(i as usize / 16) % 8],
                            if j % 2 == 0 { 8358607. } else { 8052609. },
                        );
                    }
                    _ => (),
                }
                if scenario == 12 {
                    match (i / 32) % 8 {
                        0 => 0,
                        1 => {
                            if j % 77 == 0 {
                                8388607
                            } else {
                                0
                            }
                        }
                        2 => (random(&mut seed) as i32) >> 8,
                        3 => (random(&mut seed) as i32) >> 21,
                        x => stereo::sample(
                            i % 64,
                            j as i32,
                            [0, 6, 7, 8][x as usize - 4],
                            &mut seed,
                        ),
                    }
                } else {
                    sample(i, j as i32, (scenario < 11).then_some(scenario), &mut seed)
                }
            });
            let mut data = Vec::with_capacity(6916);
            data.extend((PAIRS as u32).to_le_bytes());
            for v in pcm {
                data.extend(v.to_le_bytes());
            }
            tx.write_all(&data)?;
            rx.read_exact(&mut word)?;
            if u32::from_le_bytes(word) as usize != size {
                return Err("bad frame size".into());
            }
            let mut expected = [0; PACKET_BYTES];
            let mut actual = [0; PACKET_BYTES];
            rx.read_exact(&mut expected[..size])?;
            let written = enc
                .encode_at(&mut pcm, rate, &mut actual)
                .map_err(|e| format!("{name} frame {i}: {e:?}"))?;
            assert_eq!(written, size);
            headers.insert((expected[2] >> 2 & 3, expected[3] >> 5));
            if let Some(pos) = expected.iter().zip(actual).position(|(a, b)| *a != b) {
                if failed == 0 {
                    eprintln!(
                        "{name} frame {i} byte {pos}, ARM {:02x?} Rust {:02x?}",
                        &expected[..10],
                        &actual[..10]
                    );
                }
                failed += 1;
            }
        }
        drop(tx);
        if !child.wait()?.success() {
            return Err("reference failed".into());
        }
        println!("{name} matched {}/{}", count - failed, count);
        mismatches += failed;
        total += count;
    }
    println!(
        "{} packets, {} differences, {} header combinations",
        total,
        mismatches,
        headers.len()
    );
    if mismatches != 0 {
        return Err("UHQ2 mismatch".into());
    }
    Ok(())
}
