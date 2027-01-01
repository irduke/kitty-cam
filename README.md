# kitty-cam

Watch a camera at home live from an iPhone. See
[how to set it up](docs/setup.md) and
[the design](docs/design.md).

Installing it needs NixOS. Working on it needs Rust, Node 26, Make, ffmpeg and GStreamer. `nix develop`
has them all, and a browser for the tests, so there skip `npx playwright install`.

```
make setup
(cd e2e && npx playwright install chromium)
make test
make build
export KITTYCAM_DATA_DIR=~/.kittycam
./server/target/release/kittycam serve
```

Without a camera it shows a test pattern. To use one, add `--camera` and, as one argument, the
start of a GStreamer pipeline that gives raw video. For a USB camera:

```
./server/target/release/kittycam serve --camera 'v4l2src device=/dev/video0 ! image/jpeg,width=1280,height=720 ! jpegdec'
```

A camera without MJPEG has `video/x-raw` in place of `image/jpeg`, and no `! jpegdec`.
`--camera-rotation 180` turns the picture, and `--camera-frame-rate` sets fewer than 30 pictures a
second.

GStreamer is what the tests and a real camera need. Ubuntu packages it as `gstreamer1.0-tools` and
`gstreamer1.0-plugins-base`, `-good` and `-ugly`. A [network camera](docs/setup.md#2-switch-it-on)
also needs `gstreamer1.0-libav`.

Then, in another terminal, pair a browser with the link that `kittycam pair` prints:

```
export KITTYCAM_DATA_DIR=~/.kittycam
./server/target/release/kittycam pair
```

`kittycam phones` lists the paired phones, and `kittycam revoke NAME` locks one out at once.
Passkeys only work at the address given with `serve --origin`, which must be HTTPS or localhost.
