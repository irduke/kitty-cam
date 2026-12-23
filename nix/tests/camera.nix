# The camera films as the options say, and a machine whose camera cannot work does not build.
{ pkgs, module }:
let
  inherit (pkgs) lib;

  machine =
    camera:
    pkgs.nixos {
      imports = [ module ];
      services.kitty-cam = {
        enable = true;
        origin = "https://cam.example.com";
        inherit camera;
      };
      system.stateVersion = "26.11";
    };

  command = camera: (machine camera).config.systemd.services.kittycam.environment.KITTYCAM_CAMERA;

  # What the service gets when it fills in the command for a slow connection.
  film =
    camera:
    pkgs.runCommand "film.h264" { } ''
      ${
        lib.replaceStrings [ "{width}" "{height}" "{bitrate}" ] [ "640" "360" "600000" ] (command camera)
      } >$out
    '';

  # Two seconds of colour bars, brightest at the top left. Camera links often have a & or a $ in them too.
  bars = "videotestsrc name=cat&kitty$cat num-buffers=60 ! video/x-raw,width=1280,height=720,framerate=30/1";

  # A camera that is not as wide as the film.
  narrow = "videotestsrc pattern=white num-buffers=60 ! video/x-raw,width=640,height=480,framerate=30/1";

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

  evaluates = camera: (builtins.tryEval (command camera)).success;
  options =
    lib.filterAttrsRecursive (name: _: name != "_module")
      (machine { }).options.services.kitty-cam;
in
assert
  lib.attrNames options == [
    "camera"
    "enable"
    "origin"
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
pkgs.runCommand "camera-test"
  {
    nativeBuildInputs = [ pkgs.ffmpeg-headless ];
    accepted = map sourceCheck accepted;
  }
  ''
    ${lib.concatStrings (
      lib.mapAttrsToList (word: source: ''
        grep -F ${word} ${pkgs.testers.testBuildFailure (sourceCheck source)}/testBuildFailure.log
      '') refused
    )}

    expect() { [ "$2" = "$3" ] || { echo "$1: $2 instead of $3" >&2; exit 1; }; }

    # Width, height, and how many pictures and keyframes there are each second.
    shape() {
      ffprobe -v error -count_packets -skip_frame nokey -count_frames \
        -show_entries stream=width,height,nb_read_frames,nb_read_packets -of csv=p=0 "$1" |
        awk -F, '{ print $1, $2, int($4 / 2), int($3 / 2) }'
    }
    # 1 is the top left quarter of the first picture, and 4 the bottom right.
    brightest_quarter() {
      ffmpeg -v error -i "$1" -frames:v 1 -vf scale=2:2:flags=area -pix_fmt gray -f rawvideo - |
        od -An -v -tu1 -w1 | nl | sort -n -k2 | tail -1 | awk '{ print $1 }'
    }
    # The shape of a pixel, and which eighths of the first picture are bright, from left to right.
    pixel() { ffprobe -v error -show_entries stream=sample_aspect_ratio -of csv=p=0 "$1"; }
    bright_eighths() {
      ffmpeg -v error -i "$1" -frames:v 1 -vf scale=8:1:flags=area -pix_fmt gray -f rawvideo - |
        od -An -v -tu1 -w1 | awk '{ printf "%d", ($1 > 200) }'
    }
    normal=${film { source = bars; }}
    turned=${
      film {
        source = bars;
        rotation = 180;
        frameRate = 15;
      }
    }
    expect "normal shape" "$(shape $normal)" "640 360 30 1"
    expect "slow shape" "$(shape $turned)" "640 360 15 1"
    expect "normal brightest quarter" "$(brightest_quarter $normal)" 1
    expect "turned brightest quarter" "$(brightest_quarter $turned)" 4
    narrow=${film { source = narrow; }}
    expect "narrow shape" "$(shape $narrow)" "640 360 30 1"
    expect "narrow pixel" "$(pixel $narrow)" "1:1"
    expect "narrow bright eighths" "$(bright_eighths $narrow)" 01111110
    touch $out
  ''
