use ssc_native::{
    allocation::{Budget, allocate},
    entropy::Encoder,
    mode::*,
    pulses, spectral,
};

#[test]
fn transient_threshold_and_stereo_history() {
    let mut current = [1024; 22];
    assert_eq!(spectral::short_blocks(&current, &[0; 44], 22), Some(false));
    current[13] += 8;
    assert_eq!(spectral::short_blocks(&current, &[0; 44], 22), Some(true));
    let mut previous = [0; 44];
    previous[35] = 1024;
    assert_eq!(spectral::short_blocks(&current, &previous, 22), Some(false));
    assert_eq!(spectral::short_blocks(&current, &previous, 14), None);
}
#[test]
fn octave_adds_one_q10_unit() {
    let a = spectral::log_bands(&[50000; 44]);
    let b = spectral::log_bands(&[100000; 44]);
    for (x, y) in a.into_iter().zip(b) {
        assert_eq!(y - x, 1024);
    }
}
#[test]
fn budget_sweep() {
    for total in [0, 128, 1024, 4096, 14080, 38000, 51200] {
        for curves in [&CURVES, &ALTERNATE] {
            let mut buf = [0; 1024];
            let mut writer = Encoder::new(&mut buf);
            let b = Budget {
                total,
                end: 22,
                previous: 20,
                intensity: 18,
                dual: false,
                trim: 8,
                limits: &[6000; 22],
                boosts: &[0; 22],
                edges: &EDGES,
                log_width: &LOG_WIDTH,
                curves,
            };
            let r = allocate(&b, &mut writer).unwrap();
            assert!((1..=22).contains(&r.coded));
            assert!(r.intensity <= r.coded as i32);
            assert!(r.fine.iter().all(|x| (0..=8).contains(x)));
            assert!(r.pulses[r.coded..].iter().all(|&x| x == 0));
            assert!(r.pulses.iter().all(|&x| x >= 0));
            let used = r.pulses.iter().sum::<i32>() + r.fine.iter().sum::<i32>() * 16 + r.carry;
            assert!(used <= total && total - used <= 240);
        }
    }
}
#[test]
fn pulse_selection_preserves_weight_and_mask() {
    for (n, k, blocks) in [
        (16, 11, 16),
        (32, 3, 1),
        (8, 4, 2),
        (12, 1, 4),
        (144, 2, 8),
        (2, 128, 1),
    ] {
        for spread in 0..=3 {
            let mut input: Vec<i16> = (0..n)
                .map(|i| ((i * 13771 + 19) % 12000) as i16 - 6000)
                .collect();
            let mut counts = vec![0; n];
            let mask = pulses::select(&mut input, k, spread, blocks, &mut counts).unwrap();
            assert_eq!(
                counts
                    .iter()
                    .map(|v| v.unsigned_abs() as usize)
                    .sum::<usize>(),
                k
            );
            for (i, block) in counts.chunks_exact(n / blocks).enumerate() {
                assert_eq!(mask & (1 << i) != 0, block.iter().any(|&v| v != 0));
            }
        }
    }
}

#[test]
fn independent_and_correlated_channels() {
    use ssc_native::allocation::dual_stereo;
    let mut planes = [[0; 864]; 2];
    assert!(!dual_stereo(&planes));
    planes[0][..160].fill(4000);
    assert!(dual_stereo(&planes));
    planes[1][..160].fill(-4000);
    assert!(!dual_stereo(&planes));
    planes[1][..160].fill(4000);
    planes[0][160..].fill(i16::MIN);
    assert!(!dual_stereo(&planes));
}

#[test]
fn reserve_short_block_flag_only_when_it_fits() {
    use ssc_native::allocation::remaining;
    assert_eq!(remaining(1, 24, true), Some((39, false)));
    assert_eq!(remaining(1, 23, true), Some((32, true)));
    assert_eq!(remaining(1, 23, false), Some((40, false)));
    assert_eq!(remaining(usize::MAX, 1, false), None);
}

#[test]
fn trim_tracks_stereo_correlation_and_slope() {
    use ssc_native::allocation::trim;
    let silence = [[0; 864]; 2];
    assert_eq!(trim(&silence, &[0; 44], 22, false), Some(5));
    assert_eq!(trim(&silence, &[0; 44], 22, true), Some(4));
    assert_eq!(trim(&silence, &[0; 44], 1, false), None);
    let correlated = [[5793; 864]; 2];
    assert_eq!(trim(&correlated, &[0; 44], 22, false), Some(1));
    let rising = core::array::from_fn(|i| (i % 22) as i16 * 512);
    assert_eq!(trim(&silence, &rising, 22, false), Some(3));
    assert_eq!(trim(&silence, &rising.map(|x| -x), 22, false), Some(7));
}
