{ lib, rustPlatform, buildNpmPackage, importNpmLock, pkg-config, aws-lc, curl, ffmpeg-headless, util-linux }:
let
  web = buildNpmPackage {
    name = "kittycam-web";
    src = ../web;
    npmDeps = importNpmLock { npmRoot = ../web; };
    npmConfigHook = importNpmLock.npmConfigHook;
    installPhase = "cp -r dist $out";
  };
in
rustPlatform.buildRustPackage {
  name = "kittycam";
  src = lib.fileset.toSource { root = ../.; fileset = lib.fileset.unions [ ../server ../api ]; };
  cargoRoot = "server";
  buildAndTestSubdir = "server";
  cargoLock.lockFile = ../server/Cargo.lock;
  postPatch = "mkdir web && ln -s ${web} web/dist";
  nativeBuildInputs = [ pkg-config ];
  buildInputs = [ aws-lc ];
  nativeCheckInputs = [ curl ffmpeg-headless util-linux ];
  checkFlags = [ "--skip=listening_everywhere_still_gives_reachable_addresses" "--skip=listening_everywhere_in_ipv6_serves_ipv4_phones_too" ];
  meta.mainProgram = "kittycam";
}
