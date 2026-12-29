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
      checks.${system} = { inherit native probe; };
      devShells.${system}.default = pkgs.mkShell {
        packages = with pkgs; [ cargo rustc rustfmt clippy qemu coreutils ];
        SSC_PROBE = "${probe}/bin/ssc-probe";
      };
    };
}
