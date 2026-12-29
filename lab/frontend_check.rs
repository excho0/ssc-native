use super::{Result, paths, vectors};
use ssc_native::frontend;
use std::{path::PathBuf, process::Command};
pub fn check(probe: PathBuf) -> Result<()> {
    let (lib, dir) = paths()?;
    let output = Command::new("qemu-aarch64")
        .arg("-E")
        .arg(format!("LD_LIBRARY_PATH={}", dir.join("shims").display()))
        .arg(probe)
        .arg(lib)
        .arg("frontend")
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    let mut data = &output.stdout[..];
    use std::io::Read;
    let mut check = |bytes: &[u8], id: usize, field: &str, index: usize| -> Result<()> {
        let mut actual = [0; 8];
        data.read_exact(&mut actual[..bytes.len()])?;
        if &actual[..bytes.len()] != bytes {
            return Err(format!(
                "case {id} {field}[{index}] reference {:?}, native {bytes:?}",
                &actual[..bytes.len()]
            )
            .into());
        }
        Ok(())
    };
    for rate in [96000, 192000] {
        let mut state = [0; 10];
        for id in 0..vectors::CASES {
            let input = vectors::signal(id, 1728);
            let mut dst = [0; 1728];
            frontend::biquad(&input, &mut dst, &frontend::taps(rate), &mut state).unwrap();
            for (i, v) in dst.iter().enumerate() {
                check(&v.to_le_bytes(), id, "filter", i)?;
            }
            for (i, buf) in [input.as_slice(), dst.as_slice()].into_iter().enumerate() {
                check(&frontend::power(buf).unwrap().to_le_bytes(), id, "power", i)?;
            }
            for (i, v) in state.iter().enumerate() {
                check(&v.to_le_bytes(), id, "state", i)?;
            }
        }
    }
    for (id, (f, r, b)) in vectors::thresholds().enumerate() {
        check(&frontend::limit_gain(f, r, b).to_le_bytes(), id, "gain", 0)?;
    }
    let mut limiter = frontend::Limiter::default();
    for id in 0..vectors::CASES {
        let mut block = vectors::limiter_block(id);
        limiter.apply(&mut block, 30400 << 8).unwrap();
        for (i, x) in block.into_iter().chain(limiter.history()).enumerate() {
            check(&x.to_le_bytes(), id, "limiter", i)?;
        }
    }
    for rate in vectors::RATES {
        let mut frontend = ssc_native::analysis::Analysis::default();
        for id in 0..vectors::CASES {
            let mut pcm = vectors::pcm(id);
            let frame = frontend.process(&mut pcm, rate).unwrap();
            check(
                &frame.ceiling.to_le_bytes(),
                id,
                "ceiling at rate",
                rate as usize,
            )?;
            check(
                &frame.pitch.period.to_le_bytes(),
                id,
                "period",
                rate as usize,
            )?;
            check(
                &i32::from(frame.pitch.gain).to_le_bytes(),
                id,
                "gain",
                rate as usize,
            )?;
            for (i, v) in frame.windows.iter().flat_map(|w| &w[864..]).enumerate() {
                check(&v.to_le_bytes(), id, "overlap", i)?;
            }
            for (i, v) in pcm.into_iter().enumerate() {
                check(&v.to_le_bytes(), id, "limited PCM", i)?;
            }
        }
    }
    println!(
        "Matched {} limiter blocks and {} processed stereo frames",
        vectors::CASES,
        vectors::CASES * vectors::RATES.len()
    );
    if !data.is_empty() {
        return Err("unexpected frontend output".into());
    }
    println!(
        "Matched {} stereo blocks and filter states, {} gain cases",
        2 * vectors::CASES,
        vectors::thresholds().count()
    );
    Ok(())
}
