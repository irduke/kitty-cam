# kitty-cam

Raspberry Pi camera service (`server/`, Rust) and iPhone web app (`web/`, TypeScript).
The plan and the current slice are in `docs/design.md`.

## Always use TDD
1. Start a slice with a failing end-to-end test in `e2e/`. Run it and see it fail for the expected reason.
2. Write a failing unit test for the smallest missing piece, and run it.
3. Write only enough code to pass, then refactor with tests passing.
4. Repeat until the end-to-end test passes.
5. Merge through the gate below.

Bug fixes start with a test that reproduces the bug. Show the user the failing result before the passing one.
Do not weaken, skip or delete a test to get to green.

## Parallel work
Once a slice has failing end-to-end, server and web tests, two subagents make them pass in
parallel: one owns `server/`, the other `web/`. Each works in its own git worktree and branch.
The tests, `api/` and `e2e/` are the shared contract, so neither subagent edits them.
The lead reviews both branches and merges them into the slice branch, `slice-N-name`.

## Merge gate
Never commit directly to `main`. Push the slice branch, wait for the GitHub `test` workflow to
pass on that exact commit, then fast-forward `main` to it. GitHub cannot enforce this on a
private repo without a paid plan, so check it every time with `gh run list --branch <branch>`.

## Rules
- Keep code clean: small modules with one job, clear names, no dead code, no `unsafe`, and
  comments only for what the code cannot say. Refactoring is part of every TDD loop.
- Build one slice at a time, in order. Do not add code for later slices.
- The server is camera agnostic. Hardware sits behind a `Camera` trait, and code for a
  specific camera or Pi model stays inside its own adapter. Every adapter passes the same tests.
- The clock, storage and router also sit behind small traits with fakes.
- API changes update `api/` first. Both test suites check against `api/examples/`.
- No router port is opened until pairing and login exist (slices 3 to 5).
- No cloud-hosted software handles video or logins.

## Commands
`make setup`, `make test`, `make test-server`, `make test-web`, `make test-e2e`, `make build`
