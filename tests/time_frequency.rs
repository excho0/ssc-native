use ssc_native::{entropy::Encoder, time_frequency::Decision};

#[test]
fn uhq_preserves_writer_and_returns_no_changes() {
    for short in [false, true] {
        let mut bytes = [0; 1024];
        let mut writer = Encoder::new(&mut bytes);
        writer.bit_logp(true, 3).unwrap();
        let before = writer.tell_frac();
        let decision = Decision::analyze(&[i16::MIN; 864], short, true, 1024);
        assert_eq!(decision.encode(&mut writer), Ok([0; 22]));
        assert_eq!(writer.tell_frac(), before);
    }
}

#[test]
fn silence_signals_default_resolution() {
    for short in [false, true] {
        let mut bytes = [0; 128];
        let mut writer = Encoder::new(&mut bytes);
        let decision = Decision::analyze(&[0; 864], short, false, 128);
        assert_eq!(decision.encode(&mut writer), Ok([0; 22]));
        let actual = writer.finish().unwrap();
        let mut expected = [0; 128];
        let mut reference = Encoder::new(&mut expected);
        reference
            .bit_logp(short, if short { 2 } else { 4 })
            .unwrap();
        for _ in 1..22 {
            reference
                .bit_logp(false, if short { 4 } else { 5 })
                .unwrap();
        }
        if short {
            reference.bit_logp(false, 1).unwrap();
        }
        assert_eq!(actual, reference.finish().unwrap());
    }
}

#[test]
fn exhausted_budget_holds_initial_flag() {
    for short in [false, true] {
        let mut writer = Encoder::new(&mut []);
        let decision = Decision::analyze(&[1234; 864], short, false, 0);
        assert_eq!(
            decision.encode(&mut writer),
            Ok([if short { 3 } else { 0 }; 22])
        );
        assert_eq!(writer.tell(), 1);
    }
}

#[test]
fn constant_coefficients_favor_a_haar_pass() {
    let mut storage = [0; 128];
    let mut writer = Encoder::new(&mut storage);
    let decision = Decision::analyze(&[256; 864], false, false, 128);
    let levels = decision.encode(&mut writer).unwrap();
    assert_eq!(&levels[..2], &[0; 2]);
    assert_eq!(&levels[2..], &[-2; 20]);
}

#[test]
fn aligned_short_blocks_select_alternate_levels() {
    let mut input = [0; 864];
    for x in input.iter_mut().step_by(8) {
        *x = 1024;
    }
    let mut storage = [0; 128];
    let mut writer = Encoder::new(&mut storage);
    let decision = Decision::analyze(&input, true, false, 128);
    assert_eq!(decision.encode(&mut writer), Ok([-1; 22]));
}
