# SSC Native roadmap

[Milestones](https://github.com/excho0/ssc-native/milestones) · [Open issues](https://github.com/excho0/ssc-native/issues)

The goal is reliable SSC playback on Linux. We verify the encoder, Bluetooth transport and receiver separately. Milestones describe acceptance criteria and carry no promised dates.

## [v0.1 · Native encoders](https://github.com/excho0/ssc-native/milestone/1)

- [x] Verify [48 kHz stereo and adaptive HiFi](https://github.com/excho0/ssc-native/issues/1) with deterministic packets and queue simulations.
- [x] Implement [96 kHz UHQ2 at 584 kbps](https://github.com/excho0/ssc-native/issues/2) and compare 5,888 packets against a local ARM64 reference.

**Exit criteria** include passing native tests, reference comparisons, an executable helper for each mode and a reproducible Nix build. See [research notes](RESEARCH.md).

## [v0.2 · PipeWire integration](https://github.com/excho0/ssc-native/milestone/2)

- [x] Package both native helpers and the [opt-in PipeWire integration](nix/pipewire.nix) from a single source tree.
- [x] [Negotiate UHQ2 separately](https://github.com/excho0/ssc-native/issues/3) and validate sample format, packet timing and available transport capacity.
- [x] [Exercise the plugin](tests/pipewire.c) with synthetic PCM, short buffers, simulated congestion and repeated initialization.
- [ ] [Test fallback and reconnects](https://github.com/excho0/ssc-native/issues/4) with a simulated transport and an explicit device allowlist.

**Exit criteria** include rejecting incompatible configurations before sending audio, preserving other devices and recovering the previous profile after failure.

## [v0.3 · Hardware validation](https://github.com/excho0/ssc-native/milestone/3)

- [ ] [Verify receiver behavior](https://github.com/excho0/ssc-native/issues/5) with matched-volume listening and sanitized transport measurements.
- [x] Implement opt-in UHQ2 queue feedback and compare continuous rate changes against the offline reference.
- [ ] [Evaluate adaptive UHQ2](https://github.com/excho0/ssc-native/issues/6) at 584, 291 and 152 kbps and measure recovery under congestion.

**Exit criteria** include a published test matrix with firmware, negotiated mode, sustained playback, packet loss and latency results. Mark unverified devices explicitly.

## [v1.0 · Stable Linux release](https://github.com/excho0/ssc-native/milestone/4)

- [x] Document [NixOS activation, diagnostics, observed device behavior and rollback](NIXOS.md).
- [ ] [Package and document](https://github.com/excho0/ssc-native/issues/7) installation, diagnostics, supported hardware and rollback.
- [ ] [Define the stable interface](https://github.com/excho0/ssc-native/issues/8) and review release checks and distribution terms.

**Exit criteria** include a reproducible clean install, a documented compatibility policy and a tested rollback path.
