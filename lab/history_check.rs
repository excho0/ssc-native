//! Verify native frame-end updates against the known reference ABI.
use crate::native::history::{FrameEnd, History};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
};

thread_local! {
    static EXPECTED: RefCell<History> = RefCell::new(History::default());
    static STATE: Cell<*mut u8> = const { Cell::new(std::ptr::null_mut()) };
    static OMITTED: Cell<*const i32> = const { Cell::new(std::ptr::null()) };
    static CODED: Cell<usize> = const { Cell::new(0) };
    static END: Cell<usize> = const { Cell::new(0) };
}

pub fn start(state: *mut c_void, omitted: *const i32) {
    STATE.set(state.cast());
    OMITTED.set(omitted);
    verify();
}

pub fn allocation(previous: i32, coded: usize, end: usize) {
    EXPECTED.with_borrow(|history| assert_eq!(history.previous_coded, previous as usize));
    CODED.set(coded);
    END.set(end);
}

pub fn before_coarse(energy: &[i16; 44]) {
    EXPECTED.with_borrow(|history| assert_eq!(&history.energy, energy));
}

pub fn finalise(energy: &[i16], active: usize) {
    assert_eq!(energy.len(), 44);
    assert_eq!(active, END.get());
    EXPECTED.with_borrow_mut(|history| history.energy.copy_from_slice(energy));
}

pub fn complete(silent: bool, short: bool, tell: u32, budget: u32, range: u32) {
    EXPECTED.with_borrow_mut(|history| {
        history
            .complete(FrameEnd {
                coded: CODED.get(),
                end: END.get(),
                silent,
                short,
                pre_analysis_bits: tell,
                budget_bits: budget,
                range,
            })
            .unwrap()
    });
}

pub fn verify() {
    let state = STATE.get();
    assert!(!state.is_null());
    // These offsets follow the known Fold6 stereo state layout. The encoder
    // pointer remains valid for the entire reference stream.
    unsafe {
        let modes = state.cast::<*const i32>().read();
        assert_eq!(modes.add(1).read(), 108);
        assert_eq!(modes.add(2).read(), 22);
        let history_ptr = state.add(224 + 4 * 2 * (1024 + 108)).cast::<[i16; 44]>();
        let actual = History {
            energy: history_ptr.read(),
            older: history_ptr.add(1).read(),
            previous_coded: state.add(44).cast::<u32>().read() as usize,
            transient_count: state.add(64).cast::<u32>().read(),
            omitted: OMITTED.get().read() as usize,
            range: state.add(28).cast::<u32>().read(),
            sequence: state.add(140).cast::<u16>().read() as u8,
        };
        EXPECTED.with_borrow(|expected| assert_eq!(*expected, actual));
    }
}
