use ssc_native::{codec::Codec, entropy::Error};

// FNV-1a fingerprints of the 64-packet baseline streams checked against
// the Fold6 encoder. This regression test runs without the ARM reference.
#[test]
fn baseline_packets() {
    for (rate, expected) in [
        (88000, 0x4b5947e090d9deab),
        (96000, 0x902bb99c89d35941),
        (128000, 0x4df086cc062da091),
        (192000, 0x7b8c4cc24c32c251),
        (229000, 0xa024663ab32619b6),
        (256000, 0x1425c2b3307a7351),
        (328000, 0x544bc0a64ea83aed),
    ] {
        let mut encoder = Codec::default();
        let mut seed = 17u32;
        let mut fingerprint = 0xcbf29ce484222325u64;
        for frame in 0..64 {
            let mut pcm = std::array::from_fn(|j| match frame / 16 {
                0 => 0,
                1 => i32::from(j == 0) << 19,
                2 => (j as i32 % 72 - 36) * 9000,
                _ => {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (seed >> 12) as i32 - 524288
                }
            });
            let mut bytes = [0x5a; 807];
            let n = encoder.encode(&mut pcm, rate, &mut bytes).unwrap();
            assert_eq!(bytes[n], 0x5a);
            for &v in &bytes[..n] {
                fingerprint = (fingerprint ^ u64::from(v)).wrapping_mul(0x100000001b3);
            }
        }
        assert_eq!(fingerprint, expected, "rate {rate}");
    }
}

#[test]
fn invalid_calls_do_not_advance_stream() {
    let mut encoder = Codec::default();
    let mut bytes = [0xa5; 484];
    let mut pcm = [0; 1728];
    assert_eq!(
        encoder.encode(&mut pcm, 192000, &mut bytes[..483]),
        Err(Error::NoSpace)
    );
    assert_eq!(
        encoder.encode(&mut pcm, 0, &mut bytes),
        Err(Error::InvalidSymbol)
    );
    pcm[1727] = 8388608;
    assert_eq!(
        encoder.encode(&mut pcm, 192000, &mut bytes),
        Err(Error::InvalidSymbol)
    );
    assert_eq!(bytes, [0xa5; 484]);
    pcm[1727] = -8388608;
    assert_eq!(encoder.encode(&mut pcm, 192000, &mut bytes), Ok(484));
    assert_eq!(bytes[2] >> 4, 0);
}
