//! Rust range writer inside the standalone test executable. The reference
//! encoder copies its C context during coding, so keep no external object map.
#[path = "boost_check.rs"]
mod boost_check;
#[path = "frame_check.rs"]
pub(crate) mod frame_check;
use crate::native::entropy::Encoder;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
pub static COMPLETED: AtomicUsize = AtomicUsize::new(0);
pub static SYMBOLS: AtomicUsize = AtomicUsize::new(0);

#[path = "time_frequency_check.rs"]
pub(crate) mod tf_check;

// The known encoder accesses exactly 52 bytes. Never borrow or overwrite
// trailing alignment padding that may be reused in its stack frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C, packed(4))]
struct State {
    data: *mut u8,
    size: u32,
    tail: u32,
    window: u32,
    used: u32,
    total: u32,
    head: u32,
    range: u32,
    low: u32,
    deferred: u32,
    pending: i32,
    error: i32,
}
const _: () = assert!(size_of::<State>() == 52);
impl State {
    fn store(data: *mut u8, e: Encoder<'_>) -> Self {
        Self {
            data,
            size: e.buf.len() as u32,
            tail: e.tail as u32,
            window: e.window,
            used: e.used,
            total: e.total,
            head: e.head as u32,
            range: e.range,
            low: e.low,
            deferred: e.deferred as u32,
            pending: e.pending.map_or(-1, i32::from),
            error: 0,
        }
    }
    // SAFETY: the single-threaded caller owns storage for the duration of
    // each call. No references may survive a return to the vendor library.
    unsafe fn restore(&mut self) -> Encoder<'_> {
        assert!(self.size <= 4096 && self.error == 0 && self.head + self.tail <= self.size);
        Encoder {
            buf: unsafe { std::slice::from_raw_parts_mut(self.data, self.size as usize) },
            head: self.head as usize,
            tail: self.tail as usize,
            window: self.window,
            used: self.used,
            total: self.total,
            range: self.range,
            low: self.low,
            deferred: self.deferred as usize,
            pending: u8::try_from(self.pending).ok(),
        }
    }
}
type P = *mut State;
// Called exclusively by the known ABI inside the offline process.
fn update(p: P, op: impl FnOnce(&mut Encoder<'_>) -> crate::native::entropy::Result<()>) {
    let mut state = unsafe { p.read_unaligned() };
    let data = state.data;
    let mut e = unsafe { state.restore() };
    op(&mut e).expect("range operation failed");
    if CHANNEL.get() == 0 {
        PREFIX.set(Some([e.range, e.low, e.total, e.window, e.used]));
    }
    unsafe {
        p.write_unaligned(State::store(data, e));
    }
    SYMBOLS.fetch_add(1, Relaxed);
}
#[unsafe(no_mangle)]
extern "C" fn ssc_ec_enc_init(p: P, data: *mut u8, size: u32) {
    assert!(size <= 4096);
    let buf = unsafe { std::slice::from_raw_parts_mut(data, size as usize) };
    unsafe { p.write_unaligned(State::store(data, Encoder::new(buf))) }
}
#[unsafe(no_mangle)]
extern "C" fn ssc_ec_enc_done(p: P) {
    let mut state = unsafe { p.read_unaligned() };
    unsafe { state.restore() }
        .finish()
        .expect("range flush failed");
    EXPECTED.with_borrow(|frame| {
        let frame = frame.as_ref().unwrap();
        let mut scratch = [0; 1024];
        let mut prefix = Encoder::new(&mut scratch);
        frame.write_pitch(&mut prefix).unwrap();
        super::history_check::complete(
            frame.silent,
            PASSES.get() == 2,
            prefix.tell(),
            state.size * 8,
            state.range,
        );
    });
    COMPLETED.fetch_add(1, Relaxed);
}
#[unsafe(no_mangle)]
extern "C" fn ssc_ec_tell_frac(p: P) -> u32 {
    unsafe {
        tf_check::compare(p);
    }
    let mut state = unsafe { p.read_unaligned() };
    unsafe {
        boost_check::predict(&state.restore());
    }
    crate::native::tell_frac(state.total, state.range).unwrap()
}
#[unsafe(no_mangle)]
extern "C" fn ssc_ec_encode(p: P, a: u32, b: u32, n: u32) {
    update(p, |e| e.interval(a, b, n))
}
#[unsafe(no_mangle)]
extern "C" fn ssc_ec_encode_bin(p: P, a: u32, b: u32, k: u32) {
    update(p, |e| e.binary(a, b, k))
}
#[unsafe(no_mangle)]
extern "C" fn ssc_ec_enc_bits(p: P, a: u32, k: u32) {
    update(p, |e| e.raw(a, k))
}
#[unsafe(no_mangle)]
extern "C" fn ssc_ec_enc_uint(p: P, a: u32, n: u32) {
    update(p, |e| e.uint(a, n))
}
#[unsafe(no_mangle)]
extern "C" fn ssc_ec_enc_bit_logp(p: P, a: i32, k: u32) {
    update(p, |e| e.bit_logp(a != 0, k))
}
#[unsafe(no_mangle)]
extern "C" fn ssc_ec_enc_icdf(p: P, a: u32, t: *const u8, k: u32) {
    assert!(a <= 255);
    if k == 7 {
        let trim = TRIM.get();
        assert_eq!(a, trim as u32);
        TRIM_SENT.set(true);
        update(p, |e| {
            boost_check::verify(e);
            e.icdf(trim as usize, &crate::native::allocation::TRIM_ICDF, 7)
        });
        return;
    }
    let table = unsafe { std::slice::from_raw_parts(t, a as usize + 1) };
    if k == 5 {
        unsafe {
            tf_check::compare(p);
        }
    }
    update(p, |e| e.icdf(a as usize, table, k))
}
#[unsafe(no_mangle)]
extern "C" fn ssc_ec_enc_shrink(p: P, n: u32) {
    update(p, |e| e.shrink(n as usize))
}
#[unsafe(no_mangle)]
extern "C" fn ssc_ec_laplace_encode(p: P, x: *mut i32, z: u32, d: u32) {
    let value = unsafe { x.read_unaligned() };
    update(p, |e| {
        let q = e.laplace(value, z, d)?;
        unsafe { x.write_unaligned(q) };
        Ok(())
    })
}

pub static MDCT_CALLS: AtomicUsize = AtomicUsize::new(0);
pub static HAAR_CALLS: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
extern "C" fn ssc_mdct_forward(
    _lookup: *const u8,
    input: *const i32,
    output: *mut i32,
    overlap: i32,
    shift: i32,
    stride: i32,
) {
    assert_eq!(overlap, 108);
    let n = match (shift, stride) {
        (0, 1) => 864,
        (3, 8) | (3, 1) => 108,
        _ => panic!("unexpected MDCT mode {shift}/{stride}"),
    };
    // SAFETY: the caller supplies a window of n + 108 and n strided
    // destinations. Copy input first to support possible in-place operation.
    let mut src = [0; 972];
    unsafe {
        std::ptr::copy_nonoverlapping(input, src.as_mut_ptr(), n + 108);
    }
    if n == 864 {
        verify_analysis(&src);
    }
    let mut dst = [0; 864];
    crate::native::transform::mdct(&src[..n + 108], &mut dst, 1).unwrap();
    for (i, &v) in dst[..n].iter().enumerate() {
        unsafe { output.add(i * stride as usize).write(v) }
    }
    MDCT_CALLS.fetch_add(1, Relaxed);
}
#[unsafe(no_mangle)]
extern "C" fn ssc_haar1(data: *mut i16, n: i32, stride: i32) {
    assert!(n >= 0 && stride > 0 && i64::from(n) * i64::from(stride) <= 1728);
    // SAFETY: the caller supplies n samples per interleaved lane.
    let values = unsafe { std::slice::from_raw_parts_mut(data, (n * stride) as usize) };
    crate::native::transform::haar(values, stride as usize).unwrap();
    HAAR_CALLS.fetch_add(1, Relaxed);
}

pub static SELECTED: AtomicUsize = AtomicUsize::new(0);
pub static PULSE_CALLS: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
extern "C" fn ssc_encode_pulses(data: *const i32, n: i32, k: i32, p: P) {
    assert!((2..=177).contains(&n) && (1..=176).contains(&k));
    // SAFETY: vendor encoder supplies n signed pulse counts for the band.
    let values = unsafe { std::slice::from_raw_parts(data, n as usize) };
    assert_eq!(
        values.iter().map(|x| x.unsigned_abs()).sum::<u32>(),
        k as u32
    );
    update(p, |e| crate::native::pulses::encode(e, values));
    PULSE_CALLS.fetch_add(1, Relaxed);
}

pub static REFINEMENTS: AtomicUsize = AtomicUsize::new(0);
fn band_count(mode: *const i32, active: i32) -> usize {
    // SAFETY: offset 8 in the Fold6 mode holds the channel stride in bands.
    let bands = unsafe { mode.add(2).read() };
    assert!((1..=25).contains(&bands) && (0..=bands).contains(&active));
    bands as usize
}
#[unsafe(no_mangle)]
extern "C" fn ssc_quant_fine_energy(
    mode: *const i32,
    active: i32,
    energy: *mut i16,
    residual: *mut i16,
    bits: *const u32,
    p: P,
) {
    let n = band_count(mode, active);
    // SAFETY: disjoint prediction, residual and per-band allocation arrays.
    let (energy, residual, bits) = unsafe {
        (
            std::slice::from_raw_parts_mut(energy, 2 * n),
            std::slice::from_raw_parts_mut(residual, 2 * n),
            std::slice::from_raw_parts(bits, active as usize),
        )
    };
    update(p, |e| {
        crate::native::energy::fine(e, energy, residual, bits)
    });
    frame_check::fine(energy, residual);
    REFINEMENTS.fetch_add(1, Relaxed);
}
#[unsafe(no_mangle)]
extern "C" fn ssc_quant_energy_finalise(
    mode: *const i32,
    active: i32,
    energy: *mut i16,
    residual: *const i16,
    bits: *const u32,
    priorities: *const i32,
    budget: i32,
    p: P,
) {
    let n = band_count(mode, active);
    // SAFETY: same layout, with one additional priority per active band.
    let (energy, residual, bits, priorities) = unsafe {
        (
            std::slice::from_raw_parts_mut(energy, 2 * n),
            std::slice::from_raw_parts(residual, 2 * n),
            std::slice::from_raw_parts(bits, active as usize),
            std::slice::from_raw_parts(priorities, active as usize),
        )
    };
    let mut state = unsafe { p.read_unaligned() };
    let mut buf = vec![0; state.size as usize];
    let mut before = unsafe { state.restore() }.trial(&mut buf).unwrap();
    update(p, |e| {
        crate::native::energy::finalise(e, energy, residual, bits, priorities, budget.max(0) as u32)
            .map(|_| ())
    });
    super::history_check::finalise(energy, active as usize);
    frame_check::finalise(&mut before, energy, bits, priorities, budget.max(0) as u32);
    REFINEMENTS.fetch_add(1, Relaxed);
}

#[unsafe(no_mangle)]
extern "C" fn ssc_sqrt(x: u32) -> u32 {
    crate::native::fixed::sqrt(x)
}
#[unsafe(no_mangle)]
extern "C" fn ssc_rcp(x: i32) -> i32 {
    crate::native::fixed::reciprocal(x).expect("nonpositive divisor")
}
#[unsafe(no_mangle)]
extern "C" fn ssc_rsqrt_norm(x: u32) -> i32 {
    crate::native::fixed::rsqrt_norm(x as u16) as i32
}

pub static BAND_CALLS: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
extern "C" fn ssc_compute_band_energies(
    mode: *const i32,
    spectrum: *const i32,
    out: *mut i32,
    active: i32,
) {
    let count = band_count(mode, active);
    // Standard mode band boundaries are in short-transform bins.
    // Both channels use 8 times the short transform length.

    let stride = unsafe { mode.add(7).read() } as usize * 8;
    assert_eq!(stride, 864);
    let bounds = &crate::native::mode::EDGES[..=active as usize];
    let input = unsafe { std::slice::from_raw_parts(spectrum, 2 * stride) };
    for channel in 0..2 {
        let base = channel * stride;
        for (i, w) in bounds.windows(2).enumerate() {
            assert!(0 <= w[0] && w[0] < w[1] && w[1] <= 108);
            let band = &input[base + w[0] as usize * 8..base + w[1] as usize * 8];
            let amplitude = crate::native::fixed::band_amplitude(band);
            unsafe { out.add(channel * count + i).write(amplitude) }
        }
    }
    BAND_CALLS.fetch_add(1, Relaxed);
}

pub static NORMALIZED: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
extern "C" fn ssc_normalise_bands(
    mode: *const i32,
    spectrum: *const i32,
    out: *mut i16,
    amplitudes: *const i32,
    active: i32,
) {
    let count = band_count(mode, active);
    assert_eq!(count, 22);

    let bounds = &crate::native::mode::EDGES[..=active as usize];
    assert_eq!(bounds[0], 0);
    // Snapshot amplitudes before the in-place Q15 conversion.
    UPPER.set(header::upper_bands(unsafe {
        std::slice::from_raw_parts(spectrum, 1728)
    }));
    // The encoder passes the same allocation for spectrum and out. Copy
    // a whole channel's input before forming a mutable view of its output.
    for channel in 0..2 {
        let base = channel * 864;
        let width = bounds[active as usize] as usize * 8;
        assert!(width <= 864);
        let mut src = [0; 864];
        unsafe {
            std::ptr::copy_nonoverlapping(spectrum.add(base), src.as_mut_ptr(), width);
        }
        let dest = unsafe { std::slice::from_raw_parts_mut(out.add(base), width) };
        for (i, w) in bounds.windows(2).enumerate() {
            let region = w[0] as usize * 8..w[1] as usize * 8;
            let amp = unsafe { amplitudes.add(channel * count + i).read() };
            crate::native::fixed::normalize(&src[region.clone()], &mut dest[region], amp).unwrap();
        }
    }
    let channels = unsafe { &*out.cast::<[[i16; 864]; 2]>() };
    TRIM_INPUT.set(*channels);
    DUAL.set(crate::native::allocation::dual_stereo(channels));
    tf_check::PLANE.set(channels[0]);
    NORMALIZED.fetch_add(1, Relaxed);
}

use crate::native::header;
thread_local! {
 static UPPER:std::cell::Cell<Option<header::Bands>>=const{std::cell::Cell::new(None)};
}
pub fn take_header(rate: u32, frame: u8) -> [u8; 4] {
    let bands = UPPER.take().expect("missing spectral input");
    header::stereo_header(rate, frame, &bands).expect("tested rate")
}

pub static HIGH_CALLS: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
extern "C" fn ssc_compute_band_energies_for_lastband(
    mode: *const i32,
    spectrum: *const i32,
    out: *mut i32,
    active: i32,
    extended: i32,
    _group: i32,
) {
    assert_eq!(band_count(mode, active), 22);
    assert_eq!((active, extended), (4, 0));
    // SAFETY: standard 48 kHz mode has two planes of 864 samples and
    // the caller reserves four signed amplitudes for each channel.
    let bands = header::upper_bands(unsafe { std::slice::from_raw_parts(spectrum, 1728) }).unwrap();
    unsafe {
        std::ptr::copy_nonoverlapping(bands.as_flattened().as_ptr(), out, 8);
    }
    HIGH_CALLS.fetch_add(1, Relaxed);
}

use crate::native::frontend;
pub static FILTERS: AtomicUsize = AtomicUsize::new(0);
pub static POWERS: AtomicUsize = AtomicUsize::new(0);
pub static GAINS: AtomicUsize = AtomicUsize::new(0);

#[unsafe(no_mangle)]
unsafe extern "C" fn Biquad_Narrow_int2int_stereo(
    out: *mut i32,
    input: *const i32,
    coeff: *const [i32; 5],
    state: *mut [i64; 10],
    n: i32,
) {
    assert_eq!(n, 864);
    let src = unsafe { std::slice::from_raw_parts(input, 1728) };
    let dst = unsafe { std::slice::from_raw_parts_mut(out, 1728) };
    frontend::biquad(src, dst, unsafe { &*coeff }, unsafe { &mut *state }).unwrap();
    FILTERS.fetch_add(1, Relaxed);
}
#[unsafe(no_mangle)]
unsafe extern "C" fn powercalc(input: *const i32, n: i32, out: *mut i32) {
    assert_eq!(n, 864);
    let power = frontend::power(unsafe { std::slice::from_raw_parts(input, 1728) }).unwrap();
    unsafe { out.write(power) };
    POWERS.fetch_add(1, Relaxed);
}
#[unsafe(no_mangle)]
extern "C" fn CalculateLimitGain(a: i32, b: i32, rate: u32, hz: i32) -> i32 {
    assert_eq!(hz, 48000);
    GAINS.fetch_add(1, Relaxed);
    frontend::limit_gain(a, b, rate)
}

pub static LIMITED: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    static CEILING:std::cell::Cell<i32>=const{std::cell::Cell::new(0)};
    static LIMITER:std::cell::Cell<frontend::Limiter>=std::cell::Cell::default();
}
#[unsafe(no_mangle)]
extern "C" fn set_DRC_limit_gain(ceiling: i32) {
    CEILING.set(ceiling);
}
#[unsafe(no_mangle)]
unsafe extern "C" fn SSC_DRC_Exe(pcm: *mut [i32; 216], n: i32) {
    assert_eq!(n, 108);
    let mut limiter = LIMITER.get();
    // The isolated probe creates exactly one encoder per process.
    limiter.apply(unsafe { &mut *pcm }, CEILING.get()).unwrap();
    LIMITER.set(limiter);
    LIMITED.fetch_add(1, Relaxed);
}

