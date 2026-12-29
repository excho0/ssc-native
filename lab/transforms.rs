use super::{Result, paths, vectors};
use ssc_native::transform;
use std::{path::PathBuf, process::Command};
pub fn check(probe: PathBuf) -> Result<()> {
    let (lib, dir) = paths()?;
    let output = Command::new("qemu-aarch64")
        .arg("-E")
        .arg(format!("LD_LIBRARY_PATH={}", dir.join("shims").display()))
        .arg(probe)
        .arg(lib)
        .arg("transform")
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    let mut words = output
        .stdout
        .chunks_exact(4)
        .map(|b| i32::from_le_bytes(b.try_into().unwrap()));
    let mut errors = 0;
    for n in [108, 864] {
        for mode in ["fft", "mdct", "haar"] {
            let mut mismatches = 0;
            for id in 0..vectors::CASES {
                let input = vectors::signal(id, n + 108);
                let mut values = vec![0; n];
                match mode {
                    "fft" => {
                        let mut pairs = vec![[0; 2]; n / 2];
                        transform::fft(input[..n].as_chunks::<2>().0, &mut pairs).unwrap();
                        values.copy_from_slice(pairs.as_flattened());
                    }
                    "mdct" => transform::mdct(&input, &mut values, 1).unwrap(),
                    _ => {
                        let mut data = input[..n].iter().map(|&x| x as i16).collect::<Vec<_>>();
                        transform::haar(&mut data, if n == 108 { 1 } else { 8 }).unwrap();
                        for (v, x) in values.iter_mut().zip(data) {
                            *v = i32::from(x);
                        }
                    }
                }
                for (i, x) in values.into_iter().enumerate() {
                    let y = words.next().ok_or("truncated transform result")?;
                    if x != y {
                        if mismatches < 3 {
                            eprintln!("{mode}/{n} case {id} index {i} Rust {x} ARM {y}");
                        }
                        mismatches += 1;
                    }
                }
            }
            println!(
                "{mode}/{n}: {mismatches} differences in {} values",
                n * vectors::CASES
            );
            errors += mismatches;
        }
    }
    for rate in vectors::RATES {
        let mut mismatches = 0;
        for id in 0..vectors::CASES {
            let mut data = vectors::signal(id, 1728);
            for channel in data.as_chunks_mut::<864>().0 {
                ssc_native::spectral::headroom(channel, rate).unwrap();
            }
            for (i, x) in data.into_iter().enumerate() {
                let y = words.next().ok_or("truncated headroom result")?;
                if x != y {
                    if mismatches < 3 {
                        eprintln!("headroom/{rate} case {id} index {i} Rust {x} ARM {y}");
                    }
                    mismatches += 1;
                }
            }
        }
        println!(
            "headroom/{rate}: {mismatches} differences in {} values",
            1728 * vectors::CASES
        );
        errors += mismatches;
    }
    let mut stats = ssc_native::spectral::SpreadState::default();
    let mut previous = 2;
    for id in 0..vectors::CASES {
        let input = vectors::spread_input(id);
        for end in 8..=22 {
            previous = stats.decide(&input, end, previous, id % 2 != 0).unwrap();
            for x in [previous, stats.average, stats.high_average, stats.tap] {
                let y = words.next().ok_or("truncated spread result")?;
                if x != y {
                    return Err(format!("spread case {id} end {end} Rust {x} ARM {y}").into());
                }
            }
        }
    }
    println!(
        "Matched {} spread decisions and state updates",
        vectors::CASES * 15
    );
    if errors != 0 || words.next().is_some() || !output.stdout.len().is_multiple_of(4) {
        return Err("transform mismatch".into());
    }
    Ok(())
}
