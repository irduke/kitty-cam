{
  lib,
  rustPlatform,
  buildNpmPackage,
  importNpmLock,
  pkg-config,
  aws-lc,
  curl,
  ffmpeg-headless,
  util-linux,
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
  name = "kittycam";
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

  nativeCheckInputs = [
    curl
    ffmpeg-headless
    util-linux
  ];
  # These need a network card, and a Nix build has only loopback.
  checkFlags = [
    "--skip=listening_everywhere_still_gives_reachable_addresses"
    "--skip=listening_everywhere_in_ipv6_serves_ipv4_phones_too"
  ];

  # The same unit as in the Debian package, so that the service is confined in one place.
  postInstall = ''
    install -Dm644 ${../deploy/kittycam.service} $out/lib/systemd/system/kittycam.service
    substituteInPlace $out/lib/systemd/system/kittycam.service \
      --replace-fail /usr/bin/kittycam $out/bin/kittycam
  '';

  meta.mainProgram = "kittycam";
}
