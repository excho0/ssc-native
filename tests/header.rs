use ssc_native::header::*;
#[test]
fn strict_threshold_and_priority() {
    let mut a = [[0; 4]; 2];
    a[0][0] = i32::MAX;
    a[1][1] = 30001;
    assert_eq!(extension(&a), 0);
    a[0][1] = 1;
    assert_eq!(extension(&a), 1);
    a[1][2] = 30002;
    assert_eq!(extension(&a), 2);
    a[0][3] = 15001;
    a[1][3] = 15001;
    assert_eq!(extension(&a), 3);
    assert_eq!(
        stereo_header(192000, 19, &a),
        Some([0xff, 0xee, 0x3d, 0xf3])
    );
    assert_eq!(
        stereo_header(328000, 19, &a),
        Some([0xff, 0xee, 0x31, 0xf5])
    );
}
#[test]
fn subband_boundaries() {
    let mut data = [0; 1728];
    for i in [HIGH_START - 1, HIGH_END, CHANNEL + HIGH_END] {
        data[i] = 1 << 20;
    }
    assert_eq!(upper_bands(&data), Some([[1; 4]; 2]));
    for (idx, flag) in [(708, 1), (744, 2), (780, 3)] {
        data[CHANNEL + idx] = 1 << 20;
        assert_eq!(extension(&upper_bands(&data).unwrap()), flag);
    }
    assert!(upper_bands(&data[..CHANNEL]).is_none());
}
