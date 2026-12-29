//! End-to-end timing over the same local pipe protocol. Only the reference
//! process uses the ARM library. Startup and generation are outside timings.
use super::{Command, Read, Result, Stdio, Write, paths, random, stereo};
use std::{
    process::{ChildStdin, ChildStdout},
    time::Instant,
};

fn packet(
    input: &mut ChildStdin,
    output: &mut ChildStdout,
    source: &[u8],
    dest: &mut [u8],
) -> Result<u128> {
    let mut header = [0; 4];
    let start = Instant::now();
    input.write_all(source)?;
    output.read_exact(&mut header)?;
    if u32::from_le_bytes(header) as usize != dest.len() {
        return Err("incorrect payload size".into());
    }
    output.read_exact(dest)?;
    Ok(start.elapsed().as_nanos())
}

fn stats(times: &mut [u128]) -> String {
    times.sort_unstable();
    let us = |p: usize| times[times.len() * p / 100] as f64 / 1000.;
    format!(
        "median {:.1} us p95 {:.1} us p99 {:.1} us",
        us(50),
        us(95),
        us(99)
    )
}
pub fn check() -> Result<()> {
    let (lib, dir) = paths()?;
    let helper = std::env::current_exe()?.with_file_name("ssc-native-helper");
    if !helper.is_file() {
        return Err("build both release binaries before running soak".into());
    }
    for rate in super::vectors::RATES {
        let mut reference = Command::new("qemu-aarch64");
        reference
            .arg("-E")
            .arg(format!("LD_LIBRARY_PATH={}", dir.join("shims").display()))
            .arg(dir.join("aarch64/ssc_blob_helper"))
            .arg(&lib);
        let mut native = Command::new(&helper);
        let open = |cmd: &mut Command| -> Result<_> {
            let mut child = cmd
                .args(["48000", "2", "24", &rate.to_string()])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            let input = child.stdin.take().unwrap();
            let mut output = child.stdout.take().unwrap();
            let mut ready = [0; 4];
            output.read_exact(&mut ready)?;
            if ready != [0; 4] {
                return Err("initialization failed".into());
            }
            Ok((child, input, output))
        };
        let (mut arm, mut ai, mut ao) = open(&mut reference)?;
        let (mut rust, mut ri, mut ro) = open(&mut native)?;
        let mut seed = rate;
        let mut pcm = Vec::with_capacity(6916);
        let mut a = vec![0; ssc_native::frame::payload_bytes(rate).unwrap() + 4];
        let mut b = a.clone();
        let mut arm_times = Vec::new();
        let mut rust_times = Vec::new();
        for i in 0..544 {
            pcm.clear();
            pcm.extend(864u32.to_le_bytes());
            for j in 0..1728 {
                let x = match (i / 16) % 10 {
                    0 if i >= 32 => 0,
                    1 if i >= 32 => {
                        if j % 181 == 0 {
                            8388607
                        } else {
                            0
                        }
                    }
                    2 => {
                        if (i + j / 2) % 2 == 0 {
                            -8388608
                        } else {
                            8388607
                        }
                    }
                    3 => stereo::sample(i % 64, j, 6, &mut seed),
                    4 => stereo::sample(i % 64, j, 1, &mut seed),
                    5 => stereo::sample(i % 64, j, 8, &mut seed),
                    _ => (random(&mut seed) as i32) >> (8 + i % 17),
                };
                pcm.extend(x.to_le_bytes());
            }
            let (ta, tb) = if i % 2 == 0 {
                (
                    packet(&mut ai, &mut ao, &pcm, &mut a)?,
                    packet(&mut ri, &mut ro, &pcm, &mut b)?,
                )
            } else {
                let tb = packet(&mut ri, &mut ro, &pcm, &mut b)?;
                (packet(&mut ai, &mut ao, &pcm, &mut a)?, tb)
            };
            if a != b {
                return Err(format!(
                    "rate {rate} frame {i} mismatch at {:?}",
                    a.iter().zip(&b).position(|(x, y)| x != y)
                )
                .into());
            }
            if i >= 32 {
                arm_times.push(ta);
                rust_times.push(tb);
            }
        }
        drop((ai, ri));
        let (a, b) = (arm.wait()?, rust.wait()?);
        if !a.success() || !b.success() {
            return Err("helper exited unsuccessfully".into());
        }
        println!(
            "{rate} matched 544 frames, 512 timed. Native {}, ARM/QEMU {}",
            stats(&mut rust_times),
            stats(&mut arm_times)
        );
    }
    Ok(())
}
