# SSC Native

[![Native Rust](https://github.com/excho0/ssc-native/actions/workflows/native.yml/badge.svg)](https://github.com/excho0/ssc-native/actions/workflows/native.yml)
[NixOS setup and rollback](NIXOS.md) · [Roadmap](ROADMAP.md) · [Milestones](https://github.com/excho0/ssc-native/milestones) · [Research](RESEARCH.md)

An independent Rust implementation of the SSC audio encoder for Linux. Both native helpers run without QEMU, a vendor library, a phone or a network connection. The optional comparison tools use an ARM64 reference process.

| Mode | Stereo input | Frame duration | Offline reference checks |
| --- | --- | ---: | ---: |
| SSC HiFi and fixed modes | 48 kHz, 24-bit | 18 ms | 9,184 packets |
| Experimental SSC UHQ2 | 96 kHz, 24-bit | 9 ms | 17,664 fixed-rate packets |

## PipeWire on NixOS (experimental)

The [optional integration](nix/pipewire.nix) builds both Rust helpers together and patches the OpenSSC PipeWire package. It targets PipeWire 1.6.5. The standalone helpers do not change system settings. Keep your device address in your own host configuration.

This example pins the revision used for the [hardware checks](NIXOS.md#validation-scope). Replace the sample address in your local host configuration. See the [installation and diagnostics guide](NIXOS.md).

```nix
{ pkgs, ... }:
let
  src = builtins.fetchTarball {
    url = "https://codeload.github.com/excho0/ssc-native/tar.gz/55af7c8b975f4ba5d81ba7a865f2d2c60b98d09d";
    sha256 = "sha256-AxGv2j96QBAurb+nOjLZLr40hqdfwzAC3bfNojn0/NA=";
  };
  ssc = import (src + "/nix/pipewire.nix") {
    inherit pkgs src;
    device = "02:00:00:00:00:01";
    useUHQ2 = false;
    adaptiveUHQ2 = false;
  };
in {
  hardware.bluetooth.enable = true;
  security.rtkit.enable = true;
  services.pipewire.enable = true;
  services.pipewire.pulse.enable = true;
  services.pipewire.wireplumber.enable = true;
  services.pipewire.package = ssc.package;
  services.pipewire.wireplumber.package = pkgs.wireplumber.override { pipewire = ssc.package; };
  systemd.user.services.pipewire.environment = ssc.environment;
  systemd.user.services.pipewire-pulse.environment = ssc.environment;
  systemd.user.services.wireplumber.environment = ssc.environment;
}
```

The selected device defaults to adaptive 48 kHz HiFi. Set `useUHQ2 = true` to request 96 kHz at 584 kbps on a compatible endpoint. Rebuild, reconnect and inspect the sink rate and helper arguments. An explicit negotiation rejection triggers one HiFi retry. A transport MTU below 672 bytes prevents UHQ2 initialization. Disable UHQ2 and rebuild for HiFi if playback fails. Other SSC devices retain the upstream legacy path, which requires a separately supplied vendor library and QEMU. No vendor binary is bundled.

### Adaptive UHQ2 (opt-in)

Enable both `useUHQ2` and `adaptiveUHQ2` on the selected device. To return to fixed 584 kbps, set only `adaptiveUHQ2 = false;` and rebuild. All modes retain the 96 kHz clock and a single encoder history.

| Nominal kbps | SSC bytes | With RTP |
| ---: | ---: | ---: |
| 584 | 660 | 672 |
| 291 | 330 | 342 |
| 152 | 174 | 186 |

The helper starts at 584 kbps. It steps down after 12 consecutive readings of at least four current RTP packets waiting for transmission (108 ms), and steps up after 112 readings of at most one packet (1.008 s). Intermediate or missing samples reset the counters. Without queue feedback it holds its current rate. Each change reports the rates and queue size on stderr. These are experimental host-side thresholds. Queue depth does not directly measure RF quality or receiver loss. Validate transitions on the target earbuds before relying on the feature.

The framed helper accepts `96000 2 24 adaptive`. Insert the previous unsent byte count as a little-endian u32 after the pair count, using 0xffffffff for unknown. Read each output size before its packet. Fixed-rate commands accept `584000`, `291000` or `152000` without the queue field. Raw mode stays fixed at 584 kbps. Rust callers can use `Encoder::encode_at` with the selected bitrate and a 660-byte buffer.

## Encode UHQ2 locally

```sh
cargo build --release --locked
./target/release/ssc-uhq2-helper --raw < stereo96.pcm > audio.ssc
```

Supply headerless, interleaved 96 kHz stereo PCM with each signed 24-bit sample sign-extended into a little-endian 32-bit word. Each complete block of 864 stereo pairs (6,912 bytes) produces one 660-byte SSC packet. A truncated final block is an error. The raw output contains no RTP or file container.

For a framed pipe use `ssc-uhq2-helper 96000 2 24 584000` with the protocol below. For Rust callers, `ssc_native::uhq2::Encoder::default()` provides one encoder per stream. Call `encode` with a mutable array of 1,728 samples and a 660-byte output array. The limiter may modify the samples.

## Encode 48 kHz stereo

The standard helper accepts fixed rates of 88, 96, 128, 192, 229, 256 and 328 kbps. Rate availability in the encoder does not imply receiver support. See the adaptive HiFi notes below.

```sh
nix build
./result/bin/ssc-native-helper 48000 2 24 192000 < frames.bin > packets.bin
```

The same program is available under `target/release` after `cargo build --release --locked`. It uses the OpenSSC helper pipe format. The four arguments are the sample rate, channels, bit depth and fixed bit rate. All integers use little-endian byte order.

- On startup the helper writes a 32-bit zero status.
- Each input frame begins with a 32-bit pair count of 864 followed by 1,728 interleaved signed 32-bit words in the range −8,388,608 to 8,388,607.
- Each reply begins with a 32-bit packet length followed by the complete SSC packet including its four-byte header. Close stdin between frames to end the stream.

For direct use, create one `ssc_native::codec::Codec::default()` per stream, then call `encode(&mut pcm, rate, &mut packet)` with a fresh input frame and an output buffer of at least 806 bytes. The return value gives the number of bytes written. The limiter may modify the input.

Building the project leaves Bluetooth, PipeWire and NixOS configuration untouched. The helper is an offline alternative to the existing launcher. No live endpoint is registered.

## Run the native tests

```sh
cargo test --locked
nix flake check
```

The library in `src/lib.rs` is dependency-free, uses `no_std`, and forbids unsafe code. The Nix checks build the host program and Rust ARM64 probe, then exercise the PipeWire plugin with simulated queue feedback. No vendor files are needed.

## Compare with a local reference

The reference setup uses [OpenSSC at 2f91a1a](https://github.com/sachk/openssc/tree/2f91a1a57b61449ba6f1c3e71f1dc4e575c812a8) as an external test baseline. Its installed helper and Android compatibility shims are used at runtime. No upstream source or Samsung binaries are vendored here.

On the configured NixOS host, the defaults are the encoder at `~/.local/share/openssc/libScalable_Encoder.so` and the OpenSSC directory under the active PipeWire package. For another layout set `SSCENC_BLOB_SO` and `OPENSSC_DIR` (the directory containing `shims/` and `aarch64/ssc_blob_helper`). Use trusted local files. The CLI checks the encoder digest before running the probe. The probe calls inferred C interfaces and is specific to this build. QEMU user mode is not a security sandbox.

```sh
nix develop
cargo build --locked --release
timeout 60 target/release/ssc-lab verify
timeout 60 target/release/ssc-lab frames
timeout 60 target/release/ssc-lab entropy
timeout 60 target/release/ssc-lab transform
timeout 120 target/release/ssc-lab partition
timeout 60 target/release/ssc-lab frontend
timeout 60 target/release/ssc-lab pitch
timeout 60 target/release/ssc-lab hybrid
timeout 120 target/release/ssc-lab stress
timeout 120 target/release/ssc-lab native
timeout 120 target/release/ssc-lab soak
timeout 120 target/release/ssc-lab uhq2
```

The `native`, `soak` and `uhq2` comparisons need only the OpenSSC reference and QEMU on the reference side. The other commands use the ARM64 probe. The shell exports `SSC_PROBE`. Alternatively pass the path to the ARM64 executable after the subcommand. Failure or a mismatch returns a nonzero exit status.

| Command | What the comparison establishes |
| --- | --- |
| verify | Native Rust outputs match eight isolated Samsung routines for the tested inputs. |
| frames | A Rust FFI driver and OpenSSC's helper produce identical bytes using the same vendor encoder. The host also checks packet length and the predictable header fields. |
| entropy | Compare the native x86-64 range encoder against standalone ARM64 operations, including intermediate costs and complete buffers. |
| transform | Check FFT, MDCT and Haar results at both block lengths against the ARM64 routines. Compare every stereo headroom bin for 128 inputs at each of seven rates. Check 1,920 spread decisions and running statistics. |
| partition | Compare recursive partition coding and the time-frequency wrapper on 11,264 cases, including mask, balance, cost, coefficients and final range bytes. |
| frontend | Compare native filter samples, history, power, gain, limiter ramps, in-place PCM, pitch state and overlap history with the unmodified ARM64 encoder. |
| pitch | Compare fixed and variable overlap correlations, normalization, coarse lag scores, LPC, downsampling and comb filters for 128 signals. Compare lag selection, period refinement and gain quantization on 8,192 additional histories. |
| hybrid | Replace filtering, power, gain, limiting, pitch search, refinement and comb filtering, entropy, transform, spectral shaping, band energy, normalization, coarse prediction, refinement, short-window decisions, bit allocation, spreading decisions and pulse quantization in a separate ARM64 test process with Rust and compare complete SSC frames against the unchanged reference. |
| stress | Compare eleven stereo scenarios at seven rates using the hybrid driver. |
| native | Compare every byte of 5,376 complete packets from the independent Rust library with the local reference. |
| soak | Compare 544 consecutive packets per rate across both pipe helpers. Time 512 requests per rate after warmup. |

See [research notes](RESEARCH.md) for methods, scope and results.

### Experimental adaptive HiFi mode

Run `ssc-native-helper 48000 2 24 hifi` only with the matching PipeWire adapter.
In this mode each frame starts with the usual little-endian pair count, then a
little-endian u32 giving the previous unsent byte count (0xffffffff if unknown),
then the usual PCM words. Fixed-rate commands retain the original protocol.
Reserve 484 bytes for every reply payload, plus 12 bytes for RTP at the sink.

The first rate is 192 kbps. Six consecutive queue samples of at least 1,984
bytes lower the rate one step to 128 and then 88 kbps. Each 56 consecutive
samples of 496 bytes or less restores one step. Missing or intermediate readings
break both runs. One encoder retains stream history across all transitions.
These thresholds are experimental Linux policy. The Fold6 rate table for
HiFi with bit 0x08 set contains 192, 192, 128 and 88 kbps across four load
levels. 229 remains a separate fixed-rate experiment. The 256 and 328 fixed
profiles produced distorted audio on the test earbuds in the 48 kHz mode.
