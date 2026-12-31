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

  wrapUp =
    settings:
    let
      inherit (machineWith { inherit (settings) catDetection wrapUp; }) config;
    in
    {
      timer = config.systemd.timers.kittycam-wrap-up.timerConfig.OnCalendar or null;
      command = lib.last (
        lib.splitString "/" config.systemd.services.kittycam-wrap-up.serviceConfig.ExecStart
      );
      problems = lib.filter (lib.hasInfix "wrapUp") (
        map (check: check.message) (lib.filter (check: !check.assertion) config.assertions)
      );
    };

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
    "origin"
    "package"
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
assert !(usual.systemd.timers ? kittycam-wrap-up);
assert
  wrapUp {
    catDetection = "all-day";
    wrapUp.schedule = "Sun 18:00";
  } == {
    timer = "Sun 18:00";
    command = "kittycam wrap-up --silent";
    problems = [ ];
  };
assert
  (wrapUp {
    catDetection = "all-day";
    wrapUp = {
      schedule = "21:00";
      silent = false;
    };
  }).command == "kittycam wrap-up";
assert
  lib.length
    (wrapUp {
      catDetection = "while-watched";
      wrapUp.schedule = "21:00";
    }).problems == 1;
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
