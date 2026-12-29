# SSC Native on NixOS

Start with **HiFi Adaptive, 48 kHz, 24-bit stereo**. On the tested Galaxy Buds4 Pro this profile starts at 192 kbps and reduces the rate if the sender queue stays full. Keep UHQ2 off unless you want to evaluate 96 kHz playback.

## Install

The tested stack uses x86_64 Linux, NixOS with flakes, PipeWire 1.6.5, WirePlumber 0.5.15 and BlueZ. The integration patches a private PipeWire interface. Recheck it when updating nixpkgs. Allow time for a source build. The native path requires no phone or vendor binary.

1. Confirm that ordinary Bluetooth playback works. Find the paired device with `bluetoothctl devices Paired`. Keep its address out of public commits.
2. Save the current system generation and back up your host configuration. Merge the [module example](README.md#pipewire-on-nixos-experimental) into the existing host config, replacing the sample address. If your host already declares a package or a service environment, merge the values in a single definition.
3. Build before activating. From the host flake directory, use the configuration name from your flake.

```sh
host=YOUR_HOST
nixos-rebuild build --flake ".#$host"
sudo nixos-rebuild switch --flake ".#$host"
```

4. Reconnect the earbuds and play audio at a comfortable volume. Select the Samsung SSC A2DP profile and the earbuds as the application output. Switching generations can interrupt active playback.

## Verify a stream

Use `pactl` from the PulseAudio client tools while music is playing.

```sh
pactl list short sinks
pactl list short sink-inputs
pactl list sinks | grep -E 'Name: bluez|api.bluez5.codec|Sample Specification|State:'
ps -C ssc-native-helper -C ssc-uhq2-helper -o pid,ppid,args
journalctl --user -b -u wireplumber -u pipewire -u pipewire-pulse -n 60
```

Match the second column of the application stream to the first column of the Bluetooth sink. Look for `RUNNING`, `ssc`, and `s24-32le 2ch 48000Hz`. A 44.1 kHz application stream can feed this sink through PipeWire resampling. The argument `48000 2 24 hifi` identifies the adaptive policy. It cannot establish the instantaneous bitrate. Check for device addresses before sharing logs.

| Profile | Helper argument | Nominal kbps | SSC bytes per packet | Frame time |
| --- | --- | --- | --- | --- |
| HiFi Adaptive | `hifi` | 192 / 128 / 88 | 484 / 324 / 224 | 18 ms |
| UHQ2 fixed | `584000` | 584 | 660 | 9 ms |
| UHQ2 Adaptive | `adaptive` | 584 / 291 / 152 | 660 / 330 / 174 | 9 ms |

The helper adds a four-byte length to each output packet. The transport instead adds a 12-byte RTP header. Packet overhead and rounding cause actual byte rates to differ from the nominal codec rate. Keep enough MTU for the largest packet, 496 bytes for adaptive HiFi or 672 for UHQ2.

## Troubleshooting and rollback

- **The player advances with no sound.** If the sink is suspended and the player has no stream, pause and resume playback. If needed, quit and reopen the player, then select the local output. This restored Spotify after a rebuild on the test host.
- **Mono or 32 kHz output.** Close microphone clients using the headset and select the SSC A2DP playback profile. Reconnect if only a call profile is available.
- **Unstable UHQ2.** Set both UHQ2 flags to false and rebuild. Rejection during negotiation allows one HiFi retry. Failure during initialization, such as insufficient MTU, may require manual rollback.
- **Return to fixed HiFi.** Keep UHQ2 off and use `ssc.environment // { SSC_NATIVE_RATE = "192000"; }` as the environment for all three user services. Restore `ssc.environment` for adaptive playback.
- **Remove the integration.** Restore the saved host configuration, rebuild and reconnect. If switching fails, boot the saved generation and restore the previous configuration before the next rebuild.

## Validation scope

One Galaxy Buds4 Pro pair on the stack above was tested with [revision 55af7c8](https://github.com/excho0/ssc-native/tree/55af7c8b975f4ba5d81ba7a865f2d2c60b98d09d). HiFi Adaptive produced 333 packets at the 192 kbps setting in a six-second playback sample. UHQ2 Adaptive produced 667 packets at the 584 kbps setting in a separate six-second sample. These are encoder-side observations. The fixed 256 and 328 kbps modes at 48 kHz produced audible distortion on this pair.

Run `nix flake check` from the project checkout to exercise the native code and the actual SSC plugin without a Bluetooth connection. The transport check uses synthetic stereo PCM and simulated queue readings. It validates selection, device filtering at initialization, short buffers, MTU limits, RTP sequence and timing, and both rate ladders. BlueZ negotiation, helper crash recovery and radio congestion require separate testing. Firmware coverage, over-the-air packet loss and end-to-end latency remain unverified.
