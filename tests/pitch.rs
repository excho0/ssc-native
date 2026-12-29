use ssc_native::pitch::*;

#[test]
fn silent_and_tail() {
    let mut x = [0; 944];
    assert_eq!(autocorrelation(&x), ([1 << 28, 0, 0, 0, 0], -28));
    x[943] = 1;
    x[939] = -2;
    assert_eq!(autocorrelation(&x), ([6 << 26, 0, 0, 0, -2 << 26], -26));
}

#[test]
fn complete_groups_only() {
    let mut out = [-1; 7];
    let x = [1, 0, 0, 0, 0, 0, 0, 0, 32767];
    let y = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    assert_eq!(search_correlations(&x, &y[..10], &mut out), None);
    assert_eq!(out, [-1; 7]);
    assert_eq!(search_correlations(&x, &y, &mut out), Some(4));
    assert_eq!(out, [1, 2, 3, 4, -1, -1, -1]);
}

#[test]
fn signed_wrapping_accumulation() {
    let x = [i16::MIN; 940];
    let y = [i16::MIN; 944];
    assert_eq!(five_lags(&x, &y), [0; 5]);
    let mut out = [1; 4];
    assert_eq!(search_correlations(&x, &y, &mut out), Some(1));
    assert_eq!(out, [0; 4]);
}

#[test]
fn prediction_and_stereo_symmetry() {
    assert_eq!(lpc([0; 5]), [0; 4]);
    assert_eq!(lpc([1 << 28, 0, 0, 0, 0]), [0; 4]);
    assert_eq!(downsample(&[[0; 1888]; 2]), [0; 944]);
    let mut planes = [[0; 1888]; 2];
    planes[0][4] = 1 << 22;
    planes[1][1887] = -(1 << 22);
    let first = downsample(&planes);
    planes.swap(0, 1);
    assert_eq!(first, downsample(&planes));
    assert!(first[2] > 0);
    assert!(first[943] < 0);
}

#[test]
fn gain_hysteresis_and_budget() {
    let previous = Estimate {
        period: 120,
        gain: 15360,
    };
    assert_eq!(threshold(previous, 120, 35), 6554);
    assert_eq!(threshold(previous, 90, 24), 16385);
    assert_eq!(threshold(previous, 90, 25), 13108);
    assert_eq!(quantize(15360, 6554, 6553), None);
    assert_eq!(quantize(15360, 6554, 18636), Some((4, 15360)));
    assert_eq!(quantize(15360, 6554, 18637), Some((5, 18432)));
    assert_eq!(quantize(0, 6554, 32767), Some((7, 24576)));
}

#[test]
fn comb_preserves_bypass_and_rejects_missing_history() {
    let plane = core::array::from_fn(|i| i as i32 - 900);
    let bypass = Estimate::default();
    assert_eq!(comb(&plane, bypass, bypass).unwrap(), plane[1024..]);
    for period in [14, 1023] {
        assert!(
            comb(
                &plane,
                bypass,
                Estimate {
                    period,
                    gain: -3072
                }
            )
            .is_none()
        );
    }
    let fading = comb(
        &plane,
        Estimate {
            period: 1022,
            gain: -12288,
        },
        bypass,
    )
    .unwrap();
    assert_ne!(fading[0], plane[1024]);
    assert_eq!(fading[108..], plane[1132..]);
}

#[test]
fn silence_and_offset_bounds() {
    let data = [0; 944];
    assert_eq!(Search::default().offset(&data), 0);
    for offset in [-1, 978] {
        assert!(refine(&data, offset, Estimate::default()).is_none());
    }
    assert_eq!(
        refine(&data, 0, Estimate::default()),
        Some(Estimate {
            period: 1022,
            gain: 0
        })
    );
}