pub static DOWNSAMPLED: AtomicUsize = AtomicUsize::new(0);
pub static SEARCH: AtomicUsize = AtomicUsize::new(0);

#[unsafe(no_mangle)]
unsafe extern "C" fn ssc_pitch_downsample(
    left: *const [[i32; 1888]; 2],
    right: *const i32,
    out: *mut i16,
    n: i32,
) {
    assert_eq!(n, 1888);
    assert_eq!(left.cast::<i32>().wrapping_add(1888), right);
    // The standard mode uses one contiguous buffer containing both planes.
    let samples = crate::native::pitch::downsample(unsafe { &*left });
    unsafe {
        std::ptr::copy_nonoverlapping(samples.as_ptr(), out, samples.len());
    }
    DOWNSAMPLED.fetch_add(1, Relaxed);
}
#[unsafe(no_mangle)]
unsafe extern "C" fn ssc_pitch_search(
    current: *const i16,
    history: *const [i16; 944],
    n: i32,
    limit: i32,
    out: *mut i32,
) {
    assert_eq!((n, limit), (864, 979));
    assert_eq!(history.cast::<i16>().wrapping_add(512), current);
    thread_local! {static FINDER:std::cell::RefCell<crate::native::pitch::Search>=std::cell::RefCell::default();}
    // The current 432 samples are the tail of the 944-sample history.
    let result = FINDER.with_borrow_mut(|finder| finder.offset(unsafe { &*history }));
    unsafe { out.write(result) };
    SEARCH.fetch_add(1, Relaxed);
}

