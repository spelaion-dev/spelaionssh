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
- If something could not be tested (an operating system you do not have, an SSH agent…), say
  so in the pull request.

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
  the rules above. One that changes a decision (`docs/adr/`) or a security file also needs a
  maintainer's approval.

## Reporting problems
- **Bugs and ideas:** [open an issue](https://github.com/spelaion-dev/spelaionssh/issues/new).
- **Security problems:** never in a public issue. Until the repository has a `SECURITY.md`,
  write to a maintainer privately.

By contributing you agree that your contribution is licensed under the
[Apache License 2.0](LICENSE).
