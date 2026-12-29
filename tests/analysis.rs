use ssc_native::{analysis::Analysis, entropy::Encoder};

#[test]
fn silence_keeps_the_previous_overlap_for_one_frame() {
    let mut stream = Analysis::default();
    let mut pcm = [0; 1728];
    pcm[1726] = 50000;
    let first = stream.process(&mut pcm, 192000).unwrap();
    assert!(!first.silent);
    let second = stream.process(&mut [0; 1728], 192000).unwrap();
    assert!(!second.silent);
    assert_eq!(second.windows[0][..108], first.windows[0][864..]);
    assert_eq!(second.windows[1][..108], first.windows[1][864..]);
    let third = stream.process(&mut [0; 1728], 192000).unwrap();
    assert!(third.silent);
    assert_eq!(third.gain_index, None);
    let mut bytes = [0; 256];
    let mut writer = Encoder::new(&mut bytes);
    third.write_pitch(&mut writer).unwrap();
    assert_eq!(writer.tell(), 16);
}

#[test]
fn repeated_waveform_activates_pitch() {
    let mut stream = Analysis::default();
    let mut enabled = 0;
    for frame in 0..10 {
        let mut input = core::array::from_fn(|i| {
            let t = (frame * 864 + i / 2) as f64;
            (800000.0 * (std::f64::consts::TAU * t / 81.0).sin()) as i32
        });
        let data = stream.process(&mut input, 229000).unwrap();
        assert_eq!(data.windows[0], data.windows[1]);
        let mut bytes = [0; 256];
        let mut writer = Encoder::new(&mut bytes);
        data.write_pitch(&mut writer).unwrap();
        if let Some(index) = data.gain_index {
            enabled += 1;
            assert_eq!(data.pitch.gain, (i16::from(index) + 1) * 3072);
            assert!(writer.tell() > 8);
        }
    }
    assert!(enabled > 5);
}

#[test]
fn spectrum_cutoff_applies_to_both_window_lengths() {
    let mut frame = Analysis::default().process(&mut [0; 1728], 192000).unwrap();
    frame.windows[0][150] = 1 << 22;
    for short in [false, true] {
        let low = frame.spectrum(128000, short).unwrap();
        let high = frame.spectrum(192000, short).unwrap();
        assert_eq!(low[0][..672], high[0][..672]);
        assert!(low[0][672..].iter().all(|&x| x == 0));
        assert!(high[0][672..].iter().any(|&x| x != 0));
        assert_eq!(high[1], [0; 864]);
    }
}

#[test]
fn headroom_handles_endpoints_and_overlapping_gains() {
    use ssc_native::spectral::headroom;
    let mut bins = [32768; 864];
    assert_eq!(headroom(&mut bins, 0), None);
    assert_eq!(bins, [32768; 864]);
    headroom(&mut bins, 328000).unwrap();
    assert_eq!(bins[353], 32768);
    assert_eq!(bins[354], 30720);
    assert_eq!(bins[399], (30920 * 30720) >> 15);
    assert_eq!(bins[400], (30920 * 30620) >> 15);
    assert_eq!(bins[409], 30620);
    bins.fill(-32768);
    headroom(&mut bins, 96000).unwrap();
    assert_eq!(bins[644], -29314);
    assert_eq!(bins[815], -26990);
    assert_eq!(bins[816], -32768);
}

#[test]
fn spreading_preserves_high_band_state_when_disabled() {
    use ssc_native::spectral::SpreadState;
    let mut stats = SpreadState::default();
    assert_eq!(stats.decide(&[[0; 864]; 2], 22, 2, true), Some(1));
    assert_eq!(
        stats,
        SpreadState {
            average: 384,
            high_average: 48,
            tap: 2
        }
    );
    assert_eq!(stats.decide(&[[i16::MIN; 864]; 2], 22, 1, false), Some(2));
    assert_eq!(
        stats,
        SpreadState {
            average: 192,
            high_average: 48,
            tap: 2
        }
    );
    let before = stats;
    assert_eq!(stats.decide(&[[0; 864]; 2], 23, 1, true), None);
    assert_eq!(stats, before);
}
