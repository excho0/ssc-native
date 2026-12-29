# Import from a pinned source tree. Keep the device address in the host config.
{ pkgs, src, device, useNativeSSC ? true, useUHQ2 ? false, adaptiveUHQ2 ? false }:
let
  inherit (pkgs) lib;
  openSSC = builtins.fetchTarball {
    url = "https://codeload.github.com/sachk/openssc/tar.gz/2f91a1a57b61449ba6f1c3e71f1dc4e575c812a8";
    sha256 = "sha256-pINp0RlguwC7/aPbIkxNlOjQDCQhuOYugNdDUilZiFM=";
  };
  # QEMU needs JIT memory. Isolate it in a transient user service so
  # WirePlumber can keep MemoryDenyWriteExecute enabled.
  legacySSCPipeWire = (pkgs.callPackage (openSSC + "/nix/pipewire-ssc.nix") {}).overrideAttrs (old: {
    postInstall = old.postInstall + ''
      helper=$out/libexec/sscenc/sscenc-blob-run
      mv "$helper" "$helper-real"
      cat > "$helper" <<EOF_WRAPPER
#!${pkgs.runtimeShell}
exec ${pkgs.systemd}/bin/systemd-run --user --quiet --pipe --collect --wait --property=NoNewPrivileges=yes --property=RestrictAddressFamilies=AF_UNIX --setenv=SSCENC_BLOB_SO "$helper-real" "\$@"
EOF_WRAPPER
      chmod 0755 "$helper"
    '';
  });
  nativeSSC = pkgs.rustPlatform.buildRustPackage {
    pname = "ssc-native-helpers";
    version = "0.1.0";
    inherit src;
    cargoLock.lockFile = src + "/Cargo.lock";
    cargoBuildFlags = [ "--bin" "ssc-native-helper" "--bin" "ssc-uhq2-helper" ];
    doCheck = true;
  };
  # The SSC plugin has no codec_props. Pass the address only to its init
  # callback, leaving the configuration of every other codec untouched.
  sscPipeWire = if !useNativeSSC then legacySSCPipeWire else
    legacySSCPipeWire.overrideAttrs (old: {
      postPatch = old.postPatch + ''
        substituteInPlace spa/plugins/bluez5/media-sink.c \
          --replace-fail $'\t\t\t\tthis->codec_props,\n\t\t\t\tthis->transport->write_mtu);' \
                         $'\t\t\t\tthis->codec->id == SPA_BLUETOOTH_AUDIO_CODEC_SSC ? (void *)this->transport->device->address : this->codec_props,\n\t\t\t\tthis->transport->write_mtu);'
        substituteInPlace spa/plugins/bluez5/sscenc/include/ssc/encoder.h \
          --replace-fail 'uint8_t bits_per_sample;' 'uint8_t bits_per_sample, native, adaptive;' \
          --replace-fail 'void sscenc_reset(sscenc_encoder *enc);' 'void sscenc_reset(sscenc_encoder *enc);
void sscenc_queue(sscenc_encoder *enc, uint32_t bytes);'
        substituteInPlace spa/plugins/bluez5/sscenc/encoder.c \
          --replace-fail 'cfg->bits_per_sample = 24;' 'cfg->bits_per_sample = 24; cfg->native = 0; cfg->adaptive = 0;' \
          --replace-fail 'uint16_t seq;' 'uint16_t seq; uint32_t unsent;' \
          --replace-fail 'enc->cfg = *cfg;' 'enc->cfg = *cfg; enc->unsent = UINT32_MAX;' \
          --replace-fail 'sscenc_encoder *sscenc_create(const sscenc_config *cfg)' \
          'void sscenc_queue(sscenc_encoder *enc, uint32_t bytes) { enc->unsent = bytes; }
sscenc_encoder *sscenc_create(const sscenc_config *cfg)' \
          --replace-fail 'frame_count = (uint32_t)frame_samples;' \
          'if (enc->cfg.native && out_cap < sscenc_frame_bound(&enc->cfg, frame_samples))
        return SSCENC_ENOSPC;
    uint32_t queued = enc->unsent;
    enc->unsent = UINT32_MAX;
    frame_count = (uint32_t)frame_samples;' \
          --replace-fail 'write_full(enc->blob_in, pcm, pcm_bytes) < 0)' \
          '(enc->cfg.adaptive && write_full(enc->blob_in, &queued, sizeof(queued)) < 0) ||
        write_full(enc->blob_in, pcm, pcm_bytes) < 0)' \
          --replace-fail 'channels, bits, bitrate, (char *)NULL);' 'channels, bits, enc->cfg.adaptive ? (enc->cfg.sample_rate == 96000 ? "adaptive" : "hifi") : bitrate, (char *)NULL);' \
          --replace-fail 'execl(SSCENC_BLOB_HELPER, SSCENC_BLOB_HELPER,' \
          'const char *helper = enc->cfg.native ? "${nativeSSC}/bin/ssc-native-helper" : SSCENC_BLOB_HELPER;
        execl(helper, helper,'
        substituteInPlace spa/plugins/bluez5/a2dp-codec-ssc.c \
          --replace-fail 'if (sscenc_config_basic(&this->cfg, rate, (uint8_t)channels, profile->bitrate) != SSCENC_OK)' \
          'const char *target = getenv("SSC_NATIVE_DEVICE");
           const char *requested = getenv("SSC_NATIVE_RATE");
           const bool native = target && props && spa_streq(target, (const char *)props)
               && channels == 2 && profile->frame_samples == SSCENC_FRAME_SAMPLES;
           const bool high = requested && spa_streq(requested, "229000")
               && mtu >= sizeof(struct rtp_header) + 576;
           if (native && mtu < sizeof(struct rtp_header) + 484)
               goto fail;
           if (sscenc_config_basic(&this->cfg, rate, (uint8_t)channels,
               native ? (high ? 229000 : 192000) : profile->bitrate) != SSCENC_OK)' \
          --replace-fail 'this->enc = sscenc_create(&this->cfg);' \
          'this->cfg.native = native;
           this->cfg.adaptive = native && requested && spa_streq(requested, "hifi")
               && conf->capabilities == SSC_CAP_BASIC_48K;
           this->enc = sscenc_create(&this->cfg);' \
          --replace-fail '(void)unsent;' \
          'struct impl *this = data;
           if (this->cfg.adaptive) {
               sscenc_queue(this->enc, unsent >= UINT32_MAX ? UINT32_MAX - 1 : (uint32_t)unsent);
               return 0;
           }'
      '' + lib.optionalString useUHQ2 ''
        cd spa/plugins/bluez5
        # Anonymous SelectConfiguration keeps 48 kHz. Only the device-aware
        # switch requests UHQ2, with a single HiFi retry after rejection.
        substituteInPlace bluez5-dbus.c \
          --replace-fail 'struct spa_bt_codec_switch {' 'struct spa_bt_codec_switch {
    bool ssc_uhq_pending, ssc_retry_hifi;' \
          --replace-fail 'static void codec_switch_reply(DBusPendingCall *pending, void *user_data)' \
          'static bool ssc_uhq_peer(const struct spa_bt_remote_endpoint *ep)
{
    static const uint8_t prefix[] = {0x75,0,0,0,3,1};
    const char *target = getenv("SSC_NATIVE_DEVICE");
    return ep && ep->device && ep->device->address && target &&
        spa_streq(target, ep->device->address) && spa_streq(getenv("SSC_UHQ2"), "1") &&
        ep->capabilities && ep->capabilities_len == 7 &&
        memcmp(ep->capabilities, prefix, sizeof(prefix)) == 0 &&
        (ep->capabilities[6] & 0x0e) == 0x0e;
}
static void codec_switch_reply(DBusPendingCall *pending, void *user_data)' \
          --replace-fail $'\tcodec_switch_resume(sw);\n}\n\nstatic bool codec_switch_configure_a2dp' \
          '    if (sw->failed && sw->ssc_uhq_pending && !sw->canceled && sw->path_idx > 0) {
        spa_log_warn(monitor->log, "SSC UHQ2 rejected, retrying HiFi");
        sw->failed = false;
        sw->ssc_retry_hifi = true;
        sw->path_idx--;
    }
    sw->ssc_uhq_pending = false;
    codec_switch_resume(sw);
}

