use std::io::Write;
use std::process::{Command, Output, Stdio};

fn invoke(args: &[&str], input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ssc-native-helper"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Invalid arguments can make the child exit before reading stdin.
    let _ = child.stdin.take().unwrap().write_all(input);
    child.wait_with_output().unwrap()
}

#[test]
fn rejects_invalid_configuration() {
    for args in [
        vec![],
        vec!["44100", "2", "24", "88000"],
        vec!["48000", "1", "24", "88000"],
        vec!["48000", "2", "16", "88000"],
        vec!["48000", "2", "24", "not-a-rate"],
        vec!["48000", "2", "24", "1"],
    ] {
        let output = invoke(&args, &[]);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
}

#[test]
fn encodes_multiple_frames_with_pipe_framing() {
    for (rate, length) in [
        ("88000", 224usize),
        ("96000", 244),
        ("128000", 324),
        ("192000", 484),
        ("229000", 576),
        ("256000", 630),
        ("328000", 806),
    ] {
        let mut input = Vec::new();
        for frame in 0..2 {
            input.extend(864u32.to_le_bytes());
            for i in 0..1728 {
                let sample = if frame == 0 {
                    0i32
                } else {
                    (i % 71 - 35) * 12000
                };
                input.extend(sample.to_le_bytes());
            }
        }
        let output = invoke(&["48000", "2", "24", rate], &input);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(&output.stdout[..4], &[0; 4]);
        let mut data = &output.stdout[4..];
        for _ in 0..2 {
            let size = i32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
            assert_eq!(size, length);
            let packet = &data[4..4 + size];
            assert_eq!(packet[0], 0xff);
            data = &data[4 + size..];
        }
        assert!(data.is_empty());
    }
}

#[test]
fn rejects_partial_and_invalid_frames() {
    let args = ["48000", "2", "24", "88000"];
    let mut bad_sample = 864u32.to_le_bytes().to_vec();
    bad_sample.extend(8388608i32.to_le_bytes());
    bad_sample.resize(4 + 1728 * 4, 0);
    for input in [
        vec![1],
        863u32.to_le_bytes().to_vec(),
        vec![0x60, 3, 0, 0],
        bad_sample,
    ] {
        let output = invoke(&args, &input);
        assert!(!output.status.success());
        assert_eq!(output.stdout, [0; 4]);
    }
}

#[test]
fn hifi_tracks_queue_without_resetting_codec() {
    use std::io::Read;
    let mut child = Command::new(env!("CARGO_BIN_EXE_ssc-native-helper"))
        .args(["48000", "2", "24", "hifi"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut tx = child.stdin.take().unwrap();
    let mut rx = child.stdout.take().unwrap();
    let mut word = [0; 4];
    rx.read_exact(&mut word).unwrap();
    assert_eq!(word, [0; 4]);
    let mut codec = ssc_native::codec::Codec::default();
    for (count, queue, expected) in [
        (5, 1984u32, 192000),
        (1, u32::MAX, 192000),
        (5, 1984, 192000),
        (6, 1984, 128000),
        (10, 1984, 88000),
        (55, 0, 88000),
        (1, 497, 88000),
        (55, 0, 88000),
        (56, 0, 128000),
        (2, 0, 192000),
    ] {
        for _ in 0..count {
            tx.write_all(&864u32.to_le_bytes()).unwrap();
            tx.write_all(&queue.to_le_bytes()).unwrap();
            tx.write_all(&[0; 6912]).unwrap();
            rx.read_exact(&mut word).unwrap();
            let mut reference = [0; 484];
            let n = codec
                .encode(&mut [0; 1728], expected, &mut reference)
                .unwrap();
            assert_eq!(u32::from_le_bytes(word) as usize, n);
            let mut actual = vec![0; n];
            rx.read_exact(&mut actual).unwrap();
            assert_eq!(actual, reference[..n]);
        }
    }
    drop(tx);
    assert!(child.wait().unwrap().success());
}

#[test]
fn hifi_rejects_truncated_feedback() {
    let out = invoke(&["48000", "2", "24", "hifi"], &[96, 3, 0, 0, 0, 0]);
    assert!(!out.status.success());
    assert_eq!(out.stdout, [0; 4]);
}
