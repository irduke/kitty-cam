# kitty-cam

Raspberry Pi camera service (`server/`, Rust) and iPhone web app (`web/`, TypeScript).
The plan and the state of every slice are in `docs/design.md`.

## Always use TDD
1. Start a slice with a failing end-to-end test in `e2e/`. Run it and see it fail for the expected reason.
2. Write a failing unit test for the smallest missing piece, and run it.
3. Write only enough code to pass, then refactor with tests passing.
4. Repeat until the end-to-end test passes.
5. Merge through the gate below.

Bug fixes start with a test that reproduces the bug. Show the user the failing result before the passing one.
Do not weaken, skip or delete a test to get to green.

## The build loop
The loop is for substantial code changes. The lead makes small changes alone, without agents, but still
with a test first and through the merge gate.

Work runs in a loop until every slice is done, without waiting for the user:

1. **Lead writes failing tests** for the next slice while the agents finish the current one:
   end-to-end, server and web. `api/` and `e2e/` are the contract.
2. **Implementation agents** make them pass in parallel, one owning `server/` and one `web/`, each
   in its own git worktree and branch. They may add tests but never change the lead's.
3. **A review agent**, which did not write the code, tries to break it and proves what it finds.
4. **Lead validates.** Fix real findings through the implementation agent and review again.
   When everything passes, merge both into the slice branch and go through the merge gate.

## Merge gate
Never commit directly to `main`, and never force-push it. Push the slice branch and open a pull
request. Merge it only when the branch is up to date with `main` and the GitHub `test` workflow has
passed on its last commit. Check it every time with `gh run list --branch <branch>`. If `main` has
moved, update the branch and let the workflow run again. A pull request that changes only `.md` files
has no checks, and needs none.

## Rules
- The owner is the author of every commit, Claude is the co-author. Set this once in a new clone:
  `git config author.name "Isaac Duke"` and
  `git config author.email "89865565+irduke@users.noreply.github.com"`. Keep the `Co-Authored-By`
  line.
- Keep code clean: small modules with one job, clear names, no dead code, no `unsafe`, and
  comments only for what the code cannot say. Refactoring is part of every TDD loop.
- Test only what we wrote: code, settings, patches and how we wire things together. Never test how
  well somebody else's program or model works.
- Build one slice at a time, in order. Do not add code for later slices.
- The server is camera agnostic. Hardware sits behind a `Camera` trait, and code for a
  specific camera or Pi model stays inside its own adapter. Every adapter passes the same tests.
- The clock and the router also sit behind small interfaces with fakes. Paired phones are kept in
  plain files, which tests put in temporary directories.
- API changes update `api/` first. Both test suites check against `api/examples/`.
- The router port is open only while a pairing code is live or a phone is paired.
- No cloud-hosted software handles video or logins.

## Commands
`make setup`, `make test`, `make test-server`, `make test-web`, `make test-e2e`,
`make test-certificates`, `make build`, `make icons`. `nix flake check` tests the package and the
NixOS module.
