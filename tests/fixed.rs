use ssc_native::fixed::*;
#[test]
fn roots_at_limits() {
    assert_eq!(sqrt(0), 0);
    assert_eq!(sqrt(1 << 30), 32767);
    assert_eq!(sqrt(u32::MAX), 32767);
    for x in 1..65536u32 {
        let exact = x.isqrt();
        assert!(sqrt(x).abs_diff(exact) <= 1);
    }
}
#[test]
fn amplitude_floor_and_symmetry() {
    assert_eq!(band_amplitude(&[0; 64]), 1);
    assert_eq!(band_amplitude(&[4096, 0]), band_amplitude(&[-4096, 0]));
    assert_eq!(reciprocal(0), None);
    assert_eq!(reciprocal(-2), None);
}
#[test]
fn normalize_layout_and_sign() {
    let mut out = [0; 3];
    let x = [1024, 0, -1024];
    normalize(&x, &mut out, band_amplitude(&x)).unwrap();
    assert!(out[0] > 0 && out[1] == 0 && out[2] < 0);
    assert!((i32::from(out[0]) + i32::from(out[2])).abs() <= 1);
    assert_eq!(normalize(&x, &mut out, 0), None);
    assert_eq!(normalize(&x, &mut out[..1], 1), None);
}