static bool codec_switch_configure_a2dp' \
          --replace-fail $'\tconfig_size = res;\n\n\tspa_log_debug(monitor->log, "media codec switch %p: configuration %d", sw, config_size);' \
          '    config_size = res;
    if (codec->id == SPA_BLUETOOTH_AUDIO_CODEC_SSC && !sink && !sw->ssc_retry_hifi &&
            config_size == 7 && config[6] == 0x0c && ssc_uhq_peer(ep)) {
        config[6] = 0x0e;
        sw->ssc_uhq_pending = true;
        spa_log_info(monitor->log, "Requesting SSC UHQ2 96000 Hz 584000 bps");
    }
    spa_log_debug(monitor->log, "media codec switch %p: configuration %d", sw, config_size);' \
          --replace-fail $'\t\t\tfound_profiles |= t->profile;' \
          '            if (codec->id == SPA_BLUETOOTH_AUDIO_CODEC_SSC &&
                    (t->profile & SPA_BT_PROFILE_A2DP_SINK) &&
                    t->configuration_len == 7 && t->configuration) {
                bool want_uhq = false;
                spa_list_for_each(ep, &device->remote_endpoint_list, device_link) {
                    if (ep->uuid && (spa_bt_profile_from_uuid(ep->uuid) & SPA_BT_PROFILE_A2DP_SINK)
                            && ssc_uhq_peer(ep)) {
                        want_uhq = true;
                        break;
                    }
                }
                if (want_uhq != ((((uint8_t *)t->configuration)[6] & 2) != 0))
                    continue;
            }
            found_profiles |= t->profile;'
        substituteInPlace a2dp-codec-ssc.c \
          --replace-fail '.capabilities = profile->capabilities,' \
          '.capabilities = spa_streq(getenv("SSC_UHQ2"), "1") ? SSC_CAP_UHQ_TEST : profile->capabilities,' \
          --replace-fail 'if ((capabilities & SSC_CAP_HIFI_24) == 0 ||' \
          'if (capabilities & SSC_CAP_UHQ2)
        return capabilities == SSC_CAP_UHQ_TEST && spa_streq(getenv("SSC_UHQ2"), "1");
    if ((capabilities & SSC_CAP_HIFI_24) == 0 ||' \
          --replace-fail 'info->info.raw.rate = (uint32_t)rate;' \
          'info->info.raw.rate = (conf->capabilities & SSC_CAP_UHQ2) ? 96000 : (uint32_t)rate;' \
          --replace-fail 'if (rate != 48000 || channels == 0 || channels > 2)' \
          'const bool uhq = (conf->capabilities & SSC_CAP_UHQ2) != 0;
    if (rate != (uhq ? 96000u : 48000u) || channels == 0 || channels > 2)' \
          --replace-fail 'if (native && mtu < sizeof(struct rtp_header) + 484)' \
          'if (uhq && (!native || mtu < sizeof(struct rtp_header) + 660))
               goto fail;
           if (native && mtu < sizeof(struct rtp_header) + 484)' \
          --replace-fail 'this->enc = sscenc_create(&this->cfg);' \
          'if (uhq)
               this->cfg.adaptive = native && spa_streq(getenv("SSC_UHQ2_ADAPTIVE"), "1");
           this->enc = sscenc_create(&this->cfg);' \
          --replace-fail 'native ? (high ? 229000 : 192000) : profile->bitrate' \
          'uhq ? 584000 : native ? (high ? 229000 : 192000) : profile->bitrate'
        substituteInPlace sscenc/encoder.c \
          --replace-fail 'sample_rate != 44100 && sample_rate != 48000)' \
          'sample_rate != 44100 && sample_rate != 48000 && !(sample_rate == 96000 && channels == 2 && bitrate == 584000))' \
          --replace-fail 'cfg->sample_rate != 44100 && cfg->sample_rate != 48000)' \
          'cfg->sample_rate != 44100 && cfg->sample_rate != 48000 && !(cfg->native && cfg->sample_rate == 96000 && cfg->channels == 2 && cfg->bitrate == 584000))' \
          --replace-fail 'rate = budget_rate(cfg->sample_rate);' \
          'if (cfg->sample_rate == 96000 && cfg->bitrate == 584000 && frame_samples == SSCENC_FRAME_SAMPLES)
        return 660;
    rate = budget_rate(cfg->sample_rate);' \
          --replace-fail 'const char *helper = enc->cfg.native ?' \
          'const char *helper = enc->cfg.sample_rate == 96000 ? "${nativeSSC}/bin/ssc-uhq2-helper" : enc->cfg.native ?'
        cd ../../..
      '';
    });
  sscEnv = {
    SSCENC_BLOB_SO = "%h/.local/share/openssc/libScalable_Encoder.so";
  } // lib.optionalAttrs useNativeSSC {
    SSC_NATIVE_RATE = "hifi"; # Adaptive 192/128/88. Use "229000" for fixed 229.
    SSC_NATIVE_DEVICE = device;
  } // lib.optionalAttrs (useNativeSSC && useUHQ2) {
    SSC_UHQ2 = "1";
  } // lib.optionalAttrs (useNativeSSC && useUHQ2 && adaptiveUHQ2) {
    SSC_UHQ2_ADAPTIVE = "1";
  };
in {
  package = sscPipeWire;
  environment = sscEnv;
}
