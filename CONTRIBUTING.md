# Contributing to SpelaionSSH

Thanks for wanting to help. Bug reports, ideas and pull requests are all welcome.

## Before you start
- **Read [`AGENTS.md`](AGENTS.md).** It holds the project's rules: where each piece lives, what
  must never happen (secrets in logs or files, security decided outside the core, a changed SSH
  key accepted with one click…) and what "done" means. It is written for AI coding agents,
  which write most of this code, and it applies to people just the same.
- **Decisions live in [`docs/adr/`](docs/adr/README.md).** If a change contradicts an ADR,
  propose a new ADR that supersedes it instead of working around it.
- **Big changes:** open an issue first, so we can agree on the approach before you spend time
  on it.
- **Where work is tracked:** the maintainers plan and track their work in Plane; GitHub issues
  are where anyone else reports bugs and proposes ideas. An issue we accept is linked from
  Plane, so it is not done twice.
- Everything in the repository is in English: code, comments, docs, tests and commit messages.
  The interface's texts are in English and Spanish.

## Building and testing
With a stable Rust toolchain, see "Build and test" in the [README](README.md). The checks a
pull request must pass:

```bash
cargo fmt --all --check
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo test --workspace
```

```bash
cargo deny check
```

CI runs them on Windows and Linux for every pull request, with the desktop app's frontend
build, and on macOS too for each push to `dev` and `main` and for a release's pull request into
`main` (GitHub's macOS runners are too scarce to hold every pull request on them).

- Tests that need real servers run against containers (`testing/docker`, with its README).
  Without their variables those tests are skipped, and a skipped test does not count as
  tested. CI's job "Tests against real servers · Linux" runs them with nothing skipped.
- Several checkouts testing at once each use an environment: a copy of `testing/docker` with
  its own compose project, ports and keys, outside every checkout (`scripts\testenv.ps1`;
  testing/docker/README.md, "Several environments at once").
- If something could not be tested (an operating system you do not have, an SSH agent…), say
  so in the pull request.

### The smoke test of the app, on Windows
The smoke test drives the built app (`apps/desktop/smoke/run.mjs`). On Windows one script builds
it, starts the testing/docker services it reaches, runs it, and removes afterwards only what that
run created (also after a failure or Ctrl+C, and a killed run's leftovers at the next start):

```powershell
powershell -NoProfile -File scripts\full-smoke.ps1
```

- `-NoBuild` reuses the app already built (refused when it was built from another commit or
  working tree, unless `-AllowStaleBuild`); `-KeepContainers` leaves the services up for the next
  run, and `-RemoveKeptContainers` removes them; `-KeepArtifacts` keeps the screenshots and logs
  of a run that passed; `-DryRun` prints what it would do and changes nothing.
- Its other arguments go to `run.mjs`, which takes them by hand too (`npm run smoke --
  --list`): `--list` prints the steps with their numbers; `--only "<step>"` (repeatable) runs
  only those, `--from "<step>"` that one and every step after it, `--skip "<step>"` (repeatable)
  leaves one out. A step is its number, part of its name or a `/regular expression/`. A step
  run alone brings the earlier steps it needs (a saved connection, a trusted key, an open
  session), and runs them as a full run does.
- `-TestEnv <name>` (or `SPELAION_TESTENV`) runs it against an environment of
  `scripts\testenv.ps1`, which it uses as it is: it starts and removes nothing of it. One smoke
  test at a time uses an environment or compose project (a lock of its own), and smoke tests of
  different environments run at the same time.
- It stays out of your way, so you can keep using the computer: the app's windows are never
  shown and never take the focus, and your mouse and keyboard do not reach them. Set
  `SMOKE_SHOW_WINDOW=1` to open them on the screen and watch a run (then leave the mouse and the
  keyboard alone). On Linux run it under a virtual display (`xvfb-run -a npm run smoke`): without
  one it refuses to start, unless you ask to watch.
- The summary is in `target/full-smoke/last-summary.txt`. CI runs every step.
- The build has WebView2's debugging port inside it. The script picks a free one for its
  folder (or takes `SMOKE_CDP_PORT`), so smoke tests of several checkouts can run at once; by
  hand, give each checkout its own `SMOKE_CDP_PORT` for `smoke:build` and `smoke` both.

## Pull requests
- Pull requests target `dev`. Rebase on it if it moved while you worked (`git fetch` and
  `git rebase origin/dev`).
- One change per pull request, with tests that would fail without it. Changes to the security
  barriers (host keys, the trust of team folders, agent access, the redaction of secrets) need
  tests that try to get around them.
- Commit subjects go into the release notes as they are, so write them to be read there.
- **Sign off every commit** (`git commit -s`): the `Signed-off-by` line certifies the
  [Developer Certificate of Origin](https://developercertificate.org/), that you have the right
  to submit the change under the project's license. There is no CLA.
- The checks are the code reviewer: a pull request is merged when they pass and it agrees with
  the rules above. One that changes a decision (`docs/adr/`) or a security file
  (`.github/CODEOWNERS`) also needs the approval of an owner who is not its author.

## Reporting problems
- **Bugs and ideas:** [open an issue](https://github.com/spelaion-dev/spelaionssh/issues/new).
- **Security problems:** never in a public issue. Until the repository has a `SECURITY.md`,
  write to a maintainer privately.

By contributing you agree that your contribution is licensed under the
[Apache License 2.0](LICENSE).
