# Fold6 encoder notes

## Reference build

AArch64 ELF, 101,600 bytes. SHA-256 `90c4c1cbd59b0edb9df6d255acc1f752e542e0cb99d3de8e842afc7ca9914ce7`. Offsets below are ELF virtual addresses for this build only. The names come from its exported symbols. Each comparison runs locally with deterministic inputs.

## Direct comparisons

| Vendor routine | Address | Rust routine | Cases | Differences |
| --- | --- | --- | ---: | ---: |
| set_data_frame_header | 0xb504 | frame_header | 73,728 | 0 |
| set_data_header | 0xb4e8 | patch_header | 16,384 | 0 |
| smull32_x86_scalable | 0xfff8 | mul_high | 16,384 | 0 |
| ssc_hysteresis_decision | 0x759c | hysteresis | 16,384 | 0 |
| ssc_ec_tell_frac | 0xf7c0 | tell_frac | 16,384 | 0 |
| ssc_sqrt | 0x115c0 | sqrt | 65,536 | 0 |
| ssc_rcp | 0x114bc | reciprocal | 65,536 | 0 |
| ssc_rsqrt_norm | 0x11558 | rsqrt_norm | 49,152 | 0 |

The header sweep covers 18 rate arguments, 256 field values, eight flag arguments and both extension modes. The update test checks preservation of untouched bytes. The multiplier comparison uses the low 32 bits of the return register. The hysteresis test uses one fixed three-threshold table, including transitions in both directions. The entropy test injects only the words at offsets 24 and 32 of a zeroed context. It checks the result for normalized ranges, not complete arithmetic coding.

The host sends eight little-endian 32-bit words per test to the ARM64 probe and checks one returned word. The expected result is never sent to the probe.

## Full encoder observations

Each row comes from a fresh stream of 64 consecutive frames per driver. The input is 48 kHz stereo, 864 sample pairs per frame, 24-bit values in 32-bit containers. The stream progresses through silence, impulses, a ramp and deterministic noise. These are encoder arguments, not measured radio bitrates.

| Requested bps | Encoded bytes per frame | Byte 3 (hex) | Byte 2 bits 3–2 |
| ---: | ---: | --- | --- |
| 88,000 | 224 | f0 | 0 |
| 96,000 | 244 | f1 | 0 |
| 128,000 | 324 | f2 | 0 |
| 192,000 | 484 | f3 | 0 or 3 |
| 229,000 | 576 | f4 | 0 or 3 |
| 256,000 | 630 | f6 | 0 |
| 328,000 | 806 | f5 | 0 |

Both bridges returned matching bytes in all 448 comparisons. The native header model independently predicts the first two bytes, sequence nibble, low two bits of byte 2 and byte 3 for this corpus. The bridge test skips the two spectral bits. The hybrid test independently predicts all four bytes from rate, sequence and spectrum. The four-bit counter wraps every 16 frames. The encoder updates bytes 2 and 3 later in the encode path near 0xd10c.

## Entropy encoder

The encoder uses a 23-bit top value, normalizes at 2^15, and starts with 25 counted bits. Range bytes advance from the front and raw bits accumulate from the end. The final byte can be shared if the two regions do not overlap. The native API takes a caller-owned buffer. It rejects invalid inputs and insufficient space. Discard the encoder after an error.

The `entropy` command uses 4,096 deterministic scripts with 200,973 intermediate cost checks. Operations include ordinary and binary intervals, biased bits, inverse CDF tables, bounded integers, bypass bits, Laplace values, prefix patches, and shrinking. It also compares the saturated Laplace values and every byte after finalization.

The separate `ssc-hybrid` test executable exports Rust implementations of 11 entropy entry points for its own ARM64 process. It transfers the 52-byte coding state across each call. The main reference probe has no such exports. The hybrid run requires exactly 64 Rust finalizations per rate and checks every output byte against the unmodified OpenSSC reference. All 448 frames matched in the initial run. This still relies on Samsung for the signal processing and control flow.

## Frequency transforms

The long and short FFTs use 432 and 54 complex values with mixed radices 3×3×3×4×4 and 3×3×3×2 respectively. The MDCT consumes 108 overlap samples and 864 or 108 new samples. The Q31 window, twiddle and rotation tables are derived mathematically in `build.rs`. Rust uses integer arithmetic at runtime. The reference FFT writes 18 additional scratch words, which are reserved separately in the probe. A guard region checks for further writes. The Rust FFT produces exactly the requested length.

On 128 deterministic input vectors per block length, 373,248 scalar FFT, MDCT and Haar results agreed with the original library. The hybrid driver also exercised 1,120 Rust MDCT calls and 25,600 Haar calls on the seven-rate corpus. Haar was not observed in the two highest rate runs. The driver checks all packet bytes and reports invocation counts to stderr.

## Band energy and pulse coding

The hybrid build now replaces the square root, reciprocal, normalized inverse square root, stereo band energy measurement, band normalization, fine energy quantization and final refinement. The isolated inverse-root comparison checks the signed low 16 bits for inputs 16,384 through 65,535. The isolated reciprocal domain is positive signed 32-bit values. The energy block uses 22 bands per channel for the 48 kHz tests. Some input frames cause more than one energy measurement.

