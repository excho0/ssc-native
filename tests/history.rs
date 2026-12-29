use ssc_native::history::{FrameEnd, History, smooth_coded};

fn frame() -> FrameEnd {
    FrameEnd {
        coded: 20,
        end: 22,
        silent: false,
        short: false,
        pre_analysis_bits: 10,
        budget_bits: 1760,
        range: 0x800000,
    }
}

#[test]
fn allocation_changes_at_most_one_band_per_frame() {
    assert_eq!(smooth_coded(0, 22), Some(22));
    assert_eq!(smooth_coded(22, 1), Some(21));
    assert_eq!(smooth_coded(1, 22), Some(2));
    assert_eq!(smooth_coded(10, 10), Some(10));
    assert_eq!(smooth_coded(22, 0), None);
    assert_eq!(smooth_coded(23, 22), None);
}

#[test]
fn history_tracks_minima_on_short_blocks_and_floors_omitted_bands() {
    let mut history = History::default();
    history.energy.fill(100);
    history.complete(frame()).unwrap();
    assert_eq!(history.older, [100; 44]);
    history.energy.fill(200);
    history.energy[0] = -100;
    history
        .complete(FrameEnd {
            short: true,
            end: 18,
            coded: 18,
            ..frame()
        })
        .unwrap();
    assert_eq!(history.omitted, 4);
    assert_eq!(history.previous_coded, 19);
    assert_eq!(history.older[0], -100);
    for band in [1, 22] {
        assert_eq!(history.older[band], 100);
        assert_eq!(history.energy[band], 200);
    }
    for band in [18, 21, 40, 43] {
        assert_eq!(history.older[band], -28672);
        assert_eq!(history.energy[band], -28672);
    }
}

#[test]
fn anti_collapse_uses_two_previous_transients_and_silence_floors_energies() {
    let mut history = History::default();
    assert!(history.anti_collapse());
    history
        .complete(FrameEnd {
            short: true,
            ..frame()
        })
        .unwrap();
    assert!(history.anti_collapse());
    history
        .complete(FrameEnd {
            short: true,
            ..frame()
        })
        .unwrap();
    assert!(!history.anti_collapse());
    history.complete(frame()).unwrap();
    assert!(history.anti_collapse());
    assert_eq!(history.transient_count, 0);
    history.energy.fill(200);
    history
        .complete(FrameEnd {
            silent: true,
            ..frame()
        })
        .unwrap();
    assert_eq!(history.energy, [-28672; 44]);
    assert_eq!(history.older, [-28672; 44]);
    assert_eq!(history.transient_count, 1);
    history
        .complete(FrameEnd {
            pre_analysis_bits: 1758,
            ..frame()
        })
        .unwrap();
    assert!(!history.anti_collapse());
}

#[test]
fn sequence_wraps_and_invalid_input_does_not_advance_state() {
    let mut history = History {
        sequence: 255,
        ..History::default()
    };
    history.complete(frame()).unwrap();
    assert_eq!(history.sequence, 0);
    assert_eq!(history.range, 0x800000);
    let before = history;
    assert!(
        history
            .complete(FrameEnd {
                coded: 23,
                ..frame()
            })
            .is_err()
    );
    assert_eq!(history, before);
}
