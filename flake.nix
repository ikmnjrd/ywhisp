{
  description = "ywhisp: phone PWA voice and touch input for GNOME Wayland";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
    in
    {
      devShells = forAllSystems (system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          daemonPackages = with pkgs; [
            cargo
            clippy
            dbus
            mkcert
            openssl
            pkg-config
            rustc
            rustfmt
            systemd
            whisper-cpp
            wl-clipboard
          ];
          pwaPackages = with pkgs; [
            typescript
            nodejs
          ];
        in
        {
          default = pkgs.mkShell {
            packages = daemonPackages ++ pwaPackages;
          };

          daemon = pkgs.mkShell {
            packages = daemonPackages;
            RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
          };

          pwa = pkgs.mkShell {
            packages = pwaPackages;
          };
        });

      packages = forAllSystems (system:
        let
          pkgs = nixpkgs.legacyPackages.${system};

          pwa = pkgs.stdenvNoCC.mkDerivation {
            pname = "ywhisp-pwa";
            version = "0.1.0";
            src = ./pwa;
            nativeBuildInputs = [
              pkgs.typescript
              pkgs.nodejs
            ];

            buildPhase = ''
              runHook preBuild
              npm run build
              runHook postBuild
            '';

            installPhase = ''
              runHook preInstall
              mkdir -p $out/share/ywhisp/pwa
              cp -R dist/. $out/share/ywhisp/pwa/
              runHook postInstall
            '';
          };

          ywhispd = pkgs.rustPlatform.buildRustPackage {
            pname = "ywhispd";
            version = "0.1.0";
            src = ./daemon;
            cargoLock.lockFile = ./daemon/Cargo.lock;
            nativeBuildInputs = [
              pkgs.makeWrapper
            ];

            postInstall = ''
              mkdir -p $out/share/ywhisp
              cp -R ${pwa}/share/ywhisp/pwa $out/share/ywhisp/pwa
              wrapProgram $out/bin/ywhispd \
                --set YWHISPD_STATIC_DIR "$out/share/ywhisp/pwa" \
                --set YWHISPD_WHISPER_COMMAND "${pkgs.whisper-cpp}/bin/whisper-cli" \
                --set YWHISPD_WL_COPY "${pkgs.wl-clipboard}/bin/wl-copy" \
                --set YWHISPD_WL_PASTE "${pkgs.wl-clipboard}/bin/wl-paste"
            '';
          };

          gnomeExtension = pkgs.stdenvNoCC.mkDerivation {
            pname = "ywhisp-gnome-extension";
            version = "0.1.0";
            src = ./gnome-extension;

            installPhase = ''
              runHook preInstall
              extension_dir="$out/share/gnome-shell/extensions/shell@ywhisp.local"
              mkdir -p "$extension_dir"
              cp metadata.json extension.js README.md "$extension_dir/"
              runHook postInstall
            '';
          };
        in
        {
          inherit gnomeExtension pwa ywhispd;
          default = ywhispd;
        });

      checks = forAllSystems (system: {
        inherit (self.packages.${system}) gnomeExtension pwa ywhispd;
      });

      nixosModules.ywhisp = { config, lib, pkgs, ... }:
        import ./nix/modules/ywhisp.nix {
          inherit config lib pkgs;
          ywhispPackages = self.packages.${pkgs.system};
        };
    };
}
