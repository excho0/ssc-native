#[path = "partition_vectors.rs"]
mod vectors;
use vectors::{CASES, cases};
pub fn check(probe: std::path::PathBuf) -> super::Result<()> {
    use ssc_native::{entropy::Encoder, partition::Partition};
    let (lib, dir) = super::paths()?;
    let output = std::process::Command::new("qemu-aarch64")
        .arg("-E")
        .arg(format!("LD_LIBRARY_PATH={}", dir.join("shims").display()))
        .arg(probe)
        .arg(lib)
        .arg("partition")
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    let mut rows = output.stdout.as_slice();
    let mut errors = 0;
    cases(
        &ssc_native::mode::EDGES,
        |band, spread, blocks, bits, remaining, tf, x| {
            let row = rows.split_off(..524).expect("truncated partition");
            let samples = rows
                .split_off(..x.len() * 2)
                .expect("truncated coefficients");
            let mut state = Partition {
                band,
                spread,
                remaining,
            };
            let mut data = [0; 512];
            let mut enc = Encoder::new(&mut data);
            let mask = if let Some(tf) = tf {
                state.encode_band(&mut enc, x, bits, blocks, tf)
            } else {
                state.encode(&mut enc, x, bits, blocks)
            }
            .unwrap();
            let cost = enc.tell_frac();
            enc.finish().unwrap();
            let ours = [mask, state.remaining as u32, cost];
            let theirs: [u32; 3] =
                std::array::from_fn(|i| u32::from_le_bytes(row[4 * i..][..4].try_into().unwrap()));
            let changed = x
                .iter()
                .zip(samples.chunks_exact(2))
                .position(|(&a, b)| a.to_le_bytes() != b);
            if ours != theirs || data != row[12..] || changed.is_some() {
                if errors < 10 {
                    eprintln!(
                        "band {band} tf {tf:?}, spread {spread}, blocks {blocks}, bits {bits}, remaining {remaining}, native {ours:?}, reference {theirs:?}, byte {:?}, coefficient {changed:?}",
                        data.iter().zip(&row[12..]).position(|(x, y)| x != y)
                    );
                }
                errors += 1;
            }
        },
    );
    assert!(rows.is_empty());
    if errors != 0 {
        return Err(format!("{errors} mismatched partitions").into());
    }
    println!(
        "Matched {} partitions, masks, balances, costs, coefficients and output buffers",
        44 * CASES
    );
    Ok(())
}
