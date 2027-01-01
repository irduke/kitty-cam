{
  lib,
  rustPlatform,
  buildNpmPackage,
  importNpmLock,
  pkg-config,
  aws-lc,
}:
let
  web = buildNpmPackage {
    name = "kittycam-web";
    src = ../web;
    npmDeps = importNpmLock { npmRoot = ../web; };
    inherit (importNpmLock) npmConfigHook;
    installPhase = "cp -r dist $out";
  };
in
rustPlatform.buildRustPackage {
  pname = "kittycam";
  inherit ((lib.importTOML ../server/Cargo.toml).package) version;
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../api
      ../server
    ];
  };
  cargoRoot = "server";
  buildAndTestSubdir = "server";
  cargoLock.lockFile = ../server/Cargo.lock;

  nativeBuildInputs = [ pkg-config ];
  buildInputs = [ aws-lc ];
  # The program takes the web app in as it compiles.
  preBuild = ''
    mkdir web
    ln -s ${web} web/dist
  '';

  # The flake checks the tests by themselves, in nix/tests/server.nix.
  doCheck = false;

  postInstall = ''
    install -Dm644 ${./kittycam.service} $out/lib/systemd/system/kittycam.service
    substituteInPlace $out/lib/systemd/system/kittycam.service --replace-fail @out@ $out
  '';

  meta.mainProgram = "kittycam";
}
