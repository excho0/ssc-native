use super::{Result, paths, scenarios};
use scenarios::{Op::*, TABLE};
use ssc_native::entropy::Encoder;
use std::{
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
};
pub fn check(probe: PathBuf) -> Result<()> {
    let (lib, dir) = paths()?;
    let child = Command::new("qemu-aarch64")
        .arg("-E")
        .arg(format!("LD_LIBRARY_PATH={}", dir.join("shims").display()))
        .arg(probe)
        .arg(lib)
        .arg("entropy")
        .stdin(Stdio::null())
        .output()?;
    if !child.status.success() {
        return Err(String::from_utf8_lossy(&child.stderr).into_owned().into());
    }
    let mut stream = child.stdout.as_slice();
    let mut steps = 0;
    for id in 0..scenarios::COUNT {
        let mut buf = [0xa5u8; 512];
        let mut enc = Encoder::new(&mut buf);
        for (i, op) in scenarios::script(id).into_iter().enumerate() {
            let mut word = [0; 4];
            match op {
                Interval(a, b, n) => enc.interval(a, b, n),
                Binary(a, b, k) => enc.binary(a, b, k),
                Bit(v, k) => enc.bit_logp(v, k),
                Symbol(j) => enc.icdf(j, &TABLE, 8),
                Uint(a, n) => enc.uint(a, n),
                Raw(a, k) => enc.raw(a, k),
                Laplace(x, z, d) => {
                    stream.read_exact(&mut word)?;
                    let v = enc
                        .laplace(x, z, d)
                        .map_err(|e| format!("{id}/{i} {op:?}: {e:?}"))?;
                    if v.to_le_bytes() != word {
                        return Err(format!(
                            "laplace {id}/{i} {op:?} got {v}, expected {}",
                            i32::from_le_bytes(word)
                        )
                        .into());
                    }
                    Ok(())
                }
                Patch(v, k) => enc.patch(v, k),
                Shrink(n) => enc.shrink(n),
            }
            .map_err(|e| format!("{id}/{i} {op:?}: {e:?}"))?;
            stream.read_exact(&mut word)?;
            if enc.tell_frac() != u32::from_le_bytes(word) {
                return Err(format!(
                    "cost mismatch {id}/{i} {op:?} got {}, expected {}",
                    enc.tell_frac(),
                    u32::from_le_bytes(word)
                )
                .into());
            }
            steps += 1;
        }
        let packet = enc.finish().map_err(|e| format!("finish {id}: {e:?}"))?;
        let expected = stream.get(..packet.len()).ok_or("short ARM result")?;
        if let Some(pos) = packet.iter().zip(expected).position(|(x, y)| x != y) {
            return Err(format!(
                "packet {id} offset {pos} got {}, expected {}",
                packet[pos], expected[pos]
            )
            .into());
        }
        stream = &stream[packet.len()..];
    }
    if !stream.is_empty() {
        return Err("extra ARM data".into());
    }
    println!(
        "{} complete entropy buffers, {steps} intermediate costs matched",
        scenarios::COUNT
    );
    Ok(())
}
