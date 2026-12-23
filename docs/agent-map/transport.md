# Transport

`spelaion-transport`: a route in, an authenticated SSH connection to its last hop out, or a byte
stream to a target. It is **not in this repository**: it is shared with the other Spelaion
products and lives in [`spelaion-common`](https://github.com/spelaion-dev/spelaion-common), taken
by version tag (ADR-043). `Secret` comes with it, from `spelaion-secret` beside it. The files the
products share, `spelaion-files`, come from there by the same tag, and are changed and tried as this
file says: what our code adds to them is in `configuration.md` and `core.md`.

- **How it works, its rules, what the experiments found and its tests:**
  [`docs/transport.md`](https://github.com/spelaion-dev/spelaion-common/blob/v0.2.0/docs/transport.md)
  there, at the version this repository takes. It is this file's old text, so the `ADR-n` and
  `SSH-n` in it are SpelaionSSH's.
- **What the core asks of it:** `docs/contracts.md`, "Transport → core".
- **The version:** the root `Cargo.toml`, `[workspace.dependencies]`, and nowhere else but the
  links to its guides (this file, `docs/contracts.md` and `docs/agent-map/configuration.md`).
- **Its code on this computer**, once Cargo has fetched it: `spelaion-common-*` in
  `~/.cargo/git/checkouts`. To read, never to change.

## What our code must keep when it uses it
- **Forward every method of `Interaction` in every wrapper** (the core's `KeychainInteraction` and
  `ServingTyped`). The defaults are the safe answer (no, or nothing kept), so a method left out
  does not fail to compile: the person is just never asked, or never offered a new host key. Look
  for new ones when a version is taken.
- **Open a session channel only through `Connection::open_session`**, and ask for the rest through
  the transport's own methods: they give back what a server grants late.
- **A command that may end before reading its input** gets it through `SessionChannel::send`,
  never `write`, which then waits forever.
- `exec` has no time limit: put one around it, or use `exec_answered`.
- Its types are re-exported by the core (`spelaionssh_core::…`); an adapter never depends on it.
- **The dev profile's list in the root `Cargo.toml`** (`rsa`, `argon2`, `bcrypt-pbkdf`…) is for the
  keys the core's tests make: Cargo reads profiles only from the workspace it builds, so
  `spelaion-common`'s do not apply here.

## Trying a change of it here
Write it in a clone of `spelaion-common`, and have Cargo use that clone, with a file outside this
repository:

```toml
# ../try-transport.toml
[patch."https://github.com/spelaion-dev/spelaion-common"]
spelaion-transport = { path = "C:/path/to/spelaion-common/crates/spelaion-transport" }
spelaion-files = { path = "C:/path/to/spelaion-common/crates/spelaion-files" }
```

```sh
cargo --config ../try-transport.toml test --workspace
git checkout Cargo.lock   # that build rewrote it
```

Never commit the `[patch]` nor that `Cargo.lock`: CI's `deny` job refuses both.

## Taking a new version
1. The change is merged there, with its tests, and an owner tags it.
2. Here, the new tag in the root `Cargo.toml`, `cargo check` to write it in `Cargo.lock`, and the
   links above. Look at the diff of `Cargo.lock`: only what the version needs may move.
3. Run the whole suite against `testing/docker`: the core's tests are what tests a version here,
   and the only ones that run it with our `Cargo.lock`, whose versions of its dependencies can
   differ from the ones `spelaion-common` tested it with.
4. The pull request says what changed between the two tags. It is an ordinary one: the change was
   approved there. Changing `deny.toml` or the check in CI waits for the other owner (ADR-045).

CI's check is `.github/scripts/check-spelaion-common.py`. It fails unless `Cargo.lock` names one
tag of `spelaion-common`, with the commit that tag names there, which is on its `main`, and no
`[patch]` replaces it. No Cargo configuration in the repository (`.cargo/config.toml`, in any
folder) may have `paths`, `[source]` or `include`: the first two put a folder in the crate's
place and leave `Cargo.lock` as it was, and `include` reads them from another file. It needs only
git and Python 3.11, so it runs anywhere.

**A security fix** follows ADR-043, point 5: it is written in a private advisory of
`spelaion-common`, and released here right after it is public.
**An advisory in a dependency of the transport** needs no version: `Cargo.lock` is ours, so
`cargo update -p <crate>` fixes it here, unless the code has to change.

## Tests
The transport's own tests run in `spelaion-common`'s CI, against its own servers. Here:
- `testing/docker` and `testing/support` stay whole, for the core. The two repositories' servers
  use the same ports: bring one of them up as an environment with other ports
  (`scripts/testenv.ps1`).
- What only the core's tests try against real servers is in `docs/agent-map/core.md`: among it, the
  hybrid key of a person (`tests/hybrid_user_key.rs`) and a converted PuTTY key
  (`tests/install_key.rs`).
- Agents (OpenSSH's and Pageant) are tried by its `tests/agent.rs` there. On Windows, by hand; say
  which were.
