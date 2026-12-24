# kitty-cam

Watch a Raspberry Pi camera live from an iPhone. See
[how to set it up](docs/setup.md) and
[the design](docs/design.md).

Installing it needs NixOS. Working on it needs Rust, Node 22 and Make.

```
make setup
(cd e2e && npx playwright install chromium)
make test
make build
export KITTYCAM_DATA_DIR=~/.kittycam
./server/target/release/kittycam serve
```

Without a camera it shows a test pattern. To use one, add `--camera` and, as one argument, a
command that writes H.264 to its standard output. `{width}`, `{height}` and `{bitrate}` in it are
filled in. For a USB camera:

```
./server/target/release/kittycam serve --camera 'ffmpeg -nostdin -loglevel error -fflags nobuffer -f v4l2 -input_format mjpeg -framerate 30 -video_size {width}x{height} -i /dev/video0 -an -pix_fmt yuv420p -c:v libx264 -preset ultrafast -tune zerolatency -profile:v baseline -g 30 -b:v {bitrate} -flush_packets 1 -f h264 -'
```

Then, in another terminal, pair a browser with the link that `kittycam pair` prints:

```
export KITTYCAM_DATA_DIR=~/.kittycam
./server/target/release/kittycam pair
```

`kittycam phones` lists the paired phones, and `kittycam revoke NAME` locks one out at once.
Passkeys only work at the address given with `serve --origin`, which must be HTTPS or localhost.
