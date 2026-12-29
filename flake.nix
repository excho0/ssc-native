{
  description = "Native Rust stereo SSC encoder and offline checks";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/e73de5be04e0eff4190a1432b946d469c794e7b4";
  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
      probe = import ./lab/build.nix { inherit pkgs; };
      native = pkgs.rustPlatform.buildRustPackage {
        pname = "libssc-native";
        version = "0.1.0";
        src = self;
        cargoLock.lockFile = ./Cargo.lock;
        doCheck = true;
      };
    in {
      packages.${system} = { default = native; inherit probe; };
      checks.${system} = {
        inherit native probe;
        transport = let
          ssc = import ./nix/pipewire.nix {
            inherit pkgs;
            src = self.outPath;
            device = "02:00:00:00:00:01";
            useUHQ2 = true;
            adaptiveUHQ2 = true;
          };
        in pkgs.runCommandCC "ssc-pipewire-check" {} ''
          $CC -DSPA_AUDIO_MAX_CHANNELS=128u -o check ${./tests/pipewire.c} \
            -I${pkgs.pipewire.src}/spa/plugins/bluez5 \
            -I${pkgs.pipewire.dev}/include/spa-0.2 -ldl
          timeout 60 ./check ${ssc.package}/lib/spa-0.2/bluez5/libspa-codec-bluez5-ssc.so
          touch "$out"
        '';
      };
      devShells.${system}.default = pkgs.mkShell {
        packages = with pkgs; [ cargo rustc rustfmt clippy qemu coreutils ];
        SSC_PROBE = "${probe}/bin/ssc-probe";
      };
    };
}
