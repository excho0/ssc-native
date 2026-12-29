use ssc_native::{
    entropy::Encoder,
    partition::{Partition, pulse_budget},
    pulses,
};

#[test]
fn costs_match_signed_alphabets() {
    for n in [
        2, 3, 4, 6, 8, 9, 12, 16, 18, 24, 32, 36, 48, 64, 72, 96, 144,
    ] {
        let mut last = 0;
        for bits in 0..=260 {
            let (k, cost) = pulse_budget(n, bits, 260).unwrap();
            assert!(cost >= last);
            last = cost;
            if k == 0 {
                assert_eq!(cost, 0);
                continue;
            }
            let size = pulses::alphabet(n, k).unwrap();
            assert_eq!(cost, (8. * f64::from(size).log2()).ceil() as i32);
            assert!(pulse_budget(n, bits, cost - 1).unwrap().0 < k);
        }
    }
    assert!(pulse_budget(7, 100, 100).is_err());
    assert_eq!(pulse_budget(8, 16, 32).unwrap(), (0, 0));
    assert_eq!(pulse_budget(8, 17, 32).unwrap(), (1, 32));
}

#[test]
fn partition_limits_and_no_budget() {
    let mut data = [0; 128];
    let mut enc = Encoder::new(&mut data);
    let start = enc.tell_frac();
    let mut p = Partition {
        band: 0,
        spread: 0,
        remaining: 0,
    };
    assert!(p.encode(&mut enc, &mut [0; 9], 10, 1).is_err());
    assert!(p.encode(&mut enc, &mut [0; 8], 10, 3).is_err());
    assert_eq!(p.encode(&mut enc, &mut [0; 8], 100, 1), Ok(0));
    assert_eq!(enc.tell_frac(), start);
    assert_eq!(p.remaining, 0);
    p.remaining = -1;
    assert_eq!(p.encode_band(&mut enc, &mut [0; 8], 0, 8, 0), Ok(0));
    assert_eq!(p.remaining, -1);
    assert_eq!(enc.tell_frac(), start);
}

#[test]
fn recursive_angles_direct_energy_to_occupied_half() {
    for half in [0, 1] {
        let mut data = [0; 512];
        let mut enc = Encoder::new(&mut data);
        let mut p = Partition {
            band: 21,
            spread: 0,
            remaining: 1600,
        };
        let mut samples = [0; 144];
        samples[72 * half..72 * (half + 1)].fill(1000);
        let mask = p.encode(&mut enc, &mut samples, 1200, 8).unwrap();
        assert_ne!(mask, 0);
        assert_eq!(mask & (0xf0 >> (half * 4)), 0);
        assert!((0..1600).contains(&p.remaining));
        enc.finish().unwrap();
    }
}

#[test]
fn long_window_haar_permutation_and_short_deinterleaving() {
    let mut bytes = [0; 64];
    let mut writer = Encoder::new(&mut bytes);
    let mut p = Partition {
        band: 8,
        spread: 0,
        remaining: 100,
    };
    let mut short = core::array::from_fn::<_, 16, _>(|i| i as i16);
    assert_eq!(p.encode_band(&mut writer, &mut short, 0, 8, 0), Ok(0));
    assert_eq!(
        short,
        [0, 8, 1, 9, 2, 10, 3, 11, 4, 12, 5, 13, 6, 14, 7, 15]
    );
    let mut long = [0; 16];
    long[0] = 1024;
    assert_eq!(p.encode_band(&mut writer, &mut long, 0, 1, -2), Ok(0));
    assert_eq!(
        long,
        [511, 0, 0, 0, 511, 0, 0, 0, 511, 0, 0, 0, 511, 0, 0, 0]
    );
    assert!(p.encode_band(&mut writer, &mut long, 0, 8, 4).is_err());
}
