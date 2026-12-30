# kitty-cam

Raspberry Pi camera server (`server/`, Rust) and iPhone web app (`web/`, TypeScript). `docs/design.md`
has the decisions. This repo is public: nothing private goes in.

`make setup` once, then `make test`. The `Makefile` has the rest, and `nix flake check` tests the
package and the NixOS module.

## Rules

- Test first when it would catch a plausible mistake, and see it fail: end-to-end in `e2e/` for a
  feature, a reproduction for a bug. Skip contrived tests.
- Do not weaken, skip or delete a test to get to green.
- Test only what we wrote, never how well somebody else's program or model works.
- API changes update `api/` first. Both test suites check against `api/examples/`.
- Hardware sits behind the `Camera` trait. Code for one camera or Pi model stays in its own adapter,
  and every adapter passes the same tests. The clock and the router have small interfaces with fakes.
- No cloud-hosted software handles video or logins.
- Work on a side branch. Merge with a pull request whose `test` workflow passed on its last commit and
  that has no conflicts. If `main` has changed the same part since, update it and check again. Only
  `.md` changes have no checks, and need none.
- Never force-push `main`.
- The owner is the author of every commit, Claude is the co-author. In a new clone, run
  `git config author.name "Isaac Duke"` and
  `git config author.email "89865565+irduke@users.noreply.github.com"`.
