#[path = "partition_vectors.rs"]
mod vectors;
pub fn probe(handle: *mut std::ffi::c_void) {
    use super::dlsym;
    use std::io::Write;
    type Writer = *mut u64;
    #[repr(C)]
    struct Context {
        reserved: u64,
        mode: *const u8,
        band: i32,
        unused: i32,
        spread: i32,
        tf: i32,
        writer: Writer,
        remaining: i32,
        pad: [u32; 8],
    }
    macro_rules! symbol {
        ($name:expr,$t:ty) => {{
            let address = unsafe { dlsym(handle, $name.as_ptr()) };
            assert!(!address.is_null());
            unsafe { std::mem::transmute::<*mut std::ffi::c_void, $t>(address) }
        }};
    }
    let create = symbol!(
        c"ssc_custom_mode_create",
        unsafe extern "C" fn(i32, i32, *mut i32) -> *const u8
    );
    let init = symbol!(
        c"ssc_ec_enc_init",
        unsafe extern "C" fn(Writer, *mut u8, u32)
    );
    let done = symbol!(c"ssc_ec_enc_done", unsafe extern "C" fn(Writer));
    let tell = symbol!(c"ssc_ec_tell_frac", unsafe extern "C" fn(Writer) -> u32);
    let mut error = -1;
    let mode = unsafe { create(48000, 864, &mut error) };
    assert!(!mode.is_null() && error == 0);
    // Known Fold6 build only. The internal recursive entry is at 0x9460,
    // relative to the exported all-bands function at 0x8898.
    type Encode = unsafe extern "C" fn(*mut Context, *mut i16, i32, i32, i32, i32, i32, i32) -> u32;
    let base = unsafe { dlsym(handle, c"ssc_quant_all_bands".as_ptr()) };
    assert!(!base.is_null());
    let encode =
        unsafe { std::mem::transmute::<*mut std::ffi::c_void, Encode>(base.wrapping_add(0xbc8)) };
    // The outer mono wrapper starts at 0x9038. Its penultimate argument
    // is an optional scratch pointer, unused by this encoder build.
    type Band =
        unsafe extern "C" fn(*mut Context, *mut i16, i32, i32, i32, i32, *mut i16, i32) -> u32;
    let encode_band =
        unsafe { std::mem::transmute::<*mut std::ffi::c_void, Band>(base.wrapping_add(0x7a0)) };
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    vectors::cases(
        &super::mode_data::EDGES,
        |band, spread, blocks, bits, remaining, tf, x| {
            let mut state = [0u64; 16];
            let mut data = [0; 512];
            let mut c = Context {
                reserved: 0,
                mode,
                band: band as i32,
                unused: 0,
                spread: spread as i32,
                tf: tf.unwrap_or(0),
                writer: state.as_mut_ptr(),
                remaining,
                pad: [0; 8],
            };
            unsafe {
                init(c.writer, data.as_mut_ptr(), 512);
                let mask = if tf.is_some() {
                    encode_band(
                        &mut c,
                        x.as_mut_ptr(),
                        x.len() as i32,
                        bits,
                        blocks as i32,
                        32767,
                        std::ptr::null_mut(),
                        (1 << blocks) - 1,
                    )
                } else {
                    encode(
                        &mut c,
                        x.as_mut_ptr(),
                        x.len() as i32,
                        bits,
                        blocks as i32,
                        3,
                        32767,
                        (1 << blocks) - 1,
                    )
                };
                let cost = tell(c.writer);
                done(c.writer);
                for v in [mask, c.remaining as u32, cost] {
                    out.write_all(&v.to_le_bytes()).unwrap();
                }
                out.write_all(&data).unwrap();
                for &v in x.iter() {
                    out.write_all(&v.to_le_bytes()).unwrap();
                }
            }
        },
    );
    out.flush().unwrap();
}