pub static REFINED: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
unsafe extern "C" fn ssc_remove_doubling(
    history: *const [i16; 944],
    max: i32,
    min: i32,
    n: i32,
    period: *mut i32,
    previous: i32,
    gain: i32,
) -> i32 {
    assert_eq!((max, min, n), (1024, 15, 864));
    let prior = crate::native::pitch::Estimate {
        period: previous,
        gain: gain as i16,
    };
    // SSC passes its initial period by reference and expects the refined
    // period in the same word. Only the low half of the return value is used.
    let estimate =
        crate::native::pitch::refine(unsafe { &*history }, 1024 - unsafe { period.read() }, prior)
            .unwrap();
    unsafe { period.write(estimate.period) };
    REFINED.fetch_add(1, Relaxed);
    i32::from(estimate.gain)
}

pub static COMBS: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
unsafe extern "C" fn ssc_comb_filter(
    out: *mut i32,
    current: *const i32,
    prior_period: i32,
    period: i32,
    n: i32,
    prior_gain: i32,
    gain: i32,
    overlap: i32,
) {
    use crate::native::pitch::{Estimate, comb};
    assert_eq!((n, overlap), (864, 108));
    let prior = Estimate {
        period: prior_period,
        gain: prior_gain as i16,
    };
    let next = Estimate {
        period,
        gain: gain as i16,
    };
    // Each channel has 1,024 look-back samples before this frame.
    // Finish reading them before committing potentially overlapping output.
    let result = comb(
        unsafe { &*current.sub(1024).cast::<[i32; 1888]>() },
        prior,
        next,
    )
    .unwrap();
    unsafe {
        std::ptr::copy_nonoverlapping(result.as_ptr(), out, result.len());
    }
    COMBS.fetch_add(1, Relaxed);
}

