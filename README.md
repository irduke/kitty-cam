# kitty-cam

Watch a Raspberry Pi camera live from an iPhone. See [the design](docs/design.md) and
[how to set it up](docs/setup.md).

Needs Rust, Node 22 and Make.

```
make setup
(cd e2e && npx playwright install chromium)
make test
make build && ./server/target/release/kittycam
```

Then open http://127.0.0.1:8080. To open it from other devices on your network, add
`--addr 0.0.0.0:8080`. There is no login yet, so do not expose it to the internet.
