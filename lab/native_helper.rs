#![forbid(unsafe_code)]
//! Pipe adapter for the standalone native SSC encoder.
//! Input frames contain a little endian pair count followed by signed
//! 24-bit stereo samples stored in little endian 32-bit words.
mod hifi;
use ssc_native::{codec::Codec, frame::payload_bytes};
use std::io::{self, Read, Write};

const PAIRS: usize = 864;
const SAMPLES: usize = PAIRS * 2;

fn rate_from_args() -> Result<(u32, bool), &'static str> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 4 || args[0] != "48000" || args[1] != "2" || args[2] != "24" {
        return Err("usage: ssc-native-helper 48000 2 24 RATE|hifi");
    }
    if args[3] == "hifi" {
        return Ok((192000, true));
    }
    let rate = args[3]
        .to_str()
        .and_then(|s| s.parse::<u32>().ok())
        .ok_or("invalid rate")?;
    payload_bytes(rate).ok_or("unsupported rate")?;
    Ok((rate, false))
}

fn serve(
    mut input: impl Read,
    mut output: impl Write,
    fixed: u32,
    adaptive: bool,
) -> io::Result<()> {
    let mut policy = hifi::HiFi::default();
    let payload = payload_bytes(fixed)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "unsupported rate"))?;
    let mut codec = Codec::default();
    let mut count = [0; 4];
    let mut source = [0; SAMPLES * 4];
    let mut pcm = [0; SAMPLES];
    let mut packet = vec![0; payload + 4];
    output.write_all(&0i32.to_le_bytes())?;
    output.flush()?;
    loop {
        // An EOF at the start of a frame ends the stream. A partial frame
        // reports an error, including a truncated count.
        match input.read(&mut count[..1]) {
            Ok(0) => return Ok(()),
            Ok(_) => (),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
        input.read_exact(&mut count[1..])?;
        if u32::from_le_bytes(count) != PAIRS as u32 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expected 864 stereo pairs",
            ));
        }
        let rate = if adaptive {
            let mut queue = [0; 4];
            input.read_exact(&mut queue)?;
            policy.observe(u32::from_le_bytes(queue))
        } else {
            fixed
        };
        input.read_exact(&mut source)?;
        for (sample, word) in pcm.iter_mut().zip(source.chunks_exact(4)) {
            *sample = i32::from_le_bytes(word.try_into().unwrap());
            if !(-8388608..8388608).contains(sample) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "sample outside signed 24-bit range",
                ));
            }
        }
        let size = codec.encode(&mut pcm, rate, &mut packet).map_err(|e| {
            io::Error::new(io::ErrorKind::InvalidData, format!("encode failed: {e:?}"))
        })?;
        if size.checked_sub(4) != payload_bytes(rate) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected packet size",
            ));
        }
        output.write_all(&(size as i32).to_le_bytes())?;
        output.write_all(&packet[..size])?;
        output.flush()?;
    }
}

fn main() {
    let result = rate_from_args()
        .map_err(|e| e.to_owned())
        .and_then(|(rate, adaptive)| {
            serve(io::stdin().lock(), io::stdout().lock(), rate, adaptive)
                .map_err(|e| e.to_string())
        });
    if let Err(error) = result {
        eprintln!("ssc-native-helper: {error}");
        std::process::exit(1);
    }
}
