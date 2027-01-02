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

  # systemd would only log that it does not understand a time, and never send anything.
  scheduleCheck = pkgs.runCommand "kitty-cam-schedule" { inherit (cfg.wrapUp) schedule; } ''
    ${lib.getExe' pkgs.systemd "systemd-analyze"} calendar -- "$schedule"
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
        When to look for cats. `while-watched` looks while somebody watches, to draw boxes around
        them on the phones, as `liveBoxes` says. `all-day` also looks while nobody watches, about
        twice a second, and sends a notification when a cat comes, to the phones that have
        notifications on. The camera
        is then on all day. No video is made for this and the pictures stay in memory, unless
        `keepClips` or `keepPictures` is on. When the cats came and went is kept for 14 days, and the
        app shows the last 7.
      '';
    };

    liveBoxes = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Whether to draw boxes around cats on the live video, where `catDetection` looks for any.
        Without them, nothing looks for cats just because somebody watches.
      '';
    };

    model = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
      example = "/var/lib/kittycam/model.onnx";
      description = ''
        A model to look for cats with, an ONNX file as in kitty-cam's `docs/models.md`, in place of the
        one that comes with kitty-cam. With `catDetection = "all-day"` it finds the visits, and may
        be slow, while the one that comes with kitty-cam draws the boxes. With `while-watched` it
        draws the boxes. If it cannot be used, the log says why, and that one does everything. It is read when kitty-cam starts, and kitty-cam's user must be able to read it,
        which it cannot in {file}`/home`. A path in quotes is read from there. One without quotes is
        copied to the Nix store, which every user of the machine can read.
      '';
    };

    keepPictures = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = ''
        Whether to keep some of the pictures that cats are looked for in, in the size that the
        camera's source gives, to test and improve the detector with pictures of your own cats. Kept are those in which it saw something that may
        be a cat, and while it shows a box around one, and for 10 seconds after, all that it looks
        at, within a limit, and besides one every 5 minutes whatever is in it. None are kept while
        the disk has less than 500 MB free. People may be in the pictures. They are kept for `pictureDays`
        days, in `pictures` in {file}`/var/lib/kittycam`, which only kitty-cam and root can read,
        and kitty-cam sends them nowhere. Needs `catDetection` to be `all-day`.
      '';
    };

    keepClips = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = ''
        Whether to keep a short clip of the start of each visit, which the app plays, and which a
        tap on the wrap-up's notification opens. A clip is 10 seconds of the large video, without
        the first few seconds of the visit. People may be in the clips. They are kept for 7 days,
        the oldest go earlier once all take more than 1 GB, and none are kept while the disk has
        less than 500 MB free. They are in `clips` in {file}`/var/lib/kittycam`, which only
        kitty-cam and root can read, and kitty-cam sends them only to paired phones. Needs
        `catDetection` to be `all-day`.
      '';
    };

    pictureDays = lib.mkOption {
      type = lib.types.ints.between 1 3650;
      default = 3;
      description = ''
        Days after which a kept picture is deleted. Also holds for pictures that are left after
        `keepPictures` was turned off.
      '';
    };

    pictureMegabytes = lib.mkOption {
      type = lib.types.addCheck lib.types.int (megabytes: megabytes >= 100);
      default = 2000;
      description = ''
        Space that the kept pictures may take together, in millions of bytes, at least 100. Beyond
        it the oldest are deleted, which is checked every hour. Also holds after `keepPictures` was
        turned off.
      '';
    };

    wrapUp = {
      schedule = lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = null;
        example = "Sun 18:00";
        description = ''
          When to send a notification that sums up the cats' visits since the last one, such as
          `21:00` for every day, `8,20:00` for twice a day, or `Sun 18:00` for once a week. Without
          visits, none is sent. Any calendar expression of systemd will do (see
          {manpage}`systemd.time(7)`), without a time zone: it follows the machine's. Visits are kept
          for 14 days, so a longer wait misses some. Needs `catDetection` to be `all-day`.
        '';
      };

      silent = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = "Whether that notification arrives without a sound.";
      };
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
          Start of a GStreamer pipeline that gives raw video. Pictures that are kept have the size
          that it gives. It is split at spaces, so no value in it can contain one. The build fails if GStreamer cannot read it. It ends up in the Nix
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
    assertions = [
      {
        assertion = cfg.wrapUp.schedule != null -> cfg.catDetection == "all-day";
        message = ''services.kitty-cam.wrapUp.schedule needs services.kitty-cam.catDetection = "all-day".'';
      }
      {
        assertion = cfg.keepPictures -> cfg.catDetection == "all-day";
        message = ''services.kitty-cam.keepPictures needs services.kitty-cam.catDetection = "all-day".'';
      }
      {
        assertion = cfg.keepClips -> cfg.catDetection == "all-day";
        message = ''services.kitty-cam.keepClips needs services.kitty-cam.catDetection = "all-day".'';
      }
    ];

    system.checks = [ sourceCheck ] ++ lib.optional (cfg.wrapUp.schedule != null) scheduleCheck;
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
        KITTYCAM_LIVE_BOXES = lib.boolToString cfg.liveBoxes;
        # In a string, a path without quotes leads to its copy in the store.
        KITTYCAM_MODEL =
          if cfg.model == null then null else lib.replaceStrings [ "%" ] [ "%%" ] "${cfg.model}";
        KITTYCAM_ROUTER = cfg.router;
        KITTYCAM_KEEP_CLIPS = lib.boolToString cfg.keepClips;
        KITTYCAM_KEEP_PICTURES = lib.boolToString cfg.keepPictures;
        KITTYCAM_PICTURE_DAYS = toString cfg.pictureDays;
        KITTYCAM_PICTURE_MEGABYTES = toString cfg.pictureMegabytes;
      }
      // gstreamerEnvironment;
      path = [ gst.gstreamer ];
    };

    systemd.timers.kittycam-wrap-up = lib.mkIf (cfg.wrapUp.schedule != null) {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnCalendar = cfg.wrapUp.schedule;
        # Makes up for one that was missed while the machine was off.
        Persistent = true;
      };
    };
    systemd.services.kittycam-wrap-up = lib.mkIf (cfg.wrapUp.schedule != null) {
      description = "Sum up the visits of the cats";
      after = [ "kittycam.service" ];
      # Soon after a start, kitty-cam may not listen yet, or the clock may still be wrong. This ends
      # the attempts after ten, and leaves room for a wrap-up every few minutes.
      startLimitIntervalSec = 15 * 60;
      startLimitBurst = 10;
      serviceConfig = {
        Type = "oneshot";
        ExecStart = "${lib.getExe cfg.package} wrap-up${lib.optionalString cfg.wrapUp.silent " --silent"}";
        User = "kittycam";
        Restart = "on-failure";
        RestartSec = "1min";
      };
    };
  };
}
