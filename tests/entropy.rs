use ssc_native::entropy::{Encoder, Error::*};

#[test]
fn empty_is_zero_padded() {
    let mut b = [255; 8];
    let e = Encoder::new(&mut b);
    assert_eq!((e.tell(), e.tell_frac()), (1, 8));
    assert_eq!(e.finish(), Ok(&[0; 8][..]));
}
#[test]
fn aligned_symbols_and_reverse_tail() {
    let mut buf = [0xff; 10];
    let mut e = Encoder::new(&mut buf);
    for i in [0x41, 0xff, 0xff, 0x57] {
        e.uint(i, 256).unwrap();
    }
    e.raw(0x1234, 16).unwrap();
    assert_eq!(e.tell(), 49);
    assert_eq!(
        e.finish().unwrap(),
        [0x41, 255, 255, 0x57, 0, 0, 0, 0, 0x12, 0x34]
    );
}
#[test]
fn shared_last_byte() {
    let mut b = [0];
    let mut e = Encoder::new(&mut b);
    e.binary(5, 6, 3).unwrap();
    e.raw(0x13, 5).unwrap();
    assert_eq!(e.finish().unwrap(), [0xb3]);
    let mut e = Encoder::new(&mut b);
    e.binary(5, 6, 3).unwrap();
    e.raw(1, 6).unwrap();
    assert_eq!(e.finish(), Err(NoSpace));
}
#[test]
fn move_tail_on_shrink() {
    let mut b = [0; 12];
    let mut e = Encoder::new(&mut b);
    for n in 1..=6 {
        e.raw(n, 8).unwrap();
    }
    e.shrink(7).unwrap();
    assert_eq!(e.finish().unwrap(), [0, 6, 5, 4, 3, 2, 1]);
}
#[test]
fn patch_before_during_and_after_carry() {
    for n in 0..=5 {
        let mut buf = [0; 8];
        let mut e = Encoder::new(&mut buf);
        e.binary(0, 1, 4).unwrap();
        for _ in 0..n {
            e.uint(0, 256).unwrap();
        }
        e.patch(13, 4).unwrap();
        assert_eq!(e.finish().unwrap()[0], 0xd0);
    }
}
#[test]
fn bounded_inputs() {
    let mut buf = [0; 3];
    let mut e = Encoder::new(&mut buf);
    assert_eq!(e.interval(1, 1, 1), Err(InvalidSymbol));
    assert_eq!(e.binary(0, 1, 32), Err(InvalidSymbol));
    assert_eq!(e.raw(32, 5), Err(InvalidSymbol));
    assert_eq!(e.uint(2, 2), Err(InvalidSymbol));
    assert_eq!(e.patch(3, 2), Err(UnreservedPrefix));
    assert_eq!(e.shrink(4), Err(NoSpace));
    assert_eq!(e.icdf(2, &[1, 0], 1), Err(InvalidSymbol));
    assert_eq!(e.bit_logp(false, 0), Err(InvalidSymbol));
    assert_eq!(e.laplace(i32::MIN, 32736, 5000), Ok(-16));
}
#[test]
fn icdf_matches_uniform_and_log_probability() {
    for i in 0..2 {
        let mut a = [0; 1];
        let mut b = [0; 1];
        let mut c = [0; 1];
        let mut x = Encoder::new(&mut a);
        let mut y = Encoder::new(&mut b);
        let mut z = Encoder::new(&mut c);
        x.icdf(i, &[128, 0], 8).unwrap();
        y.uint(i as u32, 2).unwrap();
        z.bit_logp(i == 1, 1).unwrap();
        assert_eq!(x.finish().unwrap(), [128 * i as u8]);
        assert_eq!(y.finish().unwrap(), z.finish().unwrap());
        assert_eq!(a, b);
    }
}
