# The server passes its own tests, with the GStreamer that NixOS gives it.
{ pkgs, kitty-cam }:
kitty-cam.overrideAttrs {
  name = "server-test";
  # Only the tests, and unoptimized, which compiles in half the time.
  buildPhase = "runHook preBuild";
  cargoCheckType = "debug";
  doCheck = true;
  nativeCheckInputs = [
    pkgs.curl
    pkgs.ffmpeg-headless
    pkgs.gst_all_1.gstreamer
    pkgs.gst_all_1.gst-plugins-base
    pkgs.gst_all_1.gst-plugins-good
    pkgs.gst_all_1.gst-plugins-ugly
    pkgs.util-linux
  ];
  # These need a network card, and a Nix build has only loopback.
  checkFlags = [
    "--skip=listening_everywhere_still_gives_reachable_addresses"
    "--skip=listening_everywhere_in_ipv6_serves_ipv4_phones_too"
  ];
  installPhase = "touch $out";
}
