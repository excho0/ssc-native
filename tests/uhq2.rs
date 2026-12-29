use ssc_native::uhq2::*;
use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

#[test]
fn continuous_reference_checksum() {
    // FNV-1a over 64 complete packets produced by the local ARM64 reference.
    let mut encoder = Encoder::default();
    let mut hash = 0xcbf29ce484222325u64;
    let mut seed = 17u32;
    let mut out = [0; PACKET_BYTES];
    for i in 0..64 {
        let mut pcm = core::array::from_fn(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed as i32) >> [24, 18, 8, 15][i / 16]
        });
        encoder.encode(&mut pcm, &mut out).unwrap();
        for b in out {
            hash = (hash ^ b as u64).wrapping_mul(1099511628211);
        }
    }
    assert_eq!(hash, 0x2f883c7f81d6d753);
}

#[test]
fn invalid_pcm_preserves_sequence_and_buffer() {
    let mut encoder = Encoder::default();
    let mut out = [99; PACKET_BYTES];
    for v in [-8388609, 8388608] {
        let mut pcm = [0; 1728];
        pcm[1727] = v;
        assert!(encoder.encode(&mut pcm, &mut out).is_err());
        assert_eq!(out, [99; PACKET_BYTES]);
    }
    for seq in (0..=255u8).chain([0]) {
        encoder.encode(&mut [0; 1728], &mut out).unwrap();
        assert_eq!(
            out[..6],
            [255, 224 | (seq >> 4), (seq << 4) | 13, 3, 255, 254]
        );
    }
    assert_eq!(PAIRS * 1000 / SAMPLE_RATE as usize, 9);
    assert_eq!(ssc_native::frame::payload_bytes(BITRATE), None);
}

fn run(args: &[&str], data: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ssc-uhq2-helper"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    std::thread::scope(|scope| {
        let sender = scope.spawn(move || stdin.write_all(data));
        let result = child.wait_with_output().unwrap();
        sender.join().unwrap().unwrap();
        result
    })
}
const PIPE: [&str; 4] = ["96000", "2", "24", "584000"];
#[test]
fn raw_and_framed_outputs_agree() {
    let samples = [0; PAIRS * 8];
    let mut framed = (PAIRS as u32).to_le_bytes().to_vec();
    framed.extend(samples);
    let raw = run(&["--raw"], &samples.repeat(2));
    let pipe = run(&PIPE, &framed.repeat(2));
    assert!(raw.status.success() && pipe.status.success());
    assert_eq!(raw.stdout.len(), 1320);
    let mut expected = vec![0; 4];
    for chunk in raw.stdout.chunks_exact(PACKET_BYTES) {
        expected.extend((PACKET_BYTES as u32).to_le_bytes());
        expected.extend(chunk);
    }
    assert_eq!(pipe.stdout, expected);
}
#[test]
fn rejects_wrong_profile_and_partial_frames() {
    for args in [
        ["48000", "2", "24", "584000"],
        ["96000", "2", "24", "328000"],
        ["96000", "1", "24", "584000"],
    ] {
        let out = run(&args, &[]);
        assert!(!out.status.success() && out.stdout.is_empty());
    }
    for input in [&[0][..], &863u32.to_le_bytes(), &864u32.to_le_bytes()] {
        let out = run(&PIPE, input);
        assert!(!out.status.success());
        assert_eq!(out.stdout, [0; 4]);
    }
    assert!(!run(&["--raw"], &[0; 6911]).status.success());
}

#[test]
fn adaptive_queue_hysteresis() {
    let mut policy = Adaptive::default();
    for interrupted in [u32::MAX, 672, 2687] {
        for _ in 0..11 {
            assert_eq!(policy.observe(2688), 584000);
        }
        assert_eq!(policy.observe(interrupted), 584000);
    }
    for _ in 0..12 {
        policy.observe(2688);
    }
    assert_eq!(policy.rate(), 291000);
    for _ in 0..12 {
        policy.observe(1368);
    }
    assert_eq!(policy.rate(), 152000);
    for _ in 0..111 {
        assert_eq!(policy.observe(186), 152000);
    }
    assert_eq!(policy.observe(u32::MAX), 152000);
    for _ in 0..111 {
        assert_eq!(policy.observe(0), 152000);
    }
    assert_eq!(policy.observe(0), 291000);
    for _ in 0..111 {
        assert_eq!(policy.observe(342), 291000);
    }
    assert_eq!(policy.observe(342), 584000);
}

#[test]
fn mixed_rate_reference_and_sequence_wrap() {
    // Framed checksum from a single continuous ARM64 session, including ready status.
    let mut encoder = Encoder::default();
    let mut seed = 17u32;
    let mut hash = 0xcbf29ce484222325u64;
    let mut feed = |b: u8| hash = (hash ^ u64::from(b)).wrapping_mul(1099511628211);
    for _ in 0..4 {
        feed(0);
    }
    let mut out = [0; PACKET_BYTES];
    let mut policy = Adaptive::default();
    for i in 0..544 {
        let mut pcm = core::array::from_fn(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed as i32) >> [24, 18, 8, 15][i / 16 % 4]
        });
        let pos = i % 272;
        let rate = policy.observe(if (8..32).contains(&pos) { 3000 } else { 0 });
        let (size, tag) = match pos {
            0..=18 | 255..=271 => (660, 3),
            19..=30 | 143..=254 => (330, 0),
            _ => (174, 6),
        };
        let n = encoder.encode_at(&mut pcm, rate, &mut out).unwrap();
        assert_eq!(n, size);
        assert_eq!(out[3] & 31, tag);
        assert_eq!((out[1] << 4) | (out[2] >> 4), i as u8);
        for b in (n as u32)
            .to_le_bytes()
            .into_iter()
            .chain(out[..n].iter().copied())
        {
            feed(b);
        }
    }
    assert_eq!(hash, 0x901fb91be6a1e7da);
}

#[test]
fn adaptive_pipe_requires_queue_word() {
    let args = ["96000", "2", "24", "adaptive"];
    let mut data = (PAIRS as u32).to_le_bytes().to_vec();
    data.extend(3000u32.to_le_bytes());
    data.extend([0; PAIRS * 8]);
    assert!(!run(&args, &data[..data.len() - 1]).status.success());
    let result = run(&args, &data.repeat(24));
    assert!(result.status.success());
    assert_eq!(result.stdout.len(), 4 + 11 * 664 + 12 * 334 + 178);
}
