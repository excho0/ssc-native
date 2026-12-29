{ pkgs }:
let
  arm = pkgs.pkgsCross.aarch64-multiplatform;
  cc = arm.stdenv.cc;
in pkgs.runCommand "ssc-arm-probe" {} ''
  mkdir -p "$out/bin"
  mkdir lab
  cp -r ${../src} src
  export OUT_DIR="$PWD"
  ${pkgs.rustc}/bin/rustc --edition=2024 ${../build.rs} -C linker=${pkgs.stdenv.cc}/bin/cc --crate-name generate -o generate
  ./generate
  cd lab
  cp ${./vectors.rs} vectors.rs
  cp ${./partition_probe.rs} partition_probe.rs
  cp ${./partition_vectors.rs} partition_vectors.rs
  cp ${./hybrid.rs} hybrid.rs
  cp ${./history_check.rs} history_check.rs
  cp ${./boost_check.rs} boost_check.rs
  cp ${./frame_check.rs} frame_check.rs
  cp ${./time_frequency_check.rs} time_frequency_check.rs
  cp ${./probe.rs} probe.rs
  cp ${./scenarios.rs} scenarios.rs
  compile() {
    ${arm.buildPackages.rustc}/bin/rustc --edition=2024 -O \
      --target aarch64-unknown-linux-gnu \
      -C linker=${cc}/bin/${cc.targetPrefix}gcc \
      probe.rs "$@"
  }
  compile --crate-name ssc_probe -o "$out/bin/ssc-probe"
  compile --crate-name ssc_hybrid --cfg hybrid \
    -C "link-arg=-Wl,--export-dynamic-symbol=ssc_*,--export-dynamic-symbol=normal_headroom,--export-dynamic-symbol=uhq_headroom,--export-dynamic-symbol=powercalc,--export-dynamic-symbol=Biquad_Narrow_int2int_stereo,--export-dynamic-symbol=CalculateLimitGain,--export-dynamic-symbol=set_DRC_limit_gain,--export-dynamic-symbol=SSC_DRC_Exe" \
    -o "$out/bin/ssc-hybrid"
''
