//! Compare the native PCM-to-allocation pipeline at the band coder.
use super::{Encoder, State};
use crate::native::{analysis, energy, frame};
use std::cell::RefCell;

struct Check {
    prefix: frame::PrefixState,
    energy: [i16; 44],
    previous_coded: usize,
    sequence: u8,
    pending: Option<Pending>,
}
impl Default for Check {
    fn default() -> Self {
        Self {
            prefix: frame::PrefixState::default(),
            energy: [0; 44],
            previous_coded: 0,
            sequence: 0,
            pending: None,
        }
    }
}
struct Pending {
    data: frame::Prepared,
    bytes: Vec<u8>,
    writer: State,
    silent: bool,
}

thread_local! {
    static CHECK: RefCell<Check> = RefCell::new(Check::default());
}

pub fn prepare(input: &analysis::Frame, rate: u32) {
    CHECK.with_borrow_mut(|c| {
        assert!(c.pending.is_none());
        let mut bytes = vec![0; frame::payload_bytes(rate).unwrap()];
        let mut writer = Encoder::new(&mut bytes);
        let data = c
            .prefix
            .prepare(
                input,
                frame::Prior {
                    rate,
                    sequence: c.sequence,
                    previous_coded: c.previous_coded,
                    energy: &mut c.energy,
                },
                &mut writer,
            )
            .unwrap();
        let writer = State::store(std::ptr::null_mut(), writer);
        c.pending = Some(Pending {
            data,
            bytes,
            writer,
            silent: input.silent,
        });
    });
}

pub fn fine(history: &[i16], residual: &[i16]) {
    CHECK.with_borrow(|c| {
        let pending = c.pending.as_ref().unwrap();
        assert_eq!(c.energy, history, "fine energy frame {}", c.sequence);
        assert_eq!(
            pending.data.residual, residual,
            "fine residual frame {}",
            c.sequence
        );
    });
}

#[allow(clippy::too_many_arguments)]
pub fn compare(
    writer: &Encoder<'_>,
    channels: &[[i16; 864]; 2],
    amplitudes: &[i32; 44],
    budgets: &[i32; 22],
    end: i32,
    blocks: i32,
    spread: i32,
    dual: i32,
    intensity: i32,
    resolution: &[i32; 22],
    total: i32,
    balance: i32,
    coded: i32,
) {
    CHECK.with_borrow(|c| {
        let pending = c.pending.as_ref().unwrap();
        let p = &pending.data;
        assert_eq!(p.end as i32, end);
        assert_eq!(if p.short { 8 } else { 0 }, blocks);
        assert_eq!(p.spread as i32, spread, "spread frame {}", c.sequence);
        assert_eq!(p.allocation.dual, dual != 0);
        assert_eq!(p.allocation.intensity, intensity);
        assert_eq!(p.allocation.coded as i32, coded);
        assert_eq!(p.allocation.carry, balance);
        assert_eq!(p.band_budget, total);
        assert_eq!(p.allocation.pulses, *budgets);
        assert_eq!(p.resolution.map(i32::from), *resolution);
        assert_eq!(p.amplitudes, *amplitudes);
        for (a, b) in p.normalized.iter().zip(channels) {
            assert_eq!(a[..816], b[..816]);
        }
        let mut expected = pending.writer;
        let actual = State::store(
            std::ptr::null_mut(),
            writer.trial(&mut vec![0; writer.buf.len()]).unwrap(),
        );
        expected.data = std::ptr::null_mut();
        assert_eq!(
            expected, actual,
            "allocation range state frame {}",
            c.sequence
        );
        assert_eq!(pending.bytes, writer.buf, "allocation range bytes");
    });
}

pub fn finalise(
    writer: &Encoder<'_>,
    reference: &[i16],
    bits: &[u32],
    priorities: &[i32],
    budget: u32,
) {
    CHECK.with_borrow_mut(|c| {
        let pending = c.pending.take().unwrap();
        let prepared = pending.data;
        assert_eq!(prepared.allocation.fine.map(|x| x as u32), bits);
        assert_eq!(prepared.allocation.priority, priorities);
        let mut storage = vec![0; writer.buf.len()];
        let mut trial = writer.trial(&mut storage).unwrap();
        energy::finalise(
            &mut trial,
            &mut c.energy,
            &prepared.residual,
            bits,
            priorities,
            budget,
        )
        .unwrap();
        assert_eq!(c.energy, reference);
        let coded = prepared.allocation.coded;
        c.previous_coded = if c.previous_coded == 0 {
            coded
        } else {
            coded.clamp(c.previous_coded - 1, c.previous_coded + 1)
        };
        if pending.silent {
            c.energy.fill(-28672);
        }
        c.sequence = c.sequence.wrapping_add(1);
    });
}
