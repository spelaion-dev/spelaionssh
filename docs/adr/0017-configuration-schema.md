# ADR-017: The schema of the configuration files, in the folders SpelaionDB already uses

- **Status:** Accepted
- **Date:** 2026-12-02
- **Accepted by the owner:** 2026-12-02
- **Amends:** ADR-008 (the personal directory, and the schema it left to SSH-6), ADR-006 (how
  a connection names its route), and the wording of ADR-009, ADR-011, ADR-014 and ADR-015
  about production (what asks first)
- **Amended by:** ADR-042 (a team folder's keychain entries end the folder in `//` and write its
  path as SpelaionDB does; the folders' paths in `trusted-workspaces.toml` are read, for that
  alone)

## Context
ADR-008 decided the model: files shared through git in SpelaionDB's `.spelaion/` folder,
per-person values outside the repository, secrets by reference. It left the schema to this
decision, with one constraint: SpelaionDB must keep loading a folder that also holds
SpelaionSSH's files.

Reading SpelaionDB's code and decisions for it (commit `ae18589` and its ADR-009, ADR-022,
ADR-023, ADR-029 and ADR-075) settled more than the constraint:

- **SpelaionDB already planned this product.** Its ADR-023 named what is the brand's, for
  SpelaionSSH to share: the repository folder `.spelaion/` with its `tunnels/` and
  `known_hosts`; the personal folder, named `spelaion`, with each product's own state in a
  subfolder; and the keychain service, `Spelaion`, "so a tunnel password saved once serves
  both products". ADR-008 said the personal directory was SpelaionSSH's own; that was written
  before reading this, and it is wrong.
- **A network profile is a whole route.** A file in `tunnels/` holds a proxy and a chain of
  hops, and a database connection names it: `tunnel = "bastion-eu"`. ADR-006 described a route
  as a list of references to profiles; one name for the whole chain is simpler, is what the
  files already are, and still writes the route in full, once.
- **SpelaionDB refuses a field it does not know**, in every file it reads. So SpelaionSSH
  cannot add a field of its own to a file both read.
- **Its loader reads only `connections/` and `tunnels/`** by name in `.spelaion/`. A third
  directory is invisible to it.

## Decision

### Where files are
A team folder is a repository's `.spelaion/`. The personal folder is the brand's:
`%APPDATA%\spelaion`, `~/Library/Application Support/spelaion`, `~/.config/spelaion`, or
`SPELAION_USER_DIR`. In both, directories and files are either the brand's, shared with
SpelaionDB and in its format, or SpelaionSSH's own:

| | Team folder (`.spelaion/`) | Personal folder (`spelaion/`) |
|---|---|---|
| Shared, SpelaionDB's format | `tunnels/`, `known_hosts`, `connection-types.toml` | `tunnels/`, `known_hosts`, `connection-types.toml`, `user.toml` |
| SpelaionSSH's own | `servers/`, `clusters/` | `servers/`, `clusters/`, and everything under `ssh/` |
| SpelaionDB's own, never read | `connections/` | `connections/`, `trusted-workspaces.toml`, `db/` |

- **SpelaionSSH never adds a field to a shared file**, and edits one keeping everything it
  does not read. What only SpelaionSSH needs goes in a file of its own.
- `ssh/` holds what belongs to this product and this person: `trusted-folders.toml`,
  `agents.toml`, `settings.toml` and the local store `state.db` (ADR-013).

### A server
One file per server under `servers/`; directories are the tree's folders. Its id is its path
there without the extension, with `/` between folders (`prod/web-1`). A name that starts
with `_` is not a server.

| Field | |
|---|---|
| `schema_version` | `1`. A newer one is refused, never rewritten. |
| `name`, `description`, `tags` | For people. `name` defaults to the file's name. |
| `protocol` | `ssh` (default) or `telnet`. |
| `env` | An environment type of `connection-types.toml`: `dev`, `test`, `prod` or the team's own. |
| `host`, `port` | `port` defaults to 22 or 23. |
| `user` | Usually `${user.name}`. Not for Telnet. |
| `auth` | Methods to try in order: `agent`, `key`, `password`, `keyboard-interactive`. Default `["agent"]`. |
| `identity_file` | A private key outside the repository; with an agent, the only key to offer. |
| `password` | `{ secret = "…" }`, a reference (below). |
| `tunnel` | The name of a network profile; `""` for none. |
| `keepalive_interval`, `keepalive_count`, `connect_timeout` | Seconds and a count, for a server with no profile; a profile's own apply to its hops. |
| `[terminal]` | `type` (default `xterm-256color`), `encoding` (default `utf-8`), `scheme` (a color scheme's name, TERM-4; absent, the person's default; added by SSH-49). |
| `[session]` | `command` (instead of the shell), `env` (a table), `agent_forwarding`, `x11` (both off). |
| `[[forwards]]` | `type` (`local`, `remote`, `dynamic`), `port` (0: chosen for it), `to_host` and `to_port` (not for `dynamic`), `with_session` (`true`: it starts when a session of the server connects and stops when its last session closes; added by SSH-174). Listening is on `127.0.0.1` only, with no field for another address; a list replaces a folder's. SSH only (SSH-68). |

