use ssc_native::{
    boosts::Analysis,
    entropy::{Encoder, Error},
};

const ZERO: [i16; 44] = [0; 44];

#[test]
fn even_spectrum_signals_no_boost() {
    let mut bytes = [0; 220];
    let mut writer = Encoder::new(&mut bytes);
    let data = Analysis {
        long: &ZERO,
        current: &ZERO,
        history: &ZERO,
        short: false,
    };
    let result = data.encode(&mut writer, &[1000; 22]).unwrap();
    assert_eq!(result.offsets, [0; 22]);
    assert_eq!(result.reserved, 0);
    let mut baseline = [0; 220];
    let mut other = Encoder::new(&mut baseline);
    for _ in 0..22 {
        other.bit_logp(false, 6).unwrap();
    }
    assert_eq!(writer.finish(), other.finish());
}

#[test]
fn low_peak_has_a_bounded_unary_code() {
    let mut bytes = [0; 220];
    let mut writer = Encoder::new(&mut bytes);
    let mut long = ZERO;
    long[0] = 9000;
    long[22] = 9000;
    let data = Analysis {
        long: &long,
        current: &long,
        history: &ZERO,
        short: false,
    };
    let result = data.encode(&mut writer, &[1000; 22]).unwrap();
    assert_eq!(result.offsets[0], 480);
    assert_eq!(result.reserved, 480);
    let mut baseline = [0; 220];
    let mut other = Encoder::new(&mut baseline);
    other.bit_logp(true, 6).unwrap();
    for _ in 1..10 {
        other.bit_logp(true, 1).unwrap();
    }
    other.bit_logp(false, 1).unwrap();
    for _ in 1..22 {
        other.bit_logp(false, 5).unwrap();
    }
    assert_eq!(writer.finish(), other.finish());
}

#[test]
fn propagated_offsets_are_not_reserved_twice() {
    let mut bytes = [0; 220];
    let mut writer = Encoder::new(&mut bytes);
    let mut current = ZERO;
    current[18] = 4096;
    current[40] = 4096;
    let mut history = ZERO;
    history[19] = 8000;
    let data = Analysis {
        long: &ZERO,
        current: &current,
        history: &history,
        short: true,
    };
    let result = data.encode(&mut writer, &[5000; 22]).unwrap();
    assert_eq!(result.offsets[18], 1920);
    assert_eq!(result.offsets[19], 1920);
    assert_eq!(result.reserved, 1920);
}

#[test]
fn reject_unrepresentable_band_counts() {
    let mut bytes = [0; 220];
    let mut writer = Encoder::new(&mut bytes);
    let data = Analysis {
        long: &ZERO,
        current: &ZERO,
        history: &ZERO,
        short: false,
    };
    for n in [0, 1, 2, 23] {
        assert_eq!(
            data.encode(&mut writer, &[1000; 23][..n]),
            Err(Error::InvalidSymbol)
        );
    }
}

#[test]
fn trim_keeps_six_bits_after_reserving_boosts() {
    let mut buf = [0; 8];
    let writer = ssc_native::entropy::Encoder::new(&mut buf);
    let boundary = 512 - 48 - writer.tell_frac() as i32;
    assert!(ssc_native::allocation::trim_fits(&writer, boundary));
    assert!(!ssc_native::allocation::trim_fits(&writer, boundary + 1));
}
