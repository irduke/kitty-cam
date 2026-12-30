{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.kitty-cam;
  gst = pkgs.gst_all_1;

  plugins = lib.makeSearchPathOutput "lib" "lib/gstreamer-1.0" [
    gst.gstreamer
    gst.gst-plugins-base
    gst.gst-plugins-good
    gst.gst-plugins-bad
    gst.gst-plugins-ugly
    gst.gst-libav
    pkgs.libcamera
  ];
  # Looking through the plugins as the camera starts can take longer than the service waits for it.
  registry = pkgs.runCommand "gstreamer-registry" { env.GST_PLUGIN_SYSTEM_PATH_1_0 = plugins; } ''
    GST_REGISTRY_1_0=$out ${lib.getExe' gst.gstreamer "gst-inspect-1.0"} >/dev/null
  '';
  gstreamerEnvironment = {
    GST_PLUGIN_SYSTEM_PATH_1_0 = plugins;
    GST_REGISTRY_1_0 = registry;
    GST_REGISTRY_UPDATE = "no";
  };

  # One argument for each word, so that the shell leaves characters like & alone.
  source = lib.escapeShellArgs (
    lib.filter (word: lib.isString word && word != "") (builtins.split "[[:space:]]+" cfg.camera.source)
  );

  # Reads the source as gst-launch will, without opening the camera. GStreamer only takes a
  # source that ends in a format when something follows it.
  sourceCheck =
    pkgs.runCommand "kitty-cam-camera"
      {
        env = gstreamerEnvironment // {
          GI_TYPELIB_PATH = lib.makeSearchPathOutput "out" "lib/girepository-1.0" [ gst.gstreamer ];
        };
        nativeBuildInputs = [
          pkgs.gobject-introspection
          (pkgs.python3.withPackages (python: [ python.pygobject3 ]))
        ];
      }
      ''
        python3 -c 'import sys, gi
        gi.require_version("Gst", "1.0")
        from gi.repository import Gst
        Gst.init(None)
        Gst.parse_launchv(sys.argv[1:])' ${source} '!' fakesink
        touch $out
      '';
in
{
  options.services.kitty-cam = {
    enable = lib.mkEnableOption "kitty-cam, to watch a camera live from an iPhone, on port 443";

    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ./package.nix { };
      defaultText = lib.literalMD "kitty-cam, built with the machine's own nixpkgs";
      description = "The kitty-cam package to run.";
    };

    origin = lib.mkOption {
      type = lib.types.strMatching "https?://[A-Za-z0-9.:-]+";
      example = "https://name.duckdns.org";
      description = "Address that phones open the app at. Passkeys only work there.";
    };

    catDetection = lib.mkOption {
      type = lib.types.enum [
        "off"
        "while-watched"
        "all-day"
      ];
      default = "off";
      description = ''
        When to look for cats. `while-watched` looks while somebody watches, and draws boxes around
        them on the phones. `all-day` also looks while nobody watches, without making video, about
        twice a second, and sends a notification when a cat comes, to the phones that have
        notifications on. The camera is then on all day. The pictures stay in memory, and are not
        kept.
      '';
    };

    helpers = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [ "claude" ];
      description = ''
        Users who may send notifications to the phones with `kittycam notify`, a few each hour, and
        start the camera with `kittycam film`, which gives them no picture: for up to 10 minutes,
        after which it goes on for 30 seconds, as after watching. Together they may ask 20 times at
        once and then once a minute. The reply only says that it was asked, and problems with the
        camera are in the log. They may not pair, list or revoke phones. Root may do all of it.
      '';
    };

    router = lib.mkOption {
      type = lib.types.enum [
        "upnp"
        "manual"
      ];
      default = "upnp";
      description = ''
        How port 443 on the home router is opened. `upnp` does it by itself, only while a pairing
        code is live or a phone is paired. `manual` leaves it to you, in the router's settings.
      '';
    };

    camera = {
      source = lib.mkOption {
        type = lib.types.str;
        default = "videotestsrc is-live=true ! video/x-raw,width=1280,height=720";
        example = "v4l2src device=/dev/video0 ! image/jpeg,width=1280,height=720 ! jpegdec";
        description = ''
          Start of a GStreamer pipeline that gives raw video. It is split at spaces, so no value
          in it can contain one. The build fails if GStreamer cannot read it. It ends up in the Nix
          store, which every user of the machine can read, so put no password in it. The default is
          a test picture.
        '';
      };

      rotation = lib.mkOption {
        type = lib.types.enum [
          0
          180
        ];
        default = 0;
        description = "Degrees to turn the picture, 180 for a camera that hangs upside down.";
      };

      frameRate = lib.mkOption {
        type = lib.types.ints.between 1 30;
        default = 30;
        description = "Pictures each second. Fewer of them need less processor time.";
      };
    };
  };

  config = lib.mkIf cfg.enable {
    system.checks = [ sourceCheck ];
    environment.systemPackages = [ cfg.package ];
    systemd.packages = [ cfg.package ];

    users.users.kittycam = {
      isSystemUser = true;
      group = "kittycam";
    };
    users.groups.kittycam.members = cfg.helpers;

    networking.firewall = {
      allowedTCPPorts = [ 443 ];
      allowedUDPPorts = [ 443 ];
    };

    systemd.services.kittycam = {
      wantedBy = [ "multi-user.target" ];
      environment = {
        KITTYCAM_ORIGIN = cfg.origin;
        KITTYCAM_ADDR = "0.0.0.0:443";
        # systemd reads a % itself.
        KITTYCAM_CAMERA = lib.replaceStrings [ "%" ] [ "%%" ] cfg.camera.source;
        KITTYCAM_CAMERA_ROTATION = toString cfg.camera.rotation;
        KITTYCAM_CAMERA_FRAME_RATE = toString cfg.camera.frameRate;
        KITTYCAM_CAT_DETECTION = cfg.catDetection;
        KITTYCAM_ROUTER = cfg.router;
      }
      // gstreamerEnvironment;
      path = [ gst.gstreamer ];
    };
  };
}
