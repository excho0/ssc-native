//! Replay time/frequency coding from the post-energy state. Verify the
//! range writer at the spread symbol or next budget check.
use super::{Encoder, State};
use crate::native::time_frequency::Decision;
use std::cell::{Cell, RefCell};

thread_local! {
    pub(super) static UHQ: Cell<bool>=const{Cell::new(false)};
    pub(super) static PLANE: Cell<[i16;864]>=const{Cell::new([0;864])};
    static EXPECTED: RefCell<Option<(State,Vec<u8>)>>=const{RefCell::new(None)};
    static CHECKED:Cell<bool>=const{Cell::new(false)};
    static CHANGES:Cell<Option<[i8;22]>>=const{Cell::new(None)};
}

pub(super) fn predict(writer: &Encoder<'_>, short: bool) {
    let mut storage = vec![0; writer.buf.len()];
    let mut trial = writer.trial(&mut storage).unwrap();
    let choice = Decision::analyze(&PLANE.get(), short, UHQ.get(), writer.buf.len());
    assert!(
        CHANGES
            .replace(Some(choice.encode(&mut trial).unwrap()))
            .is_none()
    );
    let state = State::store(std::ptr::null_mut(), trial);
    assert!(EXPECTED.replace(Some((state, storage))).is_none());
}

pub(super) unsafe fn compare(p: super::P) {
    let Some((mut expected, bytes)) = EXPECTED.take() else {
        return;
    };
    let state = unsafe { p.read_unaligned() };
    let mut snapshot = state;
    let writer = unsafe { snapshot.restore() };

    expected.data = state.data;
    assert_eq!(expected, state, "time-frequency range state");
    assert_eq!(bytes, writer.buf, "time-frequency bytes");
    assert!(!CHECKED.replace(true));
}

pub(super) fn verified() {
    assert!(CHECKED.replace(false));
    assert!(CHANGES.get().is_none());
}

// Known Fold6 ABI. Forward all inputs unchanged after checking the 22
// signed resolution changes passed into shape coding.
pub(crate) type Quantize = unsafe extern "C" fn(
    *const i32,
    i32,
    *mut i16,
    *mut u8,
    *const i32,
    *const i32,
    i32,
    i32,
    i32,
    i32,
    *const i32,
    i32,
    i32,
    *mut std::ffi::c_void,
    i32,
    *mut u32,
    i32,
);
pub(crate) static ORIGINAL: std::sync::OnceLock<Quantize> = std::sync::OnceLock::new();

#[unsafe(no_mangle)]
unsafe extern "C" fn ssc_quant_all_bands(
    mode: *const i32,
    end: i32,
    channels: *mut i16,
    masks: *mut u8,
    energies: *const i32,
    budgets: *const i32,
    short_blocks: i32,
    spread: i32,
    dual: i32,
    intensity: i32,
    resolution: *const i32,
    total: i32,
    balance: i32,
    writer: *mut std::ffi::c_void,
    coded: i32,
    seed: *mut u32,
    encode: i32,
) {
    let prediction = CHANGES.take().expect("missing TF levels");
    // SAFETY: the original caller supplies all 22 entries, including the
    // repeated or zero entries above the last coded band.
    assert_eq!(prediction.map(i32::from), unsafe {
        resolution.cast::<[i32; 22]>().read()
    });
    let mut scratch = [0; 4096];
    let (expected, expected_masks, planes) = unsafe {
        let mut state = writer.cast::<State>().read_unaligned();
        let mut trial = state.restore().trial(&mut scratch).unwrap();
        let mut planes = channels.cast::<[[i16; 864]; 2]>().read();
        let mut limits = [0; 22];
        assert!((1..=22).contains(&end));
        std::ptr::copy_nonoverlapping(budgets, limits.as_mut_ptr(), end as usize);
        let params = crate::native::shapes::Shapes {
            end: end as usize,
            coded: coded as usize,
            intensity: intensity as usize,
            dual: dual != 0,
            short: short_blocks != 0,
            spread: spread as usize,
            balance,
            total,
            budgets: &limits,
            tf: &prediction,
            amplitudes: &*energies.cast::<[i32; 44]>(),
        };
        let mask = params.encode(&mut trial, &mut planes).unwrap();
        (State::store(state.data, trial), mask, planes)
    };
    unsafe {
        let mut state = writer.cast::<State>().read_unaligned();
        super::frame_check::compare(
            &state.restore(),
            &*channels.cast::<[[i16; 864]; 2]>(),
            &*energies.cast::<[i32; 44]>(),
            &*budgets.cast::<[i32; 22]>(),
            end,
            short_blocks,
            spread,
            dual,
            intensity,
            &*resolution.cast::<[i32; 22]>(),
            total,
            balance,
            coded,
        );
    }
    let original = ORIGINAL.get().expect("unbound band quantizer");
    unsafe {
        original(
            mode,
            end,
            channels,
            masks,
            energies,
            budgets,
            short_blocks,
            spread,
            dual,
            intensity,
            resolution,
            total,
            balance,
            writer,
            coded,
            seed,
            encode,
        );
    }

    unsafe {
        let mut actual = writer.cast::<State>().read_unaligned();
        let reference = channels.cast::<[[i16; 864]; 2]>().read();
        for i in 0..end as usize {
            let bounds = crate::native::mode::EDGES;
            for ch in 0..2 {
                let m = masks.add(2 * i + ch).read();
                assert_eq!(
                    m, expected_masks[i][ch],
                    "mask band {i} ch {ch} dual {dual} intensity {intensity} short {short_blocks} coded {coded}"
                );
                for j in bounds[i] as usize * 8..bounds[i + 1] as usize * 8 {
                    assert_eq!(
                        reference[ch][j], planes[ch][j],
                        "coefficient band {i} ch {ch} bin {j} dual {dual} intensity {intensity} short {short_blocks} coded {coded}"
                    );
                }
            }
        }
        assert_eq!(actual, expected);
        let data = actual.restore();
        assert_eq!(data.buf, &scratch[..data.buf.len()]);
    }
}
