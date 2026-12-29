//! Compare the standalone boost pass with the reference frame loop.
use super::{Encoder, State};
use crate::native::boosts::Analysis;
use std::cell::RefCell;

struct Check {
    long: [i16; 44],
    current: [i16; 44],
    history: [i16; 44],
    limits: Vec<i32>,
    short: bool,
    predicted: Option<(Vec<u8>, State)>,
    offsets: Option<[i32; 22]>,
}
thread_local! {
    static CHECK:RefCell<Check>=const{RefCell::new(Check {long:[0;44],current:[0;44],history:[0;44],limits:Vec::new(),short:false,predicted:None,offsets:None})};
}
pub fn logs(logs: [i16; 44], short: bool) {
    CHECK.with_borrow_mut(|c| {
        if !short {
            c.long = logs;
        }
        c.current = logs;
        c.short = short;
    });
}
pub fn coarse(history: [i16; 44], limits: &[i32]) {
    CHECK.with_borrow_mut(|c| {
        c.history = history;
        c.limits = limits.to_vec();
    });
}
pub fn predict(writer: &Encoder<'_>) {
    CHECK.with_borrow_mut(|c| {
        if c.limits.is_empty() {
            return;
        }
        let analysis = Analysis {
            long: &c.long,
            current: &c.current,
            history: &c.history,
            short: c.short,
        };
        let mut storage = vec![0; writer.buf.len()];
        let mut trial = writer.trial(&mut storage).unwrap();
        let result = analysis.encode(&mut trial, &c.limits).unwrap();
        let send_trim = crate::native::allocation::trim_fits(&trial, result.reserved);
        super::TRIM_EXPECTED.set(send_trim);
        c.limits.clear();
        c.offsets = Some(result.offsets);
        let state = State::store(std::ptr::null_mut(), trial);
        c.predicted = Some((storage, state));
    });
}
pub fn verify(writer: &Encoder<'_>) {
    CHECK.with_borrow_mut(|c| {
        let Some((bytes, expected)) = c.predicted.take() else {
            return;
        };
        let check = (
            expected.range,
            expected.low,
            expected.total,
            expected.head,
            expected.pending,
            expected.deferred,
        );
        assert_eq!(
            check,
            (
                writer.range,
                writer.low,
                writer.total,
                writer.head as u32,
                writer.pending.map_or(-1, i32::from),
                writer.deferred as u32
            ),
            "long {:?} current {:?} short {} offsets {:?}",
            c.long,
            c.current,
            c.short,
            c.offsets
        );
        assert_eq!(&bytes[..writer.head], &writer.buf[..writer.head]);
    });
}
pub fn offsets(reference: &[i32]) -> [i32; 22] {
    CHECK.with_borrow_mut(|c| {
        assert!(c.predicted.is_none());
        let result = c.offsets.take().unwrap();
        assert_eq!(reference, &result[..reference.len()]);
        result
    })
}
