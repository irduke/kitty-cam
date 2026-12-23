# kitty-cam

Watch a Raspberry Pi camera live from an iPhone. See
[how to set it up](docs/setup.md), [how to work on it from afar](docs/remote-work.md) and
[the design](docs/design.md).

Needs Rust, Node 22 and Make.

```
make setup
(cd e2e && npx playwright install chromium)
make test
make build
export KITTYCAM_DATA_DIR=~/.kittycam
./server/target/release/kittycam serve
```

Without a camera it shows a test pattern. To use one, add `--camera` and a command from
[the settings file](deploy/kittycam.conf), where the settings are explained.

Then, in another terminal, pair a browser with the link that `kittycam pair` prints:

```
export KITTYCAM_DATA_DIR=~/.kittycam
./server/target/release/kittycam pair
```

`kittycam phones` lists the paired phones, and `kittycam revoke NAME` locks one out at once.
Passkeys only work at the address given with `serve --origin`, which must be HTTPS or localhost.
