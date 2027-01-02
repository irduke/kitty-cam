# The options reach the service, and a machine whose camera cannot work does not build.
{ pkgs, module }:
let
  inherit (pkgs) lib;

  machineWith =
    settings:
    pkgs.nixos {
      imports = [ module ];
      services.kitty-cam = {
        enable = true;
        origin = "https://cam.example.com";
      }
      // settings;
      system.stateVersion = "26.11";
    };
  machine = camera: machineWith { inherit camera; };

  usual = (machineWith { }).config;
  other = (machineWith { package = pkgs.hello; }).config;

  service = camera: (machine camera).config.systemd.services.kittycam;

  # Camera links often have these in them, and systemd reads a % itself.
  link = "rtspsrc location=rtsp://cat-cam.local/a%20b?channel=1&user=$cat ! decodebin";
  chosen =
    (service {
      source = link;
      rotation = 180;
      frameRate = 15;
    }).environment;

  catDetection =
    settings:
    (machineWith settings).config.systemd.services.kittycam.environment.KITTYCAM_CAT_DETECTION;

  router =
    settings: (machineWith settings).config.systemd.services.kittycam.environment.KITTYCAM_ROUTER;

  sourceCheck =
    source:
    lib.findFirst (check: lib.getName check == "kitty-cam-camera")
      (throw "system.checks has no kitty-cam-camera")
      (machine { inherit source; }).config.system.checks;

  scheduleCheck =
    schedule:
    lib.findFirst (check: lib.getName check == "kitty-cam-schedule")
      (throw "system.checks has no kitty-cam-schedule")
      (machineWith {
        catDetection = "all-day";
        wrapUp = { inherit schedule; };
      }).config.system.checks;

  accepted = [
    "libcamerasrc af-mode=continuous ! video/x-raw,format=NV12,width=1280,height=720,framerate=30/1"
    "v4l2src device=/dev/v4l/by-id/usb-Cam-index0 ! image/jpeg,width=1280,height=720,framerate=30/1 ! jpegdec"
    "rtspsrc location=rtsp://cat-cam.local/live?channel=1&subtype=0 latency=100 ! rtph264depay ! avdec_h264"
  ];

  # Each misspelt word, and a source with it.
  refused = {
    videotestsource = "videotestsource";
    patern = "videotestsrc patern=ball";
  };

  environment = settings: (machineWith settings).config.systemd.services.kittycam.environment;

  # What is wrong with the settings, according to the module.
  complaints =
    settings:
    map (failed: failed.message) (
      lib.filter (
        assertion: !assertion.assertion && lib.hasInfix "services.kitty-cam" assertion.message
      ) (machineWith settings).config.assertions
    );
  keeping = catDetection: {
    inherit catDetection;
    keepPictures = true;
  };

  evaluates =
    camera: (builtins.tryEval (toString (lib.attrValues (service camera).environment))).success;
  options =
    lib.filterAttrsRecursive (name: _: name != "_module")
      (machine { }).options.services.kitty-cam;
in
assert
  lib.attrNames options == [
    "camera"
    "catDetection"
    "enable"
    "helpers"
    "keepClips"
    "keepPictures"
    "liveBoxes"
    "model"
    "origin"
    "package"
    "pictureDays"
    "pictureMegabytes"
    "router"
    "wrapUp"
  ];
# What a cache is filled from has to be what the machine runs.
assert lib.all (packages: lib.elem usual.services.kitty-cam.package packages) [
  usual.environment.systemPackages
  usual.systemd.packages
];
assert lib.all (packages: lib.elem pkgs.hello packages) [
  other.environment.systemPackages
  other.systemd.packages
];
assert
  lib.attrNames options.camera == [
    "frameRate"
    "rotation"
    "source"
  ];
assert options.origin.type.check "https://cam.example.com:8443";
assert !options.origin.type.check "https://cam.example.com https://cat.example.com";
# systemd reads a % itself.
assert !options.origin.type.check "https://cam.example.com/%h";
assert evaluates {
  rotation = 180;
  frameRate = 30;
};
assert !evaluates { rotation = 90; };
assert !evaluates { frameRate = 31; };
assert !evaluates { frameRate = 0; };
assert chosen.KITTYCAM_CAMERA == lib.replaceStrings [ "%" ] [ "%%" ] link;
assert chosen.KITTYCAM_CAMERA_ROTATION == "180";
assert chosen.KITTYCAM_CAMERA_FRAME_RATE == "15";
assert catDetection { } == "off";
assert lib.all (value: catDetection { catDetection = value; } == value) [
  "off"
  "while-watched"
  "all-day"
];
assert !options.catDetection.type.check "always";
assert router { } == "upnp";
assert router { router = "manual"; } == "manual";
assert !options.router.type.check "none";
assert (environment { }).KITTYCAM_MODEL == null;
assert
  (environment { model = "/var/lib/kittycam/100%.onnx"; }).KITTYCAM_MODEL
  == "/var/lib/kittycam/100%%.onnx";
# The service cannot read where a flake's own files were.
assert lib.hasPrefix builtins.storeDir (environment { model = ./camera.nix; }).KITTYCAM_MODEL;
assert (environment { }).KITTYCAM_LIVE_BOXES == "true";
assert (environment { liveBoxes = false; }).KITTYCAM_LIVE_BOXES == "false";
assert (environment { }).KITTYCAM_KEEP_PICTURES == "false";
assert (environment (keeping "all-day")).KITTYCAM_KEEP_PICTURES == "true";
assert complaints (keeping "all-day") == [ ];
assert lib.all (catDetection: lib.length (complaints (keeping catDetection)) == 1) [
  "off"
  "while-watched"
];
assert (environment { }).KITTYCAM_KEEP_CLIPS == "false";
assert
  (environment {
    catDetection = "all-day";
    keepClips = true;
  }).KITTYCAM_KEEP_CLIPS == "true";
assert
  complaints {
    catDetection = "all-day";
    keepClips = true;
  } == [ ];
assert lib.all
  (
    catDetection:
    lib.length (complaints {
      inherit catDetection;
      keepClips = true;
    }) == 1
  )
  [
    "off"
    "while-watched"
  ];
# The limits hold also while nothing is kept, for what is left from before.
assert (environment { }).KITTYCAM_PICTURE_DAYS == "3";
assert (environment { }).KITTYCAM_PICTURE_MEGABYTES == "2000";
assert (environment { pictureDays = 30; }).KITTYCAM_PICTURE_DAYS == "30";
assert (environment { pictureMegabytes = 500; }).KITTYCAM_PICTURE_MEGABYTES == "500";
assert !options.pictureDays.type.check 0;
assert options.pictureDays.type.check 3650;
assert !options.pictureDays.type.check 3651;
assert !options.pictureMegabytes.type.check 99;
pkgs.runCommand "camera-test"
  {
    accepted =
      map sourceCheck accepted
      ++ map scheduleCheck [
        "21:00"
        "8,20:00"
        "Sun 18:00"
      ];
  }
  ''
    ${lib.concatStrings (
      lib.mapAttrsToList (word: source: ''
        grep -F ${word} ${pkgs.testers.testBuildFailure (sourceCheck source)}/testBuildFailure.log
      '') refused
    )}
    grep -F Sunn ${pkgs.testers.testBuildFailure (scheduleCheck "Sunn 18:00")}/testBuildFailure.log
    touch $out
  ''
