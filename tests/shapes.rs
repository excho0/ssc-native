use ssc_native::{
    entropy::{Encoder, Error},
    shapes::Shapes,
};

fn frame() -> Shapes<'static> {
    Shapes {
        end: 22,
        coded: 22,
        intensity: 22,
        dual: false,
        short: false,
        spread: 2,
        balance: 0,
        total: 16384,
        budgets: &[600; 22],
        tf: &[0; 22],
        amplitudes: &[16384; 44],
    }
}
#[test]
fn equal_channels_share_masks() {
    let mut data = [[0; 864]; 2];
    for channel in &mut data {
        for &edge in &ssc_native::mode::EDGES[..22] {
            channel[edge as usize * 8] = 16384;
        }
    }
    let mut bytes = [0; 256];
    let mut writer = Encoder::new(&mut bytes);
    let mask = frame().encode(&mut writer, &mut data).unwrap();
    assert!(mask.iter().all(|m| m[0] == m[1]));
    assert!(writer.tell() > 1);
    writer.finish().unwrap();
}
#[test]
fn uncoded_bands_do_not_emit_symbols() {
    let mut params = frame();
    params.coded = 0;
    params.intensity = 0;
    params.budgets = &[0; 22];
    let mut data = [[0; 864]; 2];
    let mut bytes = [0; 8];
    let mut writer = Encoder::new(&mut bytes);
    let start = writer.tell_frac();
    params.encode(&mut writer, &mut data).unwrap();
    assert_eq!(start, writer.tell_frac());
    params.end = 23;
    assert_eq!(
        params.encode(&mut writer, &mut data),
        Err(Error::InvalidSymbol)
    );
}
