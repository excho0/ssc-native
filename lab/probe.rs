//! AArch64-only offline probe. Load only a trusted, known-compatible local ELF.
#[cfg(hybrid)]
mod history_check;
#[cfg(hybrid)]
mod hybrid;
#[allow(dead_code)]
#[path = "../src/mode.rs"]
mod mode_data;
#[cfg(hybrid)]
#[allow(dead_code, unused_attributes)]
#[path = "../src/lib.rs"]
mod native;
mod partition_probe;
mod scenarios;
mod vectors;
use std::ffi::{CStr, CString, c_char, c_void};
use std::io::{self, Write};
#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(name: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}
fn last_error() -> String {
    // SAFETY: read the current thread's diagnostic before the next loader call.
    unsafe {
        let p = dlerror();
        if p.is_null() {
            "loader error".into()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }
}
fn main() -> io::Result<()> {
    let path = CString::new(
        std::env::args_os()
            .nth(1)
            .expect("missing library")
            .as_encoded_bytes(),
    )
    .unwrap();
    // SAFETY: the path is NUL terminated. Keep the handle until process exit.
    let handle = unsafe { dlopen(path.as_ptr(), 2) };
    assert!(!handle.is_null(), "{}", last_error());
    macro_rules! bind {
        ($name:expr,$ty:ty) => {{
            // SAFETY: signatures inferred for the documented Fold6 build only.
            let ptr = unsafe { dlsym(handle, $name.as_ptr()) };
            assert!(!ptr.is_null(), "{}", last_error());
            unsafe { std::mem::transmute::<*mut c_void, $ty>(ptr) }
        }};
    }
    if std::env::args().nth(2).as_deref() == Some("partition") {
        partition_probe::probe(handle);
        return Ok(());
    }
    if std::env::args().nth(2).as_deref() == Some("pitch") {
        let down = bind!(
            c"ssc_pitch_downsample",
            unsafe extern "C" fn(*const i32, *const i32, *mut i16, i32)
        );
        let lpc = bind!(c"_ssc_lpc", unsafe extern "C" fn(*mut i16, *const i32));
        let ac = bind!(
            c"_ssc_autocorr",
            unsafe extern "C" fn(*const i16, *mut i32) -> i32
        );
        let five = bind!(
            c"ssc_pitch_xcorr_c1",
            unsafe extern "C" fn(*const i16, *const i16, *mut i32) -> i32
        );
        let search = bind!(
            c"ssc_pitch_xcorr_c2",
            unsafe extern "C" fn(*const i16, *const i16, *mut i32, i32, i32) -> i32
        );
        let mut out = io::BufWriter::new(io::stdout().lock());
        for id in 0..vectors::CASES {
            let x = vectors::pitch(id);
            let y = vectors::pitch((id + 13) % vectors::CASES);
            let mut a = [0; 5];
            let mut b = [0; 5];
            let mut c = [-9; 255];
            // Include ample space for the final eight-sample vector load.
            let exp = unsafe { ac(x.as_ptr(), a.as_mut_ptr()) };
            unsafe {
                five(x.as_ptr(), y.as_ptr(), b.as_mut_ptr());
            }
            let best = unsafe {
                search(
                    x.as_ptr(),
                    y.as_ptr(),
                    c.as_mut_ptr(),
                    216 + (id % 8) as i32,
                    255,
                )
            };
            let planes = vectors::planes(id);
            let mut samples = [0i16; 960];
            let mut coeff = [0i16; 4];
            unsafe {
                lpc(coeff.as_mut_ptr(), a.as_ptr());
                down(
                    planes[0].as_ptr(),
                    planes[1].as_ptr(),
                    samples.as_mut_ptr(),
                    1888,
                );
            }
            for v in [exp, best]
                .into_iter()
                .chain(a)
                .chain(b)
                .chain(c)
                .chain(coeff.map(i32::from))
                .chain(samples[..944].iter().copied().map(i32::from))
            {
                out.write_all(&v.to_le_bytes())?;
            }
        }
        let find = bind!(
            c"ssc_pitch_search",
            unsafe extern "C" fn(*const i16, *const i16, i32, i32, *mut i32)
        );
        let refine = bind!(
            c"ssc_remove_doubling",
            unsafe extern "C" fn(*const i16, i32, i32, i32, *mut i32, i32, i32) -> i32
        );
        let threshold = bind!(
            c"getPitchFilterThreshold",
            unsafe extern "C" fn(*const i32, i32, i32) -> i32
        );
        let quantize = bind!(
            c"prefilter_gain_calculation",
            unsafe extern "C" fn(i32, i32, *mut i32, *mut i16) -> i32
        );
        for id in 0..vectors::SEARCH_CASES {
            let history = vectors::search_history(id);
            let mut offset = -999;
            unsafe {
                find(
                    history[512..].as_ptr(),
                    history.as_ptr(),
                    864,
                    979,
                    &mut offset,
                )
            };
            out.write_all(&offset.to_le_bytes())?;
            let (previous, gain) = vectors::previous(id);
            let mut period = 1024 - offset;
            let result = unsafe {
                refine(
                    history.as_ptr(),
                    1024,
                    15,
                    864,
                    &mut period,
                    previous,
                    i32::from(gain),
                )
            };
            out.write_all(&period.to_le_bytes())?;
            out.write_all(&i32::from(result as i16).to_le_bytes())?;
            let mut state = [0i32; 16];
            state[14] = previous;
            state[15] = i32::from(gain);
            let limit = unsafe { threshold(state.as_ptr(), period.min(1022), vectors::budget(id)) };
            let mut scaled = ((i32::from(result as i16) * 22938) >> 15) as i16;
            let mut index = -1;
            let enabled = unsafe { quantize(i32::from(gain), limit, &mut index, &mut scaled) };
            for word in [limit, enabled, index, i32::from(scaled)] {
                out.write_all(&word.to_le_bytes())?;
            }
        }
        let comb = bind!(
            c"ssc_comb_filter",
            unsafe extern "C" fn(*mut i32, *const i32, i32, i32, i32, i32, i32, i32)
        );
        for id in 0..vectors::CASES {
            let (p, q, a, b) = vectors::comb_case(id);
            let input = vectors::planes(id);
            let mut filtered = [0i32; 864];
            // The ARM hand-written crossfade kernels overwrite v8..v11.
            // Declare those additional clobbers at the foreign call boundary.
            unsafe {
                std::arch::asm!(
                    "blr {entry}",
                    entry=in(reg) comb,
                    in("x0") filtered.as_mut_ptr(),in("x1") input[0][1024..].as_ptr(),
                    in("w2") p,in("w3") q,in("w4") 864i32,
                    in("w5") i32::from(a),in("w6") i32::from(b),in("w7") 108i32,
                    out("v8") _,out("v9") _,out("v10") _,out("v11") _,
                    clobber_abi("C"),
                );
            }
            for v in filtered {
                out.write_all(&v.to_le_bytes())?;
            }
        }
        return out.flush();
    }
    if std::env::args().nth(2).as_deref() == Some("frontend") {
        let filter = bind!(
            c"Biquad_Narrow_int2int_stereo",
            unsafe extern "C" fn(*mut i32, *const i32, *const i32, *mut i64, i32)
        );
        let power = bind!(
            c"powercalc",
            unsafe extern "C" fn(*const i32, i32, *mut i32)
        );
        let gain = bind!(
            c"CalculateLimitGain",
            unsafe extern "C" fn(i32, i32, u32, i32) -> i32
        );
        let mut out = io::BufWriter::new(io::stdout().lock());
        for name in [c"coeffs96andbelow", c"coeffs"] {
            let taps = bind!(name, *const i32);
            let mut history = [0i64; 10];
            for id in 0..vectors::CASES {
                let src = vectors::signal(id, 1728);
                let mut dst = [0i32; 1728];
                let mut p = [0i32; 2];
                // 864 interleaved stereo pairs and ten persistent 64-bit words.
                unsafe {
                    filter(
                        dst.as_mut_ptr(),
                        src.as_ptr(),
                        taps,
                        history.as_mut_ptr(),
                        864,
                    );
                    power(src.as_ptr(), 864, &mut p[0]);
                    power(dst.as_ptr(), 864, &mut p[1]);
                }
                for v in dst.into_iter().chain(p) {
                    out.write_all(&v.to_le_bytes())?;
                }
                for v in history {
                    out.write_all(&v.to_le_bytes())?;
                }
            }
        }
        for (f, r, b) in vectors::thresholds() {
            out.write_all(&unsafe { gain(f, r, b, 48000) }.to_le_bytes())?;
        }
        let init = bind!(c"SSC_DRC_Init", unsafe extern "C" fn(i32, i32));
        let set = bind!(
            c"SSC_DRC_SetPar",
            unsafe extern "C" fn(i32, i32, i32, i32, i32)
        );
        let apply = bind!(c"SSC_DRC_Exe", unsafe extern "C" fn(*mut i32, i32));
        let state = bind!(c"drc_struct", *const [i32; 6]);
        // Match the encoder's stereo setup, then exercise a fixed 24-bit ceiling.
        unsafe {
            init(48000, 2);
            set(1, 30400 << 8, 0, 50000, 0);
        }
        for id in 0..vectors::CASES {
            let mut block = vectors::limiter_block(id);
            unsafe { apply(block.as_mut_ptr(), 108) };
            for x in block
                .into_iter()
                .chain(unsafe { state.read() }.into_iter().skip(3))
            {
                out.write_all(&x.to_le_bytes())?;
            }
        }
        let create = bind!(
            c"ssc_encoder_create",
            unsafe extern "C" fn(i32, i32, i32, *mut i32) -> *mut c_void
        );
        let encode = bind!(
            c"ssc_encode",
            unsafe extern "C" fn(*mut c_void, *mut i32, i32, *mut u8, i32) -> i32
        );
        let mut payload = [0u8; 65536];
        for rate in vectors::RATES {
            let mut err = -1;
            let encoder = unsafe { create(48000, 2, 24, &mut err) };
            assert!(!encoder.is_null() && err == 0);
            for id in 0..vectors::CASES {
                let mut pcm = vectors::pcm(id);
                let n = unsafe {
                    encode(
                        encoder,
                        pcm.as_mut_ptr(),
                        864,
                        payload.as_mut_ptr(),
                        rate as i32,
                    )
                };
                assert!((4..=4096).contains(&n));
                out.write_all(&unsafe { state.read() }[0].to_le_bytes())?;
                // The known state keeps period and gain at 56 and 60, followed
                // by two 108-sample overlap planes starting at byte 224.
                let base = encoder.cast::<u8>();
                let period = unsafe { base.add(56).cast::<i32>().read() };
                let gain = unsafe { base.add(60).cast::<i16>().read() };
                let overlap = unsafe { base.add(224).cast::<[i32; 216]>().read() };
                for v in [period, i32::from(gain)]
                    .into_iter()
                    .chain(overlap)
                    .chain(pcm)
                {
                    out.write_all(&v.to_le_bytes())?;
                }
            }
        }
        return out.flush();
    }
    if std::env::args().nth(2).as_deref() == Some("transform") {
        let mode = bind!(
            c"ssc_custom_mode_create",
            unsafe extern "C" fn(i32, i32, *mut i32) -> *const u8
        );
        let fft = bind!(
            c"ssc_fft",
            unsafe extern "C" fn(*const u8, *const i32, *mut i32)
        );
        let mdct = bind!(
            c"ssc_mdct_forward",
            unsafe extern "C" fn(*const u8, *mut i32, *mut i32, i32, i32, i32)
        );
        let haar = bind!(c"ssc_haar1", unsafe extern "C" fn(*mut i16, i32, i32));
        let mut error = -1;
        let config = unsafe { mode(48000, 864, &mut error) };
        assert!(!config.is_null() && error == 0);
        // Known Fold6 layout: MDCT configuration at mode+64, FFT
        // configuration pointers at MDCT+8 and MDCT+16.
        let lookup = unsafe { config.add(64) };
        let mut out = io::BufWriter::new(io::stdout().lock());
        for n in [108, 864] {
            let idx = if n == 864 { 8 } else { 16 };
            let layout = unsafe { lookup.add(idx).cast::<*const u8>().read() };
            assert!(!layout.is_null());
            assert_eq!(unsafe { layout.cast::<i32>().read() }, n as i32 / 6);
            for op in 0..3 {
                for id in 0..vectors::CASES {
                    let mut input = vectors::signal(id, n + 108);
                    input.resize(4096, 0);
                    // The optimized FFT works on two scratch groups beyond the output.
                    let scratch = if op == 0 { 18 } else { 0 };
                    let mut values = vec![0i32; n + scratch + 32];
                    values[n + scratch..].fill(42);
                    // SAFETY: both layouts are checked, inputs include 108 samples
                    // of overlap and stride 1 writes exactly n scalar outputs.
                    unsafe {
                        match op {
                            0 => fft(layout, input.as_ptr(), values.as_mut_ptr()),
                            1 => mdct(
                                lookup,
                                input.as_mut_ptr(),
                                values.as_mut_ptr(),
                                108,
                                if n == 108 { 3 } else { 0 },
                                1,
                            ),
                            _ => {
                                let mut data =
                                    input[..n].iter().map(|&x| x as i16).collect::<Vec<_>>();
                                data.resize(4096, 0);
                                let stride = if n == 108 { 1 } else { 8 };
                                haar(data.as_mut_ptr(), 108, stride);
                                for (v, x) in values[..n].iter_mut().zip(data) {
                                    *v = i32::from(x);
                                }
                            }
                        }
                    }
                    assert!(values[n + scratch..].iter().all(|&v| v == 42));
                    for x in values.into_iter().take(n) {
                        out.write_all(&x.to_le_bytes())?;
                    }
                }
            }
        }
        let normal = bind!(
            c"normal_headroom",
            unsafe extern "C" fn(*mut i32, u32, i32, *const i16, i32)
        );
        let uhq = bind!(
            c"uhq_headroom",
            unsafe extern "C" fn(*mut i32, u32, i32, *const i16)
        );
        for rate in vectors::RATES {
            for id in 0..vectors::CASES {
                let mut data = vectors::signal(id, 1728);
                let edges = mode_data::EDGES.as_ptr();
                // Two contiguous full-length channels and 23 short-bin edges.
                unsafe {
                    if rate <= 229000 {
                        normal(data.as_mut_ptr(), rate, 8, edges, 864);
                    } else {
                        uhq(data.as_mut_ptr(), rate, 8, edges);
                    }
                }
                for x in data {
                    out.write_all(&x.to_le_bytes())?;
                }
            }
        }
        // The spread routine reads the mode pointer and updates only
        // three words in the first 56 bytes of the encoder.
        #[repr(C)]
        struct Stats {
            mode: *const u8,
            reserved: [i32; 6],
            previous: i32,
            pad: i32,
            average: i32,
            pad2: i32,
            high: i32,
            tap: i32,
        }
        const _: () = assert!(size_of::<Stats>() == 56);
        let decide = bind!(
            c"ssc_spreading_decision",
            unsafe extern "C" fn(*mut Stats, *const [[i16; 864]; 2], i32, i32) -> i32
        );
        let mut st = Stats {
            mode: config,
            reserved: [0; 6],
            previous: 2,
            pad: 0,
            average: 0,
            pad2: 0,
            high: 0,
            tap: 0,
        };
        for id in 0..vectors::CASES {
            let input = vectors::spread_input(id);
            for end in 8..=22 {
                st.previous = unsafe { decide(&mut st, &input, (id % 2) as i32, end) };
                for x in [st.previous, st.average, st.high, st.tap] {
                    out.write_all(&x.to_le_bytes())?;
                }
            }
        }
        return out.flush();
    }
    if std::env::args().nth(2).as_deref() == Some("entropy") {
        use scenarios::{Op::*, TABLE};
        type State = *mut u64;
        let init = bind!(
            c"ssc_ec_enc_init",
            unsafe extern "C" fn(State, *mut u8, u32)
        );
        let interval = bind!(c"ssc_ec_encode", unsafe extern "C" fn(State, u32, u32, u32));
        let bin = bind!(
            c"ssc_ec_encode_bin",
            unsafe extern "C" fn(State, u32, u32, u32)
        );
        let bit = bind!(
            c"ssc_ec_enc_bit_logp",
            unsafe extern "C" fn(State, u32, u32)
        );
        let symbol = bind!(
            c"ssc_ec_enc_icdf",
            unsafe extern "C" fn(State, u32, *const u8, u32)
        );
        let uint = bind!(c"ssc_ec_enc_uint", unsafe extern "C" fn(State, u32, u32));
        let raw = bind!(c"ssc_ec_enc_bits", unsafe extern "C" fn(State, u32, u32));
        let laplace = bind!(
            c"ssc_ec_laplace_encode",
            unsafe extern "C" fn(State, *mut i32, u32, u32)
        );
        let patch = bind!(
            c"ssc_ec_enc_patch_initial_bits",
            unsafe extern "C" fn(State, u32, u32)
        );
        let shrink = bind!(c"ssc_ec_enc_shrink", unsafe extern "C" fn(State, u32));
        let done = bind!(c"ssc_ec_enc_done", unsafe extern "C" fn(State));
        let tell = bind!(c"ssc_ec_tell_frac", unsafe extern "C" fn(State) -> u32);
        let mut out = io::BufWriter::new(io::stdout().lock());
        for id in 0..scenarios::COUNT {
            let mut state = [0u64; 16];
            let st = state.as_mut_ptr();
            let mut buf = [0xa5u8; 512];
            let mut len = buf.len();
            // SAFETY: the aligned context exceeds the 52 bytes used on this build.
            // Scripts use bounded symbols and keep the packet alive through finish.
            unsafe {
                init(st, buf.as_mut_ptr(), len as u32);
                for op in scenarios::script(id) {
                    match op {
                        Interval(a, b, n) => interval(st, a, b, n),
                        Binary(a, b, k) => bin(st, a, b, k),
                        Bit(v, k) => bit(st, v as u32, k),
                        Symbol(i) => symbol(st, i as u32, TABLE.as_ptr(), 8),
                        Uint(a, n) => uint(st, a, n),
                        Raw(a, k) => raw(st, a, k),
                        Laplace(mut x, z, d) => {
                            laplace(st, &mut x, z, d);
                            out.write_all(&x.to_le_bytes())?;
                        }
                        Patch(v, k) => patch(st, v as u32, k),
                        Shrink(n) => {
                            len = n;
                            shrink(st, n as u32);
                        }
                    }
                    out.write_all(&tell(st).to_le_bytes())?;
                }
                done(st);
            }
            assert_eq!(state[6] as u32, 0, "error at {id}");
            out.write_all(&buf[..len])?;
        }
        return out.flush();
    }
    if let Some(rate) = std::env::args().nth(2) {
        use std::io::Read;
        let rate = rate.parse::<i32>().unwrap();
        assert!([88000, 96000, 128000, 192000, 229000, 256000, 328000].contains(&rate));
        let create = bind!(
            c"ssc_encoder_create",
            unsafe extern "C" fn(i32, i32, i32, *mut i32) -> *mut c_void
        );
        let encode = bind!(
            c"ssc_encode",
            unsafe extern "C" fn(*mut c_void, *mut i32, i32, *mut u8, i32) -> i32
        );
        let mut err = -1;
        // SAFETY: fixed stereo configuration and a writable status word.
        let state = unsafe { create(48000, 2, 24, &mut err) };
        assert!(!state.is_null() && err == 0);
        #[cfg(hybrid)]
        {
            let omitted = unsafe { dlsym(handle, c"previous_uhq_index".as_ptr()) };
            assert!(!omitted.is_null());
            history_check::start(state, omitted.cast());
        }
        let mut input = io::stdin().lock();
        let mut out = io::stdout().lock();
        let mut pcm = [0i32; 1728];
        let mut payload = [0u8; 65536];
        out.write_all(&0i32.to_le_bytes())?;
        out.flush()?;
        #[cfg(hybrid)]
        let mut analysis = native::analysis::Analysis::default();
        #[cfg(hybrid)]
        hybrid::tf_check::ORIGINAL
            .set(bind!(c"ssc_quant_all_bands", hybrid::tf_check::Quantize))
            .unwrap();
        for _frame in 0..64 {
            let mut samples = [0; 4];
            input.read_exact(&mut samples)?;
            assert_eq!(u32::from_le_bytes(samples), 864);
            let mut src = [0; 6912];
            input.read_exact(&mut src)?;
            for (x, chunk) in pcm.iter_mut().zip(src.chunks_exact(4)) {
                *x = i32::from_le_bytes(chunk.try_into().unwrap());
                assert!((-8388608..8388608).contains(x));
            }
            payload.fill(0);
            // SAFETY: 864 stereo sample pairs, fixed tested rates and ample
            // output storage. The vendor ABI has no output length argument.
            #[cfg(hybrid)]
            let calls = hybrid::BAND_CALLS.load(std::sync::atomic::Ordering::Relaxed);
            #[cfg(hybrid)]
            hybrid::prepare(
                analysis.process(&mut pcm.clone(), rate as u32).unwrap(),
                rate as u32,
            );
            let n = unsafe { encode(state, pcm.as_mut_ptr(), 864, payload.as_mut_ptr(), rate) };
            #[cfg(hybrid)]
            hybrid::verified();
            #[cfg(hybrid)]
            history_check::verify();
            #[cfg(hybrid)]
            assert!(hybrid::BAND_CALLS.load(std::sync::atomic::Ordering::Relaxed) > calls);
            assert!((4..=4096).contains(&n));
            #[cfg(hybrid)]
            {
                let predicted = hybrid::take_header(rate as u32, _frame);
                assert_eq!(payload[..4], predicted, "rate {rate} frame {_frame}");
                payload[..4].copy_from_slice(&predicted);
            }
            out.write_all(&n.to_le_bytes())?;
            out.write_all(&payload[..n as usize])?;
            out.flush()?;
        }
        #[cfg(hybrid)]
        {
            use std::sync::atomic::Ordering::Relaxed;
            eprintln!(
                "pitch calls {} {}",
                hybrid::DOWNSAMPLED.load(Relaxed),
                hybrid::SEARCH.load(Relaxed)
            );
            let calls = hybrid::DOWNSAMPLED.load(Relaxed);
            assert!((1..=64).contains(&calls));
            assert_eq!(hybrid::SEARCH.load(Relaxed), calls);
            assert_eq!(hybrid::REFINED.load(Relaxed), calls);
            assert_eq!(hybrid::ALLOCATIONS.load(Relaxed), 64);
            assert_eq!(hybrid::COMBS.load(Relaxed), 128);
            assert_eq!(hybrid::LIMITED.load(Relaxed), 512);
            assert_eq!(hybrid::FILTERS.load(Relaxed), 64);
            assert_eq!(hybrid::POWERS.load(Relaxed), 128);
            assert_eq!(hybrid::GAINS.load(Relaxed), 64);
            assert_eq!(hybrid::COMPLETED.load(Relaxed), 64);
            assert!(hybrid::SYMBOLS.load(Relaxed) > 64);
            let transforms = hybrid::MDCT_CALLS.load(Relaxed);
            assert_eq!(
                hybrid::SHAPED.load(Relaxed),
                64 + hybrid::SHORT.load(Relaxed)
            );
            assert_eq!(hybrid::LOGS.load(Relaxed), 64 + hybrid::SHORT.load(Relaxed));
            assert_eq!(transforms, 128 + 16 * hybrid::SHORT.load(Relaxed));
            assert!((1..=64).contains(&hybrid::SPREAD.load(Relaxed)));
            assert_eq!(hybrid::COARSE.load(Relaxed), 64);
            assert_eq!(hybrid::REFINEMENTS.load(Relaxed), 128);
            assert_eq!(hybrid::NORMALIZED.load(Relaxed), 64);
            assert_eq!(
                hybrid::HIGH_CALLS.load(Relaxed),
                if rate <= 229000 { 64 } else { 0 }
            );
            assert_eq!(
                hybrid::SELECTED.load(Relaxed),
                hybrid::PULSE_CALLS.load(Relaxed)
            );
            assert!(hybrid::SELECTED.load(Relaxed) > 0);
            eprintln!("Pulse vectors: {}", hybrid::PULSE_CALLS.load(Relaxed));
            assert!(transforms >= 128);
            eprintln!(
                "Rust calls: {transforms} MDCT, {} Haar, {} entropy",
                hybrid::HAAR_CALLS.load(Relaxed),
                hybrid::SYMBOLS.load(Relaxed)
            );
        }
        // One process per stream. The library owns its state until exit.
        return Ok(());
    }
    let sqrt = bind!(c"ssc_sqrt", unsafe extern "C" fn(u32) -> u32);
    let rcp = bind!(c"ssc_rcp", unsafe extern "C" fn(i32) -> i32);
    let rsqrt = bind!(c"ssc_rsqrt_norm", unsafe extern "C" fn(u32) -> u32);
    let header = bind!(
        c"set_data_frame_header",
        unsafe extern "C" fn(*mut u8, u32, u32, u32, u32, u32)
    );
    let patch = bind!(
        c"set_data_header",
        unsafe extern "C" fn(*mut u8, u32, u32, u32)
    );
    let mul = bind!(
        c"smull32_x86_scalable",
        unsafe extern "C" fn(i32, i32) -> i32
    );
    let hyst = bind!(
        c"ssc_hysteresis_decision",
        unsafe extern "C" fn(i32, *const i16, *const i16, i32, i32) -> i32
    );
    let tell = bind!(c"ssc_ec_tell_frac", unsafe extern "C" fn(*const u32) -> u32);
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut bytes = [0u8; 32];
    let mut input = io::stdin().lock();
    loop {
        use std::io::Read;
        if input.read(&mut bytes[..1])? == 0 {
            break;
        }
        input.read_exact(&mut bytes[1..])?;
        let [op, a, b, c, d, e, f, g] = std::array::from_fn(|i| {
            u32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap())
        });
        let mut buf = [0u8; 16];
        // SAFETY: these leaf functions only touch the documented buffers.
        // Bound all index arguments and supply naturally aligned arrays.
        let result = unsafe {
            match op {
                0 => {
                    header(buf.as_mut_ptr(), a, 0, b, c, d);
                    u32::from_le_bytes(buf[..4].try_into().unwrap())
                }
                1 => {
                    buf[..4].copy_from_slice(&a.to_le_bytes());
                    patch(buf.as_mut_ptr(), b, c, d);
                    u32::from_le_bytes(buf[..4].try_into().unwrap())
                }
                2 => mul(a as i32, b as i32) as u32,
                3 => {
                    assert!(b <= 3);
                    let limits = [c as i16, d as i16, e as i16];
                    let margins = [f as i16, g as i16, 30];
                    hyst(a as i32, limits.as_ptr(), margins.as_ptr(), 3, b as i32) as u32
                }
                4 => {
                    let mut state = [0u32; 16];
                    state[6] = a;
                    state[8] = b;
                    tell(state.as_ptr())
                }
                5 => sqrt(a),
                6 => rcp(a as i32) as u32,
                7 => rsqrt(a) & 65535,
                _ => panic!("bad operation"),
            }
        };
        out.write_all(&result.to_le_bytes())?;
    }
    out.flush()
}
