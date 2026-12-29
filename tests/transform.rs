use ssc_native::transform::*;
#[test]
fn impulse_is_flat() {
    for n in [54, 432] {
        let mut input = vec![[0, 0]; n];
        let mut out = input.clone();
        input[0] = [n as i32 * 4096, 0];
        fft(&input, &mut out).unwrap();
        assert!(out.iter().all(|x| *x == [4096, 0]));
    }
}
#[test]
fn complex_tone_selects_positive_bin() {
    for n in [54, 432] {
        let input: Vec<_> = (0..n)
            .map(|j| {
                let t = std::f64::consts::TAU * 5. * j as f64 / n as f64;
                [
                    (t.cos() * 1e6).round() as i32,
                    (t.sin() * 1e6).round() as i32,
                ]
            })
            .collect();
        let mut out = vec![[0, 0]; n];
        fft(&input, &mut out).unwrap();
        for (i, [x, y]) in out.into_iter().enumerate() {
            assert!((x - if i == 5 { 1000000 } else { 0 }).abs() <= 4 && y.abs() <= 4);
        }
    }
}
#[test]
fn short_mode_preserves_adjacent_channels() {
    let input: Vec<_> = (0..216).map(|i| i * 7919).collect();
    let mut interleaved = [-1; 864];
    let mut flat = [0; 108];
    mdct(&input, &mut flat, 1).unwrap();
    mdct(&input, &mut interleaved[7..], 8).unwrap();
    for (idx, v) in interleaved.iter().enumerate() {
        assert_eq!(*v, if idx % 8 == 7 { flat[idx / 8] } else { -1 });
    }
}
#[test]
fn checked_layouts() {
    assert_eq!(fft(&[[0, 0]; 54], &mut [[0, 0]; 53]), Err(Error::Length));
    assert_eq!(
        mdct(&[0; 216], &mut [0; 108], usize::MAX),
        Err(Error::Stride)
    );
    assert_eq!(mdct(&[0; 972], &mut [0; 863], 1), Err(Error::Stride));
    assert_eq!(haar(&mut [0; 4], 0), Err(Error::Stride));
}
#[test]
fn haar_interleaves() {
    let mut data = [4, -4, 8, -8];
    haar(&mut data, 2).unwrap();
    assert_eq!(data, [7, -9, -3, 3]);
}
