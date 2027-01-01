{
  description = "Watch a camera live from an iPhone";

  # Shows in the prompt that this is `nix develop`.
  nixConfig.bash-prompt-prefix = "❄️ ";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";

  outputs =
    { self, nixpkgs }:
    let
      inherit (nixpkgs) lib;
      forEachSystem =
        f: lib.genAttrs [ "x86_64-linux" "aarch64-linux" ] (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forEachSystem (pkgs: {
        default = pkgs.callPackage ./nix/package.nix { };
      });

      nixosModules.default = ./nix/module.nix;

      # What `make` needs, for `nix develop`.
      devShells = forEachSystem (pkgs: {
        default = pkgs.mkShell {
          packages = [
            pkgs.ffmpeg-headless
            pkgs.go
            pkgs.gst_all_1.gstreamer
            pkgs.gst_all_1.gst-plugins-base
            pkgs.gst_all_1.gst-plugins-good
            pkgs.gst_all_1.gst-plugins-ugly
            pkgs.nixfmt
            pkgs.nodejs_26
            # Gets the version in server/rust-toolchain.toml, which nixpkgs may not have yet.
            pkgs.rustup
          ];
          # The browser that Playwright downloads does not start on NixOS.
          KITTYCAM_TEST_BROWSER = lib.getExe pkgs.chromium;
        };
      });

      checks = forEachSystem (
        pkgs:
        let
          kitty-cam = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
          module = self.nixosModules.default;
        in
        {
          server = import ./nix/tests/server.nix { inherit pkgs kitty-cam; };
          package = import ./nix/tests/package.nix { inherit pkgs kitty-cam; };
          camera = import ./nix/tests/camera.nix { inherit pkgs module; };
        }
        # GitHub's ARM machines cannot run virtual machines.
        // lib.optionalAttrs pkgs.stdenv.hostPlatform.isx86_64 {
          service = import ./nix/tests/service.nix { inherit pkgs module kitty-cam; };
        }
      );
    };
}
