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

  looksForCats =
    settings:
    (machineWith settings).config.systemd.services.kittycam.environment.KITTYCAM_DETECT_CATS;

  looksAllDay =
    settings:
    (machineWith settings).config.systemd.services.kittycam.environment.KITTYCAM_LOOK_ALL_DAY;

  # What the machine says is wrong with its settings.
  complaints =
    settings:
    map (assertion: assertion.message) (
      lib.filter (
        assertion: !assertion.assertion && lib.hasInfix "kitty-cam" assertion.message
      ) (machineWith settings).config.assertions
    );

  sourceCheck =
    source:
    lib.findFirst (check: lib.getName check == "kitty-cam-camera")
      (throw "system.checks has no kitty-cam-camera")
      (machine { inherit source; }).config.system.checks;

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
    "detectCats"
    "enable"
    "lookAllDay"
    "notifiers"
    "origin"
    "package"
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
assert looksForCats { } == "false";
assert looksForCats { detectCats = true; } == "true";
assert looksAllDay { } == "false";
assert looksAllDay {
  detectCats = true;
  lookAllDay = true;
} == "true";
assert
  complaints {
    detectCats = true;
    lookAllDay = true;
  } == [ ];
assert
  complaints { lookAllDay = true; } == [
    "services.kitty-cam.lookAllDay needs services.kitty-cam.detectCats."
  ];
pkgs.runCommand "camera-test"
  {
    accepted = map sourceCheck accepted;
  }
  ''
    ${lib.concatStrings (
      lib.mapAttrsToList (word: source: ''
        grep -F ${word} ${pkgs.testers.testBuildFailure (sourceCheck source)}/testBuildFailure.log
      '') refused
    )}
    touch $out
  ''
