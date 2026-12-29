// Offline ABI test for the real PipeWire 1.6.5 plugin. No system audio or
// D-Bus.
#define _GNU_SOURCE
#ifdef NDEBUG
#undef NDEBUG
#endif
#include "media-codecs.h"
#include <assert.h>
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static char device[] = "02:00:00:00:00:01";
static char other[] = "02:00:00:00:00:02";

static void stream(const struct media_codec *codec, bool uhq, bool adaptive) {
  uint8_t caps[A2DP_MAX_CAPS_SIZE], config[A2DP_MAX_CAPS_SIZE];
  int n = codec->fill_caps(codec, 0, NULL, caps);
  assert(n == 7 && caps[6] == (getenv("SSC_UHQ2") ? 14 : 12));
  caps[6] = 0x3e;
  n = codec->select_config(codec, 0, caps, n, NULL, NULL, config, NULL);
  assert(n == 7 && config[6] == 12);
  // Simulate the subsequent device-aware configuration from BlueZ.
  struct spa_audio_info info = {0};
  if (uhq) {
    config[6] = 14;
    if (!getenv("SSC_UHQ2")) {
      assert(codec->validate_config(codec, 0, config, n, &info) < 0);
      return;
    }
  }
  assert(codec->validate_config(codec, 0, config, n, &info) == 0);
  assert(info.info.raw.rate == (uhq ? 96000 : 48000));
  assert(info.info.raw.channels == 2 &&
         info.info.raw.format == SPA_AUDIO_FORMAT_S24_32);
  int mtu = uhq ? 672 : 496;
  assert(!codec->init(codec, 0, config, n, &info, device, mtu - 1));
  if (uhq) {
    assert(!codec->init(codec, 0, config, n, &info, other, mtu));
    assert(!codec->init(codec, 0, config, n, &info, NULL, mtu));
    info.info.raw.rate = 48000;
    assert(!codec->init(codec, 0, config, n, &info, device, mtu));
    info.info.raw.rate = 96000;
  }
  void *ctx = codec->init(codec, 0, config, n, &info, device, mtu);
  assert(ctx);
  int32_t pcm[1728];
  assert(codec->get_block_size(ctx) == sizeof pcm);
  assert(codec->get_interval(ctx) == (uhq ? 9000000 : 18000000));
  for (unsigned i = 0; i < 512; i++) {
    uint8_t out[672] = {0};
    size_t count = 0;
    int flush = 0;
    for (int k = 0; k < 1728; k++)
      pcm[k] = (k % 72 - 36) * 9000;
    int hdr = codec->start_encode(ctx, out, mtu, i, i * 864);
    assert(hdr == 12 && out[2] * 256u + out[3] == i);
    uint32_t stamp = 0;
    for (int k = 4; k < 8; k++)
      stamp = (stamp << 8) | out[k];
    assert(stamp == i * 864);
    if (!i)
      assert(codec->encode(ctx, pcm, sizeof pcm, out + hdr, mtu - hdr - 1,
                           &count, &flush) < 0);
    assert(codec->encode(ctx, pcm, sizeof pcm, out + hdr, mtu - hdr, &count,
                         &flush) == sizeof pcm);
    assert(flush == NEED_FLUSH_ALL && out[hdr] == 255);
    unsigned j = i % 256;
    if (uhq) {
      size_t expected = (!adaptive || j < 12 || j >= 248) ? 660
                        : (j < 24 || j >= 136)            ? 330
                                                          : 174;
      assert(count == expected);
      assert((out[hdr + 3] & 31) == (expected == 660   ? 3
                                     : expected == 330 ? 0
                                                       : 6));
      assert((out[hdr + 1] & 15) * 16u + (out[hdr + 2] >> 4) == (i & 255));
    } else {
      size_t expected = (!adaptive || j < 6 || j >= 124) ? 484
                        : (j < 12 || j >= 68)            ? 324
                                                         : 224;
      assert(count == expected);
      assert(out[hdr + 3] == (expected == 484   ? 0xf3
                              : expected == 324 ? 0xf2
                                                : 0xf0));
    }
    // Each observation influences the next frame.
    int result = codec->abr_process(ctx, j < (uhq ? 24 : 12) ? 3000 : 0);
    if (adaptive)
      assert(result == 0);
  }
  codec->deinit(ctx);
  printf("PASS %s %s, 512 packets\n", uhq ? "UHQ2" : "HiFi",
         adaptive ? "adaptive" : "fixed");
}

int main(int argc, char **argv) {
  assert(argc == 2);
  unsetenv("SSCENC_BLOB_SO");
  unsetenv("SSC_UHQ2");
  unsetenv("SSC_UHQ2_ADAPTIVE");
  setenv("SSC_NATIVE_DEVICE", device, 1);
  void *mod = dlopen(argv[1], RTLD_NOW);
  if (!mod) {
    fprintf(stderr, "%s\n", dlerror());
    return 1;
  }
  spa_handle_factory_enum_func_t get = dlsym(mod, "spa_handle_factory_enum");
  uint32_t idx = 0;
  const struct spa_handle_factory *factory;
  assert(get && get(&factory, &idx) == 1);
  struct spa_handle *h = calloc(1, factory->get_size(factory, NULL));
  assert(h && factory->init(factory, h, NULL, NULL, 0) == 0);
  struct spa_bluez5_codec_a2dp *iface;
  assert(h->get_interface(h, SPA_TYPE_INTERFACE_Bluez5CodecMedia,
                          (void **)&iface) == 0);
  const struct media_codec *codec = iface->codecs[0];
  assert(!strcmp(codec->name, "ssc"));
  setenv("SSC_NATIVE_RATE", "192000", 1);
  stream(codec, false, false);
  stream(codec, true, false);
  setenv("SSC_NATIVE_RATE", "hifi", 1);
  stream(codec, false, true);
  setenv("SSC_UHQ2", "1", 1);
  stream(codec, true, false);
  setenv("SSC_UHQ2_ADAPTIVE", "1", 1);
  stream(codec, true, true);
  stream(codec, false, true);
  h->clear(h);
  free(h);
  dlclose(mod);
}