Signed pulse vectors are ranked with a symmetric integer recurrence. Counts outside the supported 32-bit space are rejected. The native tests exhaustively enumerate dimensions 2–7 and weights 1–6, checking that every ordinal occurs exactly once. The hybrid test now selects and ranks pulses in Rust. The ARM encoder still controls the band partitions and pulse budgets supplied to the selector.

## Stereo sweep

The `stress` run starts a fresh pair of encoders for every combination of rate and signal, with 64 consecutive frames per stream. The first eight fixtures change amplitude every eight frames and cover identical channels, opposite polarity, one silent channel, a quarter-cycle difference, independent noise, sparse impulses, a swept tone and alternating extremes. Three additional fixtures step through high frequencies and approach a common 21.25 kHz tone from silence or near full scale. All 4,928 synthetic frames matched. The original 448-frame set is separate.

## Spectral header decision

In the tested stereo mode, split bins 672..816 (exclusive end) of each 864-bin spectrum into four groups of 36 before normalization. Select the highest group from 3 down to 1 with combined channel amplitude strictly above 30,001, defaulting to 0. This matches the comparison near 0xd01c. The five lower rates call the last-band measurement once per frame. The two highest rates skip it and use zero. The hybrid probe checks the predicted four bytes before writing them into its output. At 192,000 both level histories produce flag 3 from frame 32 onwards, despite different flags before the transition. Earlier processing may still depend on history.

## Stereo input processing

The signed 24-bit, 48 kHz path analyzes 864 stereo pairs. Its biquad retains ten words across calls, including a carry that changes signedness at the block boundary. Power samples the first pair of each group of 32. The 256,000 and 328,000 paths use the same taps as 88,000 and 96,000 and compare filtered power with total power. The other five compare it with total minus filtered power. A direct frame test exposed this distinction at 256,000 even though the hybrid test passed with the vendor choosing the filter.

For each of eight subblocks the limiter counts individual samples exceeding the ceiling. At 25 or more, the stereo peak determines a shared Q22 gain. Attack is immediate, release is smoothed, and the lower of the current and prior envelope drives a 108-pair linear ramp. State belongs to a stream.

The frontend test compares 256 filter blocks and histories, 512 powers, 648 threshold decisions and 128 limiter blocks with state. A separate check inside that command compares the chosen ceiling and all 1,548,288 in-place PCM values from 896 calls to the original encoder with independent x86-64 Rust processing. The hybrid test requires 64 filters, 128 powers, 64 gains and 512 limiter calls per stream.

## Pitch correlation

The native autocorrelation kernel scales a 944-sample mono history, computes five 940-sample dot products, adds the remaining overlap at each lag and normalizes the result with a shared exponent. The coarse cross-correlation kernel processes whole groups of eight samples and four lags. The caller handles incomplete groups. The isolated pitch test includes signed extremes, silence, impulses, partial groups and wrapping products.

The pitch downsampler finds a common scale for the two 1,888-sample planes, mixes and decimates them into 944 samples, and applies a five-tap whitening filter. The coefficients come from fourth-order linear prediction with fixed-point division and bandwidth expansion. The independent pitch command compares 512 LPC coefficients and 120,832 downsampled values in addition to the correlation results.

The hybrid process replaces downsampling, the entire two-stage search and period refinement. The 77 stress streams exercised each function 4,704 times. Each level-up signal produced 32 calls, while the other signals produced 64 each.

## Pitch search and prefilter

A quarter-rate pass selects two candidates among 244 lags using normalized positive correlations. Tone detection checks for regularly spaced peaks and can move both candidates. A half-rate pass searches neighborhoods of radius two and interpolates the best peak. Reusing the same correlation workspace leaves one boundary neighbor from the previous frame. The native search retains that word per stream.

Period refinement tests submultiples up to 15 using a second supporting lag and a continuity adjustment. The 8,192 direct tests compare search offsets, corrected periods, unscaled gains, prefilter thresholds, enable decisions, gain indices and reconstructed gains. Eight distinct signal families include periodic, noisy, sparse and mixed histories. Refinement receives the reference offset in the isolated check so a failed search can be diagnosed separately.

The comb filter blends two symmetric five-tap filters over 108 samples before switching to the new taps. Its squared window is generated directly from the analytic window before fixed-point rounding. The pitch probe compares 110,592 filtered outputs covering bypass, fade-in, fade-out, fixed and changed periods. The test-only ARM call declares additional SIMD clobbers because the vendor assembly uses v8 through v11 as scratch registers.

## Continuous analysis

The native Analysis object consumes an interleaved frame, runs the limiter, handles silence, tracks 1,024 prior samples per channel and returns two 972-sample windows including the filtered overlap. The frontend command checks period, gain and the 216 retained overlap values after each of 896 calls to the unmodified reference. The hybrid probe also runs an independent copy of this path on the original PCM. At the first two long MDCT calls it checks every window sample and compares range, low, total, raw window and used bit count after the silence and pitch symbols. The separate frame preparation test checks the later silence budget adjustment.

