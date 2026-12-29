use ssc_native::{
    analysis::Analysis,
    entropy::{Encoder, Error},
    frame::{PrefixState, Prior, payload_bytes},
};

#[test]
fn reference_payload_sizes() {
    for (rate, bytes) in [
        (88000, 220),
        (96000, 240),
        (128000, 320),
        (192000, 480),
        (229000, 572),
        (256000, 626),
        (328000, 802),
    ] {
        assert_eq!(payload_bytes(rate), Some(bytes));
    }
    assert_eq!(payload_bytes(152000), None);
    assert_eq!(payload_bytes(u32::MAX), None);
}

#[test]
fn silent_frame_consumes_budget() {
    let frame = Analysis::default().process(&mut [0; 1728], 88000).unwrap();
    let mut prefix = PrefixState::default();
    let mut storage = [0; 220];
    let mut writer = Encoder::new(&mut storage);
    let mut energy = [0; 44];
    let prepared = prefix
        .prepare(
            &frame,
            Prior {
                rate: 88000,
                sequence: 11,
                previous_coded: 0,
                energy: &mut energy,
            },
            &mut writer,
        )
        .unwrap();
    assert_eq!(prepared.header, [0xff, 0xee, 0xb1, 0xf0]);
    assert!(!prepared.short);
    assert!(!prepared.anti_collapse_reserved);
    assert_eq!(prepared.pre_analysis_bits, 1760);
    assert_eq!(writer.tell(), 1760);
    assert_eq!(prepared.allocation.coded, 1);
    assert_eq!(prepared.spread, 2);
    assert!(prepared.amplitudes.iter().all(|&v| v == 1));
    assert!(prepared.normalized.iter().flatten().all(|&v| v == 0));
}

#[test]
fn incorrect_writer_size_or_history_is_rejected() {
    let frame = Analysis::default().process(&mut [0; 1728], 96000).unwrap();
    let mut prefix = PrefixState::default();
    let mut storage = [0; 220];
    let mut writer = Encoder::new(&mut storage);
    let mut energy = [0; 44];
    let result = prefix.prepare(
        &frame,
        Prior {
            rate: 96000,
            sequence: 0,
            previous_coded: 0,
            energy: &mut energy,
        },
        &mut writer,
    );
    assert!(matches!(result, Err(Error::InvalidSymbol)));
    let result = prefix.prepare(
        &frame,
        Prior {
            rate: 88000,
            sequence: 0,
            previous_coded: 23,
            energy: &mut energy,
        },
        &mut writer,
    );
    assert!(matches!(result, Err(Error::InvalidSymbol)));
    assert_eq!(energy, [0; 44]);
    assert_eq!(writer.tell(), 1);
}
