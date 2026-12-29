#![forbid(unsafe_code)]
//! Standalone UHQ2 encoder. No Bluetooth registration or playback.
use ssc_native::uhq2::*;
use std::io::{self, Read, Write};
fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let raw = args == ["--raw"];
    if !raw && args != ["96000", "2", "24", "584000"] {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected --raw or 96000 2 24 584000",
        ));
    }
    let mut encoder = Encoder::default();
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut bytes = [0; PAIRS * 8];
    let mut packet = [0; PACKET_BYTES];
    if !raw {
        output.write_all(&0u32.to_le_bytes())?;
        output.flush()?;
    }
    loop {
        // A clean EOF is valid only between frames.
        let mut first = [0];
        match input.read(&mut first) {
            Ok(0) => return Ok(()),
            Ok(_) => (),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
        if raw {
            bytes[0] = first[0];
            input.read_exact(&mut bytes[1..])?;
        } else {
            let mut count = [first[0], 0, 0, 0];
            input.read_exact(&mut count[1..])?;
            if u32::from_le_bytes(count) as usize != PAIRS {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "expected 864 stereo pairs",
                ));
            }
            input.read_exact(&mut bytes)?;
        }
        let mut pcm = core::array::from_fn(|i| {
            i32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap())
        });
        encoder
            .encode(&mut pcm, &mut packet)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("UHQ2: {e:?}")))?;
        if !raw {
            output.write_all(&(PACKET_BYTES as u32).to_le_bytes())?;
        }
        output.write_all(&packet)?;
        output.flush()?;
    }
}