// Validate a second, contiguous Rust path from the original PCM. Its analysis
// receives no data from the reference encoder or individual interposed hooks.
thread_local! {
    static EXPECTED:std::cell::RefCell<Option<crate::native::analysis::Frame>>=const{std::cell::RefCell::new(None)};
    static TRIM_INPUT:std::cell::Cell<[[i16;864];2]>=const{std::cell::Cell::new([[0;864];2])};
    static TRIM_EXPECTED:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
    static TRIM_SENT:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
    static TRIM:std::cell::Cell<i32>=const{std::cell::Cell::new(5)};
    static DUAL:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
    static PASSES:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};
    static CHANNEL:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};
    static PREFIX:std::cell::Cell<Option<[u32;5]>>=const{std::cell::Cell::new(None)};
}
pub fn prepare(frame: crate::native::analysis::Frame, rate: u32) {
    frame_check::prepare(&frame, rate);
    EXPECTED.replace(Some(frame));
    CHANNEL.set(0);
    PASSES.set(0);
    PREFIX.set(None);
}
pub fn verified() {
    assert_eq!(CHANNEL.get(), 2);
    assert!((1..=2).contains(&PASSES.get()));
    tf_check::verified();
    EXPECTED.take();
}
fn verify_analysis(samples: &[i32; 972]) {
    let ch = CHANNEL.get();
    if ch == 2 {
        return;
    }
    EXPECTED.with_borrow(|frame| {
        let frame = frame.as_ref().unwrap();
        if let Some(i) = samples
            .iter()
            .zip(&frame.windows[ch])
            .position(|(a, b)| a != b)
        {
            panic!(
                "channel {ch} sample {i} reference {} native {} pitch {:?}",
                samples[i], frame.windows[ch][i], frame.pitch
            );
        }
        if ch == 0 {
            let mut bytes = [0; 1024];
            let mut w = Encoder::new(&mut bytes);
            frame.write_pitch(&mut w).unwrap();
            assert_eq!(
                PREFIX.get(),
                Some([w.range, w.low, w.total, w.window, w.used]),
                "silent {} pitch {:?}",
                frame.silent,
                frame.pitch
            );
        }
    });
    CHANNEL.set(ch + 1);
}