Reserved, and fixed by the item that builds it: `[container]` (SSH-96).

### Folders give defaults
A directory of `servers/` may hold `_folder.toml`: a display `name` and any field of a server
except `host`, as the default for every server in it and below. The nearest value wins: the
server's own, then each folder's going up. A table (`[terminal]`, `[session]`) is merged
field by field; a list replaces. The resolved value of every field can be shown with the
file it came from.

### Routes
A server's route is the network profile its `tunnel` names: the file `tunnels/<name>.toml`,
in SpelaionDB's format as it is (a proxy, hops in order, keep-alive and timeout). This amends
ADR-006's "a hop is a reference to a profile or to another connection"; the rest of ADR-006
holds.

- A team's server finds the profile in its own folder's `tunnels/`, then in the personal one.
  A personal server finds it in the personal one, else in the one open team folder that has
  it; if several have it, it is refused, never one picked.
- A profile that uses what SpelaionSSH does not speak (`ssm`, `kubernetes`) is refused for
  a server with a message that says which, never used in part.
- A route cannot be written inside a server's file: a chain used once is still a profile.

### Variables
As SpelaionDB's: `${user.<name>}` from the `[vars]` of `user.toml`, `${env:<NAME>}`, and `$$`
for a `$`. In any text value of a server, a folder file or a profile. One `user.toml` serves
both products, and SpelaionSSH edits only its `[vars]`.

### Secrets
The reference's text is SpelaionDB's: `keychain`, `keychain:<name>`, `prompt`, `env:<VAR>`,
`op://…`, `cmd:<command>`. The keychain service is the brand's, `Spelaion`.

- A network profile's entries have SpelaionDB's names, so a bastion's password is typed once
  for both products.
- A server's own entry is named apart from any database connection's:
  `ssh-repo:<folder>/<id>/password` in a team folder and `ssh~/<id>/password` for a personal
  one. `<folder>` is the folder's canonical path, which no file can choose.
- A named entry (`keychain:<name>`) follows SpelaionDB's naming, so one name is one secret
  in both; SSH-83 takes it from its code.

### Trust
SpelaionSSH keeps its own trust, in `ssh/trusted-folders.toml`: a folder trusted in
SpelaionDB is asked about again here, and each product reviews a change with its own
snapshot. What is pinned (ADR-014): every server and every `_folder.toml` (all fields but
display names and descriptions), every network profile, every cluster, `known_hosts` entry
by entry, and the environment types (their safeguards, not their looks).

A server is resolved only when it, every `_folder.toml` above it, its network profile and
the environment types are all as trusted.

### Environment types, and what asks first
`env` names a type of the shared `connection-types.toml` (SpelaionDB's ADR-029): its name and
its tone are what SpelaionSSH shows. That file cannot hold a field of ours, so SpelaionSSH
reads its own meaning into what is there: **a type that asks before running or changing
data** (`confirm_execution` or `confirm_data_changes`, which the built-in `prod` has) is a
**guarded** type. Where ADR-009, ADR-011, ADR-014 and ADR-015 say "production" or "red tone"
for what asks first (joining an input group, a paste of several lines, giving agents access,
stopping a container), it is a guarded type. The tone is only a color.

### Agent access
Never in a server's file, shared or personal. It is in the person's `ssh/agents.toml`, one
entry per server: its folder (none for a personal one), its id, and the capabilities turned
on. A team folder has nowhere to write it, which is how ADR-011's rule holds.

### Clusters
Reserved for ADR-015's items (SSH-102 fixes it): one file per cluster under `clusters/`, with
a context (usually `${user.kube_context}`), a namespace, a selector, an `env`, and optionally
the server whose `kubectl` to use. The `kubectl` program and the kubeconfig file can be set
only in the personal folder.

### Every file
`schema_version`; an unknown field is an error with its line; a `#:schema` comment with the
schema's address (`https://spelaion.dev/schema/ssh/…`); the JSON Schema is generated from the
Rust types and checked by a test. A file that does not load is a problem shown beside the
rest, which still loads.

## Consequences
- A team that uses both products has one repository folder, and each person one personal
  folder, one set of variables and one keychain: bastions and their passwords are set once.
- Two programs write `user.toml` and the personal `tunnels/`. Both write whole files
  atomically, so the last one wins a file; neither can corrupt it.
- SpelaionSSH is bound to SpelaionDB's format for the shared files, and to its versions of
  them: a profile written by a newer SpelaionDB than SpelaionSSH understands is refused.
- A folder is trusted twice, once per product.

## Revisit if
SpelaionDB changes a shared file's format: then both products move together, with an ADR in
each.
