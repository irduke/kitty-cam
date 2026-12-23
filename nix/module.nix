{ config, lib, pkgs, ... }:
let
  cfg = config.services.kitty-cam;
  kittycam = pkgs.callPackage ./package.nix { };
  gst = pkgs.gst_all_1;
  plugins = lib.makeSearchPathOutput "lib" "lib/gstreamer-1.0" [
    gst.gstreamer gst.gst-plugins-base gst.gst-plugins-good gst.gst-plugins-bad gst.gst-plugins-ugly gst.gst-libav pkgs.libcamera ];
  registry = pkgs.runCommand "gstreamer-registry" { env.GST_PLUGIN_SYSTEM_PATH_1_0 = plugins; } ''
    GST_REGISTRY=$out ${lib.getExe' gst.gstreamer "gst-inspect-1.0"} x264enc > /dev/null
  '';
  words = lib.filter (w: lib.isString w && w != "") (builtins.split "[[:space:]]+" cfg.camera.source);
  sourceCheck = pkgs.runCommand "kitty-cam-camera" {
    nativeBuildInputs = [ (pkgs.python3.withPackages (p: [ p.pygobject3 ])) pkgs.gobject-introspection pkgs.wrapGAppsNoGuiHook ];
    buildInputs = [ gst.gstreamer ];
    env.GST_PLUGIN_SYSTEM_PATH_1_0 = plugins;
    inherit (cfg.camera) source;
  } ''
    export GST_REGISTRY=$TMPDIR/registry
    python3 -c '
    import gi, os
    gi.require_version("Gst", "1.0")
    from gi.repository import Gst
    Gst.init(None)
    Gst.parse_launch(os.environ["source"] + " ! fakesink")
    '
    touch $out
  '';
  film = pkgs.writeShellScript "film" ''
    export GST_PLUGIN_SYSTEM_PATH_1_0=${plugins} GST_REGISTRY=${registry} GST_REGISTRY_UPDATE=no
    exec ${lib.getExe' gst.gstreamer "gst-launch-1.0"} -q ${lib.escapeShellArgs words} ! videoconvert ! videoscale ! videorate ! \
      videoflip method=${if cfg.camera.rotation == 180 then "rotate-180" else "none"} ! \
      video/x-raw,format=I420,width=$1,height=$2,framerate=${toString cfg.camera.frameRate}/1 ! \
      x264enc tune=zerolatency speed-preset=ultrafast bitrate=$(($3 / 1000)) key-int-max=${toString cfg.camera.frameRate} ! \
      video/x-h264,profile=baseline,stream-format=byte-stream,alignment=au ! fdsink
  '';
in
{
  options.services.kitty-cam = {
    enable = lib.mkEnableOption "kitty-cam";
    origin = lib.mkOption { type = lib.types.str; };
    camera.source = lib.mkOption { type = lib.types.str; default = "videotestsrc is-live=true"; };
    camera.frameRate = lib.mkOption { type = lib.types.ints.between 1 30; default = 30; };
    camera.rotation = lib.mkOption { type = lib.types.enum [ 0 180 ]; default = 0; };
  };
  config = lib.mkIf cfg.enable {
    system.checks = [ sourceCheck ];
    environment.systemPackages = [ kittycam ];
    users.users.kittycam = { isSystemUser = true; group = "kittycam"; };
    users.groups.kittycam = { };
    networking.firewall = { allowedTCPPorts = [ 443 ]; allowedUDPPorts = [ 443 ]; };
    systemd.services.kittycam = {
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [ "network-online.target" ];
      environment = {
        KITTYCAM_ORIGIN = cfg.origin;
        KITTYCAM_ADDR = "0.0.0.0:443";
        KITTYCAM_CAMERA = "${film} {width} {height} {bitrate}";
      };
      serviceConfig = {
        ExecStart = "${lib.getExe kittycam} serve";
        EnvironmentFile = "-/var/lib/kittycam/environment";
        User = "kittycam";
        SupplementaryGroups = [ "video" "render" ];
        StateDirectory = "kittycam";
        StateDirectoryMode = "0700";
        UMask = "0077";
        KillMode = "mixed";
        Restart = "always";
        RestartSec = 3;
        AmbientCapabilities = "CAP_NET_BIND_SERVICE";
        CapabilityBoundingSet = "CAP_NET_BIND_SERVICE";
        NoNewPrivileges = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectKernelLogs = true;
        ProtectControlGroups = true;
        ProtectHostname = true;
        RestrictAddressFamilies = "AF_UNIX AF_INET AF_INET6 AF_NETLINK";
        RestrictNamespaces = true;
        RestrictSUIDSGID = true;
        LockPersonality = true;
        SystemCallArchitectures = "native";
      };
    };
  };
}
