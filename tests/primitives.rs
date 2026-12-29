use ssc_native::*;
#[test]
fn tag_table_and_fallback() {
    for (rate, tag) in RATES.into_iter().zip([
        0xf0, 0xf1, 0xf2, 0xe6, 0xf3, 0xf4, 0xe5, 0xf6, 0xe0, 0xe1, 0xf5, 0xe2, 0xe3, 0xe4,
    ]) {
        assert_eq!(rate_tag(rate), tag);
    }
    assert_eq!(rate_tag(123), 0xf3);
}
#[test]
fn prefix_sequence_wrap_and_flags() {
    assert_eq!(frame_header(192000, 16, 1, false), [0xff, 0xee, 1, 0xf3]);
    assert_eq!(
        frame_header(229000, 0xab, 0xfd, true),
        [0xff, 0xea, 0xb1, 0xf4]
    );
}
#[test]
fn patch_preserves_other_fields() {
    let mut h = [7, 8, 9, 10];
    patch_header(&mut h, 42, 255, false);
    assert_eq!(h, [7, 8, 9, 42]);
    patch_header(&mut h, 10, 255, true);
    assert_eq!(h, [7, 239, 9, 10]);
}
#[test]
fn multiply_rounds_down() {
    assert_eq!(mul_high(-1, 1), -1);
    assert_eq!(mul_high(i32::MIN, i32::MIN), 1 << 30);
    assert_eq!(mul_high(i32::MAX, i32::MIN), -(1 << 30));
}
#[test]
fn threshold_edges() {
    let b = [(10, 2), (20, 1)];
    for (x, prev, want) in [
        (11, 0, 0),
        (12, 0, 1),
        (9, 1, 1),
        (8, 1, 0),
        (20, 1, 1),
        (21, 1, 2),
        (19, 2, 1),
        (30, 0, 2),
    ] {
        assert_eq!(hysteresis(x, &b, prev), Some(want));
    }
    assert_eq!(hysteresis(0, &b, 3), None);
    assert_eq!(hysteresis(0, &[], 0), Some(0));
}
#[test]
fn fractional_bit_accounting() {
    assert_eq!(tell_frac(33, 0x80000000), Some(8));
    assert_eq!(tell_frac(33, 0x40000000), Some(16));
    assert_eq!(tell_frac(33, 0x7fffffff), Some(9));
    assert_eq!(tell_frac(33, 0), None);
    assert_eq!(tell_frac(33, 32767), None);
}
