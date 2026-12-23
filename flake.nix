{
  description = "Watch a camera live from an iPhone";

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

      legacyPackages = forEachSystem (pkgs: { mutants = import ./nix/mutants.nix { inherit pkgs; module = ./nix/module.nix; }; });

      checks = forEachSystem (
        pkgs:
        let
          kitty-cam = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
          module = self.nixosModules.default;
        in
        {
          package = import ./nix/tests/package.nix { inherit pkgs kitty-cam; };
          camera = import ./nix/tests/camera.nix { inherit pkgs module; };
        }
        # GitHub's ARM machines cannot run virtual machines.
        // lib.optionalAttrs pkgs.stdenv.hostPlatform.isx86_64 {
          service = import ./nix/tests/service.nix { inherit pkgs module; };
        }
      );
    };
}
