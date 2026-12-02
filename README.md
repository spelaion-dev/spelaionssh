# SpelaionSSH

A desktop manager of SSH and Telnet connections for Windows, Linux and macOS, made for teams:
the servers, folders and bastions are files a team shares through git, and what differs per
person, a user name or a password, stays with each person. Sessions open in tabs, panes and
several windows, one line can be typed into many of them at once, files move through a
built-in explorer, and an MCP server lets an AI agent use the connections the user allows.

Part of the [Spelaion](https://spelaion.dev) family, with
[SpelaionDB](https://github.com/spelaion-dev/spelaiondb).

## Status

**Nothing works yet.** This repository holds the design and an empty Cargo workspace:

- [`docs/product-spec.md`](docs/product-spec.md): what it must do, as numbered requirements.
- [`docs/architecture.md`](docs/architecture.md): how the pieces fit together.
- [`docs/adr/`](docs/adr/README.md): each decision, why it was made and whether it is accepted.
- [`docs/configuration.md`](docs/configuration.md): the configuration files, with a complete
  example of a team folder and of the personal folder.
- [`docs/contracts.md`](docs/contracts.md): what each crate gives the others, type by type.
- `testing/docker`: the servers the tests run against, in containers, with its README.
- `crates/` and `apps/`: the crates the architecture names. Three of them hold their contract
  (the types they share and the rules that can be tested); none connects to anything yet.

Work is tracked in the team's Plane project (`SSH`); GitHub issues are for reports from people
outside the team. The rules for whoever writes code here, agents and people, are in
[`AGENTS.md`](AGENTS.md); how to contribute is in [`CONTRIBUTING.md`](CONTRIBUTING.md).

## Build and test

With a stable [Rust](https://www.rust-lang.org/tools/install) toolchain (edition 2024, so 1.85
or later), from the repository's root:

```bash
cargo build --workspace
```

```bash
cargo test --workspace
```

The checks a pull request must pass besides the tests:

```bash
cargo fmt --all --check
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo deny check
```

CI runs them on Windows, Linux and macOS for every pull request
(`.github/workflows/ci.yml`).

The `spelaionssh` binary is built from `apps/cli`. The desktop app (`apps/desktop`) has no Tauri
project or page yet, so it needs neither Node nor the Tauri prerequisites for now.

## License

Apache-2.0. See [`LICENSE`](LICENSE).
