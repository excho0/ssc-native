use ssc_native::frontend::*;

#[test]
fn power_decimates_stereo_and_truncates() {
    let mut block = [0; 128];
    block[1] = 1024;
    block[2] = 8388607;
    block[64] = -1024;
    assert_eq!(power(&block), Some(1));
    assert_eq!(power(&block[..63]), None);
    assert_eq!(power(&[]), Some(0));
}
#[test]
fn threshold_edges() {
    for (rate, low, mid, high) in [
        (96000, 30320, 30320, 30400),
        (128000, 30140, 30140, 30900),
        (192000, 29725, 30387, 31380),
    ] {
        for (f, g) in [
            (16383, 32768),
            (16384, low),
            (52427, low),
            (52428, mid),
            (58981, mid),
            (58982, high),
        ] {
            assert_eq!(limit_gain(f, 65536, rate), g);
        }
    }
}
#[test]
fn stereo_ramp_and_release() {
    let mut limiter = Limiter::default();
    let mut block = [0; 216];
    block[..24].fill(8000000);
    let before = block;
    limiter.apply(&mut block, 4000000).unwrap();
    assert_eq!(block, before);
    block[24] = 8000000;
    limiter.apply(&mut block, 4000000).unwrap();
    assert_eq!(block[0], 8000000);
    assert_eq!(block[2], block[3]);
    assert!(block[24] < block[2]);
    assert_eq!(limiter.history(), [1 << 21; 3]);
    block.fill(2000000);
    limiter.apply(&mut block, 4000000).unwrap();
    assert_eq!(block, [1000000; 216]);
    assert!(limiter.history()[0] > 1 << 21);
}
#[test]
fn rate_specific_analysis_and_rejection() {
    let mut frame = [0; 1728];
    for group in frame.chunks_exact_mut(64) {
        group[..2].fill(8388607);
    }
    let mut a = Frontend::default();
    let mut b = Frontend::default();
    assert_eq!(a.process(&mut frame, 1), None);
    frame[1727] = 8388608;
    assert_eq!(a.process(&mut frame, 192000), None);
    frame[1727] = 0;
    let mut other = frame;
    assert_eq!(a.process(&mut frame, 192000), Some(29725 << 8));
    assert_eq!(b.process(&mut other, 256000), Some(32768 << 8));
}
