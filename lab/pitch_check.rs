use super::{Result, paths, vectors};
use ssc_native::pitch;
use std::{path::PathBuf, process::Command};
pub fn check(probe: PathBuf) -> Result<()> {
    let (lib, dir) = paths()?;
    let output = Command::new("qemu-aarch64")
        .arg("-E")
        .arg(format!("LD_LIBRARY_PATH={}", dir.join("shims").display()))
        .arg(probe)
        .arg(lib)
        .arg("pitch")
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    let mut data = output.stdout.chunks_exact(4);
    for id in 0..vectors::CASES {
        let x = vectors::pitch(id);
        let y = vectors::pitch((id + 13) % vectors::CASES);
        let (a, exp) = pitch::autocorrelation(&x);
        let b = pitch::five_lags(x.first_chunk().unwrap(), &y);
        let mut c = [-9; 255];
        let best = pitch::search_correlations(&x[..216 + id % 8], &y, &mut c).unwrap();
        for (i, v) in [exp, best]
            .into_iter()
            .chain(a)
            .chain(b)
            .chain(c)
            .chain(pitch::lpc(a).map(i32::from))
            .chain(pitch::downsample(&vectors::planes(id)).map(i32::from))
            .enumerate()
        {
            let actual =
                i32::from_le_bytes(data.next().ok_or("short pitch output")?.try_into().unwrap());
            if actual != v {
                return Err(
                    format!("pitch case {id} index {i} reference {actual} native {v}").into(),
                );
            }
        }
    }
    let mut search = pitch::Search::default();
    let mut errors = 0;
    let mut refine_errors = 0;
    for id in 0..vectors::SEARCH_CASES {
        let actual = i32::from_le_bytes(
            data.next()
                .ok_or("short search output")?
                .try_into()
                .unwrap(),
        );
        let offset = search.offset(&vectors::search_history(id));
        let (period, gain) = vectors::previous(id);
        let result = pitch::refine(
            &vectors::search_history(id),
            actual,
            pitch::Estimate { period, gain },
        )
        .unwrap();
        let mut next = || -> Result<i32> {
            Ok(i32::from_le_bytes(
                data.next()
                    .ok_or("short refinement output")?
                    .try_into()
                    .unwrap(),
            ))
        };
        let expected = (next()?, next()?);
        let limit = pitch::threshold(
            pitch::Estimate { period, gain },
            result.period.min(1022),
            vectors::budget(id),
        );
        let scaled = ((i32::from(result.gain) * 22938) >> 15) as i16;
        let quantized = pitch::quantize(gain, limit, scaled);
        let (index, g) = quantized.unwrap_or_default();
        let native = [
            i32::from(limit),
            i32::from(quantized.is_some()),
            i32::from(index),
            i32::from(g),
        ];
        let reference = [next()?, next()?, next()?, next()?];
        if native != reference {
            return Err(format!("gain case {id} native {native:?} reference {reference:?}").into());
        }
        if (result.period, i32::from(result.gain)) != expected {
            if refine_errors < 8 {
                eprintln!("id {id} offset {actual} expected {expected:?} got {result:?}");
            }
            refine_errors += 1;
        }
        if offset != actual {
            if errors < 10 {
                eprintln!("case {id} actual {actual} rust {offset}");
            }
            errors += 1;
        }
    }
    println!(
        "Pitch offsets: {} cases, {errors} mismatches",
        vectors::SEARCH_CASES
    );
    println!("Pitch refinement: {refine_errors} mismatches");
    if errors + refine_errors != 0 {
        return Err("pitch search failed".into());
    }
    for id in 0..vectors::CASES {
        let (p, q, a, b) = vectors::comb_case(id);
        let input = vectors::planes(id);
        let filtered = pitch::comb(
            &input[0],
            pitch::Estimate { period: p, gain: a },
            pitch::Estimate { period: q, gain: b },
        )
        .unwrap();
        for (i, v) in filtered.into_iter().enumerate() {
            let actual =
                i32::from_le_bytes(data.next().ok_or("short comb output")?.try_into().unwrap());
            if actual != v {
                return Err(format!("comb case {id} index {i} expected {actual} got {v}").into());
            }
        }
    }
    if data.next().is_some() || !data.remainder().is_empty() {
        return Err("extra pitch output".into());
    }
    println!(
        "Matched {} pitch correlation, prediction and downsampling cases",
        vectors::CASES
    );
    Ok(())
}
