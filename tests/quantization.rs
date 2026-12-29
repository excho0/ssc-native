use ssc_native::{
    energy,
    entropy::{Encoder, Error},
    pulses,
};
use std::collections::BTreeSet;
fn enumerate(v: &mut [i32], pos: usize, k: i32, indices: &mut BTreeSet<u32>) {
    if pos == v.len() {
        if k == 0 {
            assert!(indices.insert(pulses::rank(v).unwrap().0));
        }
        return;
    }
    for x in -k..=k {
        v[pos] = x;
        enumerate(v, pos + 1, k - x.abs(), indices);
    }
}
#[test]
fn signed_pulse_ranks_form_bijections() {
    for n in 2..=7 {
        for k in 1..=6 {
            let mut seen = BTreeSet::new();
            enumerate(&mut vec![0; n], 0, k, &mut seen);
            let count = pulses::alphabet(n, k as usize).unwrap();
            assert_eq!(seen.len(), count as usize);
            assert_eq!(seen.last(), Some(&(count - 1)));
        }
    }
}
#[test]
fn pulse_edges() {
    assert_eq!(pulses::rank(&[1, 0, 0]), Ok((0, 6)));
    assert_eq!(pulses::rank(&[0, -1, 0]), Ok((4, 6)));
    assert_eq!(pulses::rank(&[0, 0]), Err(Error::InvalidSymbol));
    assert_eq!(pulses::rank(&[i32::MIN, 0]), Err(Error::InvalidSymbol));
    assert_eq!(pulses::alphabet(16, 16), Err(Error::InvalidSymbol));
}
#[test]
fn fine_energy_keeps_sum() {
    let mut storage = [0; 4];
    let mut enc = Encoder::new(&mut storage);
    let mut e = [100i16; 6];
    let mut r = [-512, 45, 800, 0, -300, 23];
    let before = r;
    energy::fine(&mut enc, &mut e, &mut r, &[1, 0, 2]).unwrap();
    assert_eq!(e, [-156, 100, 484, 356, 100, 228]);
    for i in 0..6 {
        assert_eq!(e[i] + r[i], before[i] + 100);
    }
    assert_eq!(enc.tell(), 7);
}
#[test]
fn second_pass_prioritizes_whole_stereo_pairs() {
    let mut storage = [0; 4];
    let mut enc = Encoder::new(&mut storage);
    let mut e = [0; 6];
    let r = [100, 10, -2, -1, 0, 1];
    let left = energy::finalise(&mut enc, &mut e, &r, &[0, 8, 1], &[1, 0, 0], 3).unwrap();
    assert_eq!(left, 1);
    assert_eq!(e, [0, 0, -128, 0, 0, 128]);
    assert_eq!(enc.finish().unwrap(), [0, 0, 0, 2]);
}

#[test]
fn coarse_zero_energy_prefers_prediction_unless_forced() {
    for forced in [false, true] {
        let mut storage = [0; 256];
        let mut writer = Encoder::new(&mut storage);
        let mut history = [0; 44];
        let mut residual = [1; 44];
        let mut delayed = 80;
        let params = energy::Coarse {
            current: &[0; 44],
            bands: 22,
            budget: 2048,
            available_bytes: 256,
            force_intra: forced,
        };
        assert_eq!(
            params.encode(&mut writer, &mut history, &mut residual, &mut delayed),
            Ok(forced)
        );
        assert_eq!(history, [0; 44]);
        assert_eq!(residual, [0; 44]);
        assert_eq!(delayed, if forced { 0 } else { 20 });
    }
}

#[test]
fn coarse_exhausted_budget_updates_only_active_bands() {
    let mut storage = [0; 16];
    let mut writer = Encoder::new(&mut storage);
    let initial = writer.tell_frac();
    let mut history = [0; 44];
    let mut residual = [42; 44];
    let mut delayed = 0;
    let mut params = energy::Coarse {
        current: &[0; 44],
        bands: 23,
        budget: 0,
        available_bytes: 0,
        force_intra: true,
    };
    assert_eq!(
        params.encode(&mut writer, &mut history, &mut residual, &mut delayed),
        Err(Error::InvalidSymbol)
    );
    params.bands = 1;
    assert_eq!(
        params.encode(&mut writer, &mut history, &mut residual, &mut delayed),
        Ok(false)
    );
    assert_eq!(initial, writer.tell_frac());
    for (h, r) in history.chunks_exact(22).zip(residual.chunks_exact(22)) {
        assert_eq!(h[0], -1024);
        assert_eq!(r[0], 1024);
        assert_eq!(h[1..], [0; 21]);
        assert_eq!(r[1..], [42; 21]);
    }
}
