{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.kitty-cam;
  # The flake's check runs the tests, and a Pi that builds the program itself would take twice as long.
  kittycam = (pkgs.callPackage ./package.nix { }).overrideAttrs { doCheck = false; };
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

  film = pkgs.writeShellApplication {
    name = "kitty-cam-film";
    runtimeEnv = gstreamerEnvironment;
    # A $ in the source is meant as it stands, inside single quotes.
    excludeShellChecks = [ "SC2016" ];
    text = ''
      exec ${lib.getExe' gst.gstreamer "gst-launch-1.0"} -q ${source} \
        ! videorate ! videoconvert ! videoscale \
        ! videoflip method=${if cfg.camera.rotation == 180 then "rotate-180" else "none"} \
        ! "video/x-raw,format=I420,width=$1,height=$2,framerate=${toString cfg.camera.frameRate}/1,pixel-aspect-ratio=1/1" \
        ! x264enc tune=zerolatency speed-preset=ultrafast "bitrate=$(($3 / 1000))" \
          key-int-max=${toString cfg.camera.frameRate} \
        ! video/x-h264,profile=baseline,stream-format=byte-stream,alignment=au \
        ! fdsink
    '';
  };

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

    origin = lib.mkOption {
      type = lib.types.strMatching "https?://[A-Za-z0-9.:-]+";
      example = "https://name.duckdns.org";
      description = "Address that phones open the app at. Passkeys only work there.";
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
    environment.systemPackages = [ kittycam ];
    systemd.packages = [ kittycam ];

    users.users.kittycam = {
      isSystemUser = true;
      group = "kittycam";
    };
    users.groups.kittycam = { };

    networking.firewall = {
      allowedTCPPorts = [ 443 ];
      allowedUDPPorts = [ 443 ];
    };

    systemd.services.kittycam = {
      wantedBy = [ "multi-user.target" ];
      environment = {
        KITTYCAM_ORIGIN = cfg.origin;
        KITTYCAM_ADDR = "0.0.0.0:443";
        KITTYCAM_CAMERA = "${lib.getExe film} {width} {height} {bitrate}";
      };
      # The empty entry drops the Debian package's file. This one holds the secret DuckDNS link.
      serviceConfig.EnvironmentFile = [
        ""
        "-/var/lib/kittycam/environment"
      ];
    };
  };
}
