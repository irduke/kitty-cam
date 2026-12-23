{ pkgs, module }:
let
  inherit (pkgs) lib;
  unit = c: { systemd.services.kittycam = c; };
in
lib.mapAttrs (_: mutation: import ./tests/service.nix { inherit pkgs; module = { imports = [ module mutation ]; }; }) {
  extra-port = { networking.firewall.allowedTCPPorts = [ 8080 ]; };
  udp-closed = { networking.firewall.allowedUDPPorts = lib.mkForce [ ]; };
  open-folder = unit { serviceConfig.StateDirectoryMode = lib.mkForce "0755"; };
  weaker = unit { serviceConfig.ProtectHome = lib.mkForce false; };
  no-secret = unit { serviceConfig.EnvironmentFile = lib.mkForce [ ]; };
  secret-required = unit { serviceConfig.EnvironmentFile = lib.mkForce "/var/lib/kittycam/environment"; };
  films-once = unit { environment.KITTYCAM_CAMERA = lib.mkForce "${pkgs.writeShellScript "once" ''
    if mkdir /tmp/filmed; then exec ${pkgs.ffmpeg-headless}/bin/ffmpeg -loglevel error -re -f lavfi -i testsrc2=size=$1x$2:rate=30 -c:v libx264 -preset ultrafast -tune zerolatency -profile:v baseline -pix_fmt yuv420p -g 30 -f h264 -; fi
    exec sleep 1000
  ''} {width} {height}"; };
}