## Spectral decisions and bit allocation

The 48 kHz mode uses 22 bands. Native mode data supplies the boundaries, Q3 log widths and two allocation curves. The log converter uses a fixed-point polynomial followed by per-band centering. Short windows are triggered by a rise in upper-band energy relative to a bidirectionally smoothed stereo history. The hybrid probe checks the short-window count against both transform and log conversion calls.

The allocator reserves stereo and skip signaling, interpolates between allocation curves, distributes remaining eighth-bits and splits the result between fine energy and shape. Rust derives stereo mode from the first 13 normalized bands. Trim uses the first eight correlations, stereo energy slope and a short-window bias. The 48 kHz mode starts intensity at the active band limit. Rust supplies the caps and reserves a raw anti-collapse bit on eligible short frames. The native boost pass derives and writes requests from long, current and reconstructed log energies. Its reserved cost controls whether trim fits before high-band propagation. The hybrid lab checks the trial range state, emitted bytes, trim presence and all allocation offsets. The independent encoder selects the alternate curve above 192 kbps.

For each supplied partition Rust applies the spreading rotation, initializes a dense pulse projection when needed, greedily adds remaining pulses and computes a mask of occupied blocks. Sparse transient inputs can use 16 blocks. The probe counts selection separately from pulse coding to detect a missed interposition.

The coarse energy stage compares independent and history-based coding using temporary range writer state. It selects by quantization penalty and then fractional bit cost. The hybrid probe requires one Rust call per frame. The standalone path uses the 22-band mode and normal prediction selection.

Frame::spectrum applies the long transform or eight interleaved short transforms to each channel. Below 192 kbps it clears bins 672 through 863. The UHQ gain stages overlap and truncate separately. The transform check compares 1,548,288 headroom outputs directly against the original routines. The hybrid check also compares the shaped spectra from independent PCM analysis at every pass, with the reference choosing whether to request the short pass.

SpreadState tracks the spectral average and high-band tap selection. The direct comparison exercises 15 band limits per stereo input and alternates tap updates. The hybrid driver checks that the reference calls the Rust routine in each test stream. Silent and transient frames can bypass this decision.

## Independent packet comparisons

The native frame loop takes only PCM, the configured bit rate, its own history and caller-owned output storage. It computes the pitch prefix, window choice, energy and time-frequency decisions, allocation, stereo shapes, final refinement and packet header. The separate hybrid probe checks masks, transformed coefficients, range state, output bytes and frame history at intermediate boundaries.

The `native` comparison matched 448 baseline packets and 4,928 stereo stress packets. The `soak` comparison matched another 3,808 packets through the helper protocol. Each of the seven rates ran for 544 frames without resetting between signals. This covers the internal sequence counter wrapping twice. The first 32 frames participate in byte comparisons and are excluded from timing. The comparison alternates which helper runs first.

In one release run at 192 kbps, median pipe round trips were 98.5 microseconds for Rust and 414.3 microseconds for the ARM64 helper under QEMU. The 95th percentiles were 122.0 and 483.3 microseconds. These measurements include pipe I/O and scheduling and exclude process startup, PCM generation, Bluetooth transport and playback buffering. Results vary with host load. Both encoders consume 18 ms of PCM per frame.

The library tests also compare fingerprints of the baseline streams without requiring the vendor files. The local differential tests compare all bytes directly. Live Bluetooth playback with the new helper, other firmware builds and other sample formats are outside these results.

## UHQ2 at 96 kHz

The offline UHQ2 implementation uses 864 stereo pairs per 9 ms frame. The reference rate argument is 584,000. A packet contains a four-byte header and 656 bytes of coded data. The complete packet stream is about 586.7 kbps before transport overhead.

The 96 kHz mode spans 22 bands ending at bin 864. Four high bands each have eight 18-bin subdivisions. The encoder searches from high to low for a combined stereo amplitude above 12,001. The header carries the number of omitted bands and the subdivision index. Transient detection uses the previous frame's active band count. This matters at abrupt changes in level.

At 291 kbps the encoder keeps the variable cutoff and uses 326 coded bytes. At 152 kbps it encodes 18 bands, uses the standard allocation curves with 96 kHz boundaries and adjusts three limiter thresholds’ output gains. The fixed four-byte header layout carries tag 6 and subdivision 7 at this rate. The 170-byte coded body follows it.

Run `ssc-lab uhq2` with the local reference described in the README. The comparison covers 12 groups of 64 packets, a continuous 1,024-packet stream and eight stress groups of 512 packets. All 5,888 complete packets at each rate matched the identified reference build (17,664 total). The two higher rates covered 32 cutoff combinations. A separate 544-frame regression checksum covers eight transitions and two sequence wraps using a continuous reference stream with per-frame bitrate selection. The native regression suite also checks a reference checksum, sequence wrap, malformed input and equality between raw and framed output.

These results cover synthetic PCM with a single reference build. They do not establish on-air compatibility, receiver behavior, perceived quality or end-to-end latency. No vendor library, Bluetooth capture or device address is required for the native test suite.
