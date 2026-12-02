# Configuration

`crates/spelaionssh-config`: the files (ADR-008, ADR-014, ADR-017). What each file looks like
is `docs/configuration.md`. No network, and never a secret's value.

## State
Only its contract is there (`src/lib.rs`): `ConnectionKey`, `ResolvedConnection`,
`SecretRef`, `ResolveError`. The code arrives with SSH-13 (the model and the personal
folder), SSH-32 (folders and inheritance), SSH-33 (network profiles), SSH-34 and SSH-83
(secret references), SSH-39 (team folders and trust), SSH-82 (variables) and SSH-87
(`check`).

## Contract
`docs/contracts.md`, "Configuration → core": `load`, `list`, `resolve`. `resolve` refuses in a
fixed order and resolves nothing of an item before refusing it.

## Rules
- **Two kinds of file.** SpelaionSSH's own (`servers/`, `clusters/`, everything under the
  personal `ssh/`) and the brand's, shared with SpelaionDB in its format (`tunnels/`,
  `known_hosts`, `connection-types.toml`, `user.toml`). Never add a field to a shared file:
  SpelaionDB refuses a field it does not know. Edit one keeping what you do not read
  (`toml_edit`), and touch only `[vars]` of `user.toml`.
- **A file is written whole and atomically**, keeping its comments and order, so a change
  made in the app is a small diff. A file of a newer `schema_version` is refused, never
  rewritten. An unknown field is an error with its line. A file that does not load is a
  problem shown beside the rest, which still loads.
- **A route is a network profile**: `tunnel = "<name>"`. A team's server looks in its own
  folder's `tunnels/`, then the personal one; a personal server in the personal one, else in
  the one open folder that has it; several is a refusal. A profile with `ssm` or `kubernetes`
  is refused for a server, never used in part.
- **Trust is pinned to content** and is SpelaionSSH's own (`ssh/trusted-folders.toml`). A
  server is resolved only when it, every `_folder.toml` above it, its network profile and the
  environment types are as trusted. Before that: no variable replaced, no secret reference
  given out, no command named. What the app's own editor saves records its own snapshot.
- **A repository's file never chooses a program**, and has no field for agent access: that is
  only the person's `ssh/agents.toml`.
- **Keychain entry names carry the team folder's canonical path**, which no file can choose:
  two repositories never share an entry. A network profile's entries have SpelaionDB's names,
  so a bastion's password is typed once for both products; take those names from its code
  (`crates/spelaion-config/src/secrets.rs` and `load.rs`), do not guess them.
- **What asks first is a guarded environment type** (`Environment::guarded`): one whose type
  in `connection-types.toml` has `confirm_execution` or `confirm_data_changes`. Never the
  tone.
- A relative path in a team folder hangs from the repository's root; `~/` is the home. A
  private key inside a team folder is refused.

## Reading SpelaionDB
The shared formats are its code, not a description of it: `crates/spelaion-config/src/model.rs`
(`TunnelFile`, `HopConfig`, `ProxyConfig`, `ConnectionTypesFile`), `vars.rs`, `secrets.rs`,
`trust.rs`. Read them with `gh api repos/spelaion-dev/spelaiondb/contents/<path>`. ADR-017
was written against commit `ae18589`; if a format has changed since, that is an ADR here.

## Tests
Round trips that change only the edited lines; each inherited field at each level; each
refusal of `resolve`, in order; a pull that changes `host` giving out nothing until accepted;
two repositories with the same secret name kept apart; fixtures of real SpelaionDB files that
must still load in both. `check` has a fixture per error and per warning.
