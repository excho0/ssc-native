#![forbid(unsafe_code)]
mod entropy_check;
mod frontend_check;
mod partition_check;
mod pitch_check;
mod scenarios;
mod soak;
mod stereo;
mod transforms;
mod uhq_check;
mod vectors;
use ssc_native::*;
use std::{
    error::Error,
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
};
type Result<T> = std::result::Result<T, Box<dyn Error>>;
fn paths() -> Result<(PathBuf, PathBuf)> {
    let lib = std::env::var_os("SSCENC_BLOB_SO")
        .map(PathBuf::from)
        .unwrap_or(
            PathBuf::from(std::env::var_os("HOME").ok_or("missing HOME")?)
                .join(".local/share/openssc/libScalable_Encoder.so"),
        );
    if !lib.is_file() {
        return Err("Set SSCENC_BLOB_SO to the trusted Fold6 encoder".into());
    }
    let hash = Command::new("sha256sum").arg("--").arg(&lib).output()?;
    if !hash.status.success()
        || !hash
            .stdout
            .starts_with(b"90c4c1cbd59b0edb9df6d255acc1f752e542e0cb99d3de8e842afc7ca9914ce7 ")
    {
        return Err("Unrecognized encoder build. Review its ABI before testing.".into());
    }
    let dir = if let Some(p) = std::env::var_os("OPENSSC_DIR") {
        PathBuf::from(p)
    } else {
        std::fs::canonicalize("/run/current-system/sw/bin/pipewire")?
            .parent()
            .unwrap()
            .join("../libexec/sscenc")
    };
    Ok((lib, dir))
}
fn random(s: &mut u32) -> u32 {
    *s = s.wrapping_mul(1664525).wrapping_add(1013904223);
    *s
}
fn verify(probe: PathBuf) -> Result<()> {
    let (lib, dir) = paths()?;
    let mut cases = Vec::new();
    let mut rates = RATES.to_vec();
    rates.extend([0, 191999, 192001, 999999]);
    for rate in rates {
        for field in 0..=255u32 {
            for flags in 0..8 {
                for ext in 0..2 {
                    cases.push((
                        [0, rate, field, flags, ext, 0, 0, 0],
                        u32::from_le_bytes(frame_header(rate, field as u8, flags as u8, ext == 1)),
                    ));
                }
            }
        }
    }
    let mut seed = 1234;
    for _ in 0..16384 {
        let [a, b, c, d] = std::array::from_fn(|_| random(&mut seed));
        let mut h = a.to_le_bytes();
        patch_header(&mut h, b as u8, c as u8, d >> 31 != 0);
        cases.push(([1, a, b, c, d >> 31, 0, 0, 0], u32::from_le_bytes(h)));
        cases.push((
            [2, a, b, 0, 0, 0, 0, 0],
            mul_high(a as i32, b as i32) as u32,
        ));
        let prev = (b >> 30) as usize;
        let sample = (a % 701) as i16 - 350;
        let bands = [(-200, 17), (0, 10), (200, 30)];
        cases.push((
            [
                3,
                sample as u32,
                prev as u32,
                (-200i32) as u32,
                0,
                200,
                17,
                10,
            ],
            hysteresis(sample, &bands, prev).unwrap() as u32,
        ));
        let range = (b & 0x7fff_ffff) | 0x0080_0000;
        let n = 32 + a % 16384;
        cases.push(([4, n, range, 0, 0, 0, 0, 0], tell_frac(n, range).unwrap()));
    }
    for i in 0..65536u32 {
        let x = if i < 32 {
            1u32 << i
        } else {
            random(&mut seed) & 0x7fffffff
        };
        cases.push((
            [5, x.min(i32::MAX as u32), 0, 0, 0, 0, 0, 0],
            fixed::sqrt(x),
        ));
        let v = (x & 0x7fffffff).max(1);
        cases.push((
            [6, v, 0, 0, 0, 0, 0, 0],
            fixed::reciprocal(v as i32).unwrap() as u32,
        ));
        if i >= 16384 {
            cases.push((
                [7, i, 0, 0, 0, 0, 0, 0],
                fixed::rsqrt_norm(i as u16) as u16 as u32,
            ));
        }
    }
    let mut cmd = Command::new("qemu-aarch64");
    cmd.arg("-E")
        .arg(format!("LD_LIBRARY_PATH={}", dir.join("shims").display()))
        .arg(probe)
        .arg(lib);
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let mut input = child.stdin.take().unwrap();
    let data: Vec<u8> = cases
        .iter()
        .flat_map(|(v, _)| v.iter().flat_map(|w| w.to_le_bytes()))
        .collect();
    let writer = std::thread::spawn(move || input.write_all(&data));
    let result = child.wait_with_output()?;
    writer.join().unwrap()?;
    if !result.status.success() || result.stdout.len() != cases.len() * 4 {
        return Err("invalid probe result".into());
    }
    let mut counts = [0; 8];
    let mut errors = [0; 8];
    for ((args, expected), bytes) in cases.iter().zip(result.stdout.chunks_exact(4)) {
        let idx = args[0] as usize;
        counts[idx] += 1;
        let actual = u32::from_le_bytes(bytes.try_into()?);
        if actual != *expected {
            if errors[idx] == 0 {
                eprintln!("first difference {args:?}: ARM {actual:#x}, Rust {expected:#x}");
            }
            errors[idx] += 1;
        }
    }
    for (i, name) in [
        "frame_header",
        "patch_header",
        "mul_high",
        "hysteresis",
        "tell_frac",
        "sqrt",
        "reciprocal",
        "rsqrt_norm",
    ]
    .iter()
    .enumerate()
    {
        println!("{name}: {} cases, {} mismatches", counts[i], errors[i]);
    }
    if errors != [0; 8] {
        return Err("differential test failed".into());
    }
    Ok(())
}
fn sample(i: i32, j: i32, scenario: Option<usize>, seed: &mut u32) -> i32 {
    if let Some(kind) = scenario {
        stereo::sample(i, j, kind, seed)
    } else {
        match i / 16 {
            0 => 0,
            1 => {
                if j == 0 {
                    1 << 19
                } else {
                    0
                }
            }
            2 => (j % 72 - 36) * 9000i32,
            _ => (random(seed) >> 12) as i32 - 524288,
        }
    }
}
fn native_stream(rate: u32, scenario: Option<usize>) -> Result<Vec<Vec<u8>>> {
    let mut encoder = codec::Codec::default();
    let mut seed = 17;
    let mut packets = Vec::new();
    for i in 0..64 {
        let mut pcm = std::array::from_fn(|j| sample(i, j as i32, scenario, &mut seed));
        let mut packet = [0; 1024];
        let n = encoder
            .encode(&mut pcm, rate, &mut packet)
            .map_err(|e| format!("native {rate} {scenario:?} frame {i}: {e:?}"))?;
        packets.push(packet[..n].to_vec());
    }
    Ok(packets)
}
fn stream(
    dir: &std::path::Path,
    lib: &std::path::Path,
    rate: u32,
    probe: Option<&std::path::Path>,
    scenario: Option<usize>,
) -> Result<Vec<Vec<u8>>> {
    let mut cmd = Command::new("qemu-aarch64");
    cmd.arg("-E")
        .arg(format!("LD_LIBRARY_PATH={}", dir.join("shims").display()));
    if let Some(path) = probe {
        cmd.arg(path).arg(lib);
    } else {
        cmd.arg(dir.join("aarch64/ssc_blob_helper"))
            .arg(lib)
            .args(["48000", "2", "24"]);
    }
    let mut child = cmd
        .arg(rate.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let mut word = [0; 4];
    output.read_exact(&mut word)?;
    if word != [0; 4] {
        return Err("encoder did not initialize".into());
    }
    let mut packets = Vec::new();
    let mut seed = 17;

    for i in 0..64 {
        let mut pcm = Vec::with_capacity(6916);
        pcm.extend(864u32.to_le_bytes());
        for j in 0..1728 {
            let x = sample(i, j, scenario, &mut seed);
            pcm.extend(x.to_le_bytes());
        }
        input.write_all(&pcm)?;
        output.read_exact(&mut word)?;
        let size = i32::from_le_bytes(word);
        if !(4..=4096).contains(&size) {
            return Err(format!("bad frame size {size}").into());
        }
        let mut bytes = vec![0; size as usize];
        output.read_exact(&mut bytes)?;
        packets.push(bytes);
    }
    drop(input);
    if !child.wait()?.success() {
        return Err("encoder exited unsuccessfully".into());
    }
    Ok(packets)
}
fn frames(probe: PathBuf, hybrid: bool, extended: bool, native: bool) -> Result<()> {
    let (lib, dir) = paths()?;
    let probe = if hybrid {
        probe.with_file_name("ssc-hybrid")
    } else {
        probe
    };
    for (rate, len) in [
        (88000, 224),
        (96000, 244),
        (128000, 324),
        (192000, 484),
        (229000, 576),
        (256000, 630),
        (328000, 806),
    ] {
        for scenario in 0..if extended { stereo::SIGNALS.len() } else { 1 } {
            let kind = extended.then_some(scenario);
            let label = kind.map_or("base", |s| stereo::SIGNALS[s]);
            let reference = stream(&dir, &lib, rate, None, kind)?;
            let rust = if native {
                native_stream(rate, kind)?
            } else {
                stream(&dir, &lib, rate, Some(&probe), kind)?
            };
            let mut flags = std::collections::BTreeSet::new();
            for (i, (a, b)) in reference.iter().zip(&rust).enumerate() {
                if a != b {
                    let pos = a.iter().zip(b).position(|(x, y)| x != y);
                    return Err(format!(
                        "bridge mismatch at rate {rate} {label} frame {i} offset {pos:?}"
                    )
                    .into());
                }
                let prefix = frame_header(rate, i as u8, 1, false);
                // Bits 2-3 are updated after set_data_frame_header.
                flags.insert((a[2] >> 2) & 3);
                let base = [a[0], a[1], a[2] & !0x0c, a[3]];
                if a.len() != len || base != prefix {
                    return Err(format!(
                        "unexpected header or length at rate {rate} frame {i}: {:02x?}, {} bytes",
                        &a[..4],
                        a.len()
                    )
                    .into());
                }
            }
            let transitions: String = reference
                .iter()
                .map(|p| char::from(b'0' + ((p[2] >> 2) & 3)))
                .collect();
            println!(
                "{rate} {label} matched 64 frames, {len} bytes, flags {flags:?} {transitions}"
            );
        }
    }
    Ok(())
}
fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next();
    if mode.as_deref().and_then(|s| s.to_str()) == Some("uhq2") {
        return uhq_check::check();
    }
    if mode.as_deref().and_then(|s| s.to_str()) == Some("soak") {
        return soak::check();
    }
    if mode.as_deref().and_then(|s| s.to_str()) == Some("native") {
        frames(PathBuf::new(), false, false, true)?;
        return frames(PathBuf::new(), false, true, true);
    }
    let probe = args
        .next()
        .or_else(|| std::env::var_os("SSC_PROBE"))
        .map(PathBuf::from)
        .ok_or(
            "usage: ssc-lab verify|frames|entropy|hybrid|transform|frontend|pitch|partition|stress|native|soak|uhq2 PATH_TO_PROBE",
        )?;
    match mode.as_deref().and_then(|s| s.to_str()) {
        Some("partition")=>partition_check::check(probe),
        Some("pitch") => pitch_check::check(probe),
        Some("frontend") => frontend_check::check(probe),
        Some("transform") => transforms::check(probe),
        Some("entropy") => entropy_check::check(probe),
        Some("verify") => verify(probe),
        Some("frames") => frames(probe, false, false,false),
        Some("stress") => frames(probe, true, true,false),
        Some("hybrid") => frames(probe, true, false,false),
        _ => Err(
            "usage: ssc-lab verify|frames|entropy|hybrid|transform|frontend|pitch|partition|stress|native|soak|uhq2 PATH_TO_PROBE"
                .into(),
        ),
    }
}
