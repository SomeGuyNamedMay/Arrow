{
  description = "Arrow: a Kakoune-style modal text editor whose behaviour comes from WebAssembly plugins";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, flake-utils, rust-overlay }:
    flake-utils.lib.eachSystem [ "x86_64-linux" "aarch64-linux" ] (system:
      let
        pkgs = import nixpkgs {
          inherit system;
          overlays = [ rust-overlay.overlays.default ];
        };
        lib = pkgs.lib;

        # build.rs compiles the bundled plugins for wasm32-wasip2 with the same
        # cargo, so the toolchain needs that target's standard library.
        rust = pkgs.rust-bin.stable.latest.default.override {
          extensions = [ "rust-src" "rust-analyzer" "clippy" "rustfmt" ];
          targets = [ "wasm32-wasip2" ];
        };
        rustPlatform = pkgs.makeRustPlatform {
          cargo = rust;
          rustc = rust;
        };

        # iced (wgpu, winit) loads these with dlopen at run time.
        runtimeLibs = with pkgs; [
          wayland
          libxkbcommon
          vulkan-loader
          libGL
          fontconfig
          freetype
          libx11
          libxcursor
          libxi
          libxrandr
          libxcb
        ];

        nativeBuildInputs = with pkgs; [
          pkg-config
          # tree-sitter's `wasm` feature (wasmtime-c-api) runs cmake to make headers.
          cmake
        ];

        buildInputs = runtimeLibs ++ [ pkgs.zstd ];

        arrow = rustPlatform.buildRustPackage {
          pname = "arrow";
          version = (lib.importTOML ./Cargo.toml).package.version;

          src = lib.cleanSourceWith {
            src = ./.;
            filter = path: type:
              let base = baseNameOf path;
              in !(type == "directory" && (base == "target" || base == "result"));
          };

          # The plugins are workspace members, so this one lock file also
          # vendors everything build.rs's nested wasm build needs.
          cargoLock.lockFile = ./Cargo.lock;

          inherit nativeBuildInputs buildInputs;

          # cmake is only for a build script; don't let its hook take over.
          dontUseCmakeConfigure = true;

          # The tests start shells, run git and open real files from the
          # source tree; run them with `nix develop -c cargo test` instead.
          doCheck = false;

          postFixup = ''
            patchelf --add-rpath ${lib.makeLibraryPath runtimeLibs} $out/bin/arrow
          '';

          meta = {
            description = "A Kakoune-style modal text editor extended with WebAssembly plugins";
            license = lib.licenses.gpl3Only;
            mainProgram = "arrow";
            platforms = lib.platforms.linux;
          };
        };
      in
      {
        packages.default = arrow;
        packages.arrow = arrow;

        apps.default = flake-utils.lib.mkApp { drv = arrow; };

        devShells.default = pkgs.mkShell {
          inherit buildInputs;
          nativeBuildInputs = nativeBuildInputs ++ [ rust pkgs.git ];
          LD_LIBRARY_PATH = lib.makeLibraryPath runtimeLibs;
        };

        formatter = pkgs.nixfmt-rfc-style;
      });
}
