# kitty-cam

Watch a Raspberry Pi camera live from an iPhone. See [the design](docs/design.md) and
[how to set it up](docs/setup.md).

Needs Rust, Node 22 and Make.

```
make setup
(cd e2e && npx playwright install chromium)
make test
make build && ./server/target/release/kittycam serve
```

Then, in another terminal, pair a browser with the link that `kittycam pair` prints:

```
./server/target/release/kittycam pair
```

`kittycam phones` lists the paired phones, and `kittycam revoke NAME` locks one out at once.
Phones are remembered in `data`, or wherever `--data-dir` says; give every command the same one.
Passkeys only work at the address given with `serve --origin`, which must be HTTPS or localhost.