pub static LOGS: AtomicUsize = AtomicUsize::new(0);
pub static SHORT: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
unsafe extern "C" fn ssc_amp2Log2(
    mode: *const i32,
    n: i32,
    input: *const [i32; 44],
    out: *mut i16,
) {
    assert_eq!(band_count(mode, n), 22);
    assert_eq!(n, 22);
    let logs = crate::native::spectral::log_bands(unsafe { &*input });
    unsafe {
        std::ptr::copy_nonoverlapping(logs.as_ptr(), out, 44);
    }
    boost_check::logs(logs, PASSES.get() == 2);
    LOGS.fetch_add(1, Relaxed);
}
#[unsafe(no_mangle)]
unsafe extern "C" fn ssc_patch_transient_decision(
    current: *const [i16; 22],
    prev: *const [i16; 44],
    bands: i32,
    end: i32,
) -> i32 {
    assert_eq!(bands, 22);
    let short = crate::native::spectral::short_blocks(
        unsafe { &*current },
        unsafe { &*prev },
        end as usize,
    )
    .unwrap();
    if short {
        SHORT.fetch_add(1, Relaxed);
    }
    i32::from(short)
}

pub static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
unsafe extern "C" fn ssc_compute_allocation(
    state: *mut i32,
    work: *mut i32,
    writer: P,
    end: i32,
    last: i32,
) -> i32 {
    use crate::native::allocation::{Budget, allocate};
    assert_eq!(last, end - 1);
    assert!((1..=22).contains(&end));
    let n = end as usize;
    // Known 48 kHz mode pointers and allocation scratch slots, in 32-bit words.
    unsafe {
        use crate::native::mode::{ALTERNATE, CURVES, EDGES, LOG_WIDTH};
        let curves = if work.add(96).read() == 0 {
            &CURVES
        } else {
            &ALTERNATE
        };
        boost_check::verify(&writer.read_unaligned().restore());
        let boosts = boost_check::offsets(std::slice::from_raw_parts(work.add(48), n));
        let dual = DUAL.get();
        assert_eq!(dual, work.add(93).read() != 0);
        assert_eq!(state.add(20).read(), end);
        let limits = &crate::native::mode::LIMITS[..n];
        assert_eq!(
            limits,
            std::slice::from_raw_parts(work.add(46).cast::<*const i32>().read(), n)
        );
        assert_eq!(TRIM_SENT.get(), TRIM_EXPECTED.get());
        if !TRIM_SENT.get() {
            TRIM.set(5);
        }
        assert_eq!(
            TRIM.get(),
            work.add(92).read(),
            "trim frame {}",
            ALLOCATIONS.load(Relaxed)
        );
        let params = Budget {
            end: n,
            total: work.read(),
            previous: state.add(11).read(),
            intensity: end,
            dual,
            trim: TRIM.get(),
            limits,
            boosts: &boosts[..n],
            edges: &EDGES,
            log_width: &LOG_WIDTH,
            curves,
        };
        let mut result = None;
        update(writer, |e| {
            let (total, _) =
                crate::native::allocation::remaining(e.buf.len(), e.tell_frac(), PASSES.get() == 2)
                    .unwrap();
            assert_eq!(
                total,
                params.total,
                "bytes {} cost {} short {}",
                e.buf.len(),
                e.tell_frac(),
                PASSES.get() == 2
            );
            result = Some(allocate(&Budget { total, ..params }, e)?);
            Ok(())
        });
        let result = result.unwrap();
        for (offset, values) in [(1, result.fine), (23, result.pulses), (70, result.priority)] {
            std::ptr::copy_nonoverlapping(values.as_ptr(), work.add(offset), n);
        }
        state.add(20).write(result.intensity);
        work.add(93).write(i32::from(result.dual));
        work.add(94).write(result.carry);
        super::history_check::allocation(params.previous, result.coded, n);
        ALLOCATIONS.fetch_add(1, Relaxed);
        result.coded as i32
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ssc_alg_quant(
    x: *mut i16,
    n: i32,
    k: i32,
    spread: i32,
    blocks: i32,
    writer: P,
) -> u32 {
    assert!((2..=144).contains(&n));
    let mut pulses = [0; 144];
    let values = unsafe { std::slice::from_raw_parts_mut(x, n as usize) };
    let mask = crate::native::pulses::select(
        values,
        k as usize,
        spread as usize,
        blocks as usize,
        &mut pulses[..n as usize],
    )
    .unwrap_or_else(|e| panic!("{e:?} n={n} k={k} spread={spread} blocks={blocks}"));
    SELECTED.fetch_add(1, Relaxed);
    ssc_encode_pulses(pulses.as_ptr(), n, k, writer);
    mask
}

pub static COARSE: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
unsafe extern "C" fn ssc_quant_coarse_energy(
    mode: *const i32,
    _unused: i32,
    bands: i32,
    current: *const [i16; 44],
    history: *mut [i16; 44],
    budget: i32,
    residual: *mut i16,
    writer: P,
    available_bytes: i32,
    force: i32,
    delayed: *mut i32,
) {
    assert_eq!(band_count(mode, bands), 22);
    let params = crate::native::energy::Coarse {
        current: unsafe { &*current },
        bands: bands as usize,
        budget,
        available_bytes,
        force_intra: force != 0,
    };
    super::history_check::before_coarse(unsafe { &*history });
    TRIM.set(
        crate::native::allocation::trim(
            &TRIM_INPUT.get(),
            params.current,
            params.bands,
            PASSES.get() == 2,
        )
        .unwrap(),
    );
    TRIM_SENT.set(false);
    let mut errors = [0; 44];
    update(writer, |e| {
        params
            .encode(e, unsafe { &mut *history }, &mut errors, unsafe {
                &mut *delayed
            })
            .map(|_| tf_check::predict(e, PASSES.get() == 2))
    });
    unsafe {
        std::ptr::copy_nonoverlapping(errors.as_ptr(), residual, 44);
    }
    unsafe {
        boost_check::coarse(*history, &crate::native::mode::LIMITS[..bands as usize]);
    }
    COARSE.fetch_add(1, Relaxed);
}

pub static SHAPED: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
unsafe extern "C" fn normal_headroom(
    data: *mut [[i32; 864]; 2],
    rate: u32,
    multiple: i32,
    edges: *const [i16; 23],
    stride: i32,
) {
    assert_eq!(stride, 864);
    assert_eq!(multiple, 8);
    assert_eq!(unsafe { &*edges }, &crate::native::mode::EDGES);
    let actual = unsafe { &mut *data };
    for channel in actual.iter_mut() {
        crate::native::spectral::headroom(channel, rate).unwrap();
    }
    tf_check::UHQ.set(rate > 229000);
    let pass = PASSES.get();
    EXPECTED.with_borrow(|frame| {
        let expected = frame.as_ref().unwrap().spectrum(rate, pass != 0).unwrap();
        for (ch, (a, b)) in actual.iter().zip(&expected).enumerate() {
            if let Some(i) = a.iter().zip(b).position(|(x, y)| x != y) {
                panic!(
                    "rate {rate} pass {pass} channel {ch} bin {i} actual {} expected {}",
                    a[i], b[i]
                );
            }
        }
    });
    PASSES.set(pass + 1);
    SHAPED.fetch_add(1, Relaxed);
}
#[unsafe(no_mangle)]
unsafe extern "C" fn uhq_headroom(
    data: *mut [[i32; 864]; 2],
    rate: u32,
    multiple: i32,
    edges: *const [i16; 23],
) {
    assert!(rate > 229000);
    unsafe { normal_headroom(data, rate, multiple, edges, 864) }
}

pub static SPREAD: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
unsafe extern "C" fn ssc_spreading_decision(
    state: *mut i32,
    normalized: *const [[i16; 864]; 2],
    update: i32,
    end: i32,
) -> i32 {
    // Fold6 encoder state stores a mode pointer followed by scalar fields.
    unsafe {
        let mode = state.cast::<*const i32>().read();
        assert_eq!(band_count(mode, end), 22);
        let mut stats = crate::native::spectral::SpreadState {
            average: state.add(10).read(),
            high_average: state.add(12).read(),
            tap: state.add(13).read(),
        };
        let spread = stats
            .decide(&*normalized, end as usize, state.add(8).read(), update != 0)
            .unwrap();
        state.add(10).write(stats.average);
        if update != 0 {
            state.add(12).write(stats.high_average);
            state.add(13).write(stats.tap);
        }
        SPREAD.fetch_add(1, Relaxed);
        spread
    }
}
