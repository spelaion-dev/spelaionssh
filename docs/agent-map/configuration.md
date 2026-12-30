# Configuration

`crates/spelaionssh-config`: the files (ADR-008, ADR-014, ADR-017). What each file looks like
is `docs/configuration.md`. No network, and never a secret's value.

## State
The contract (`src/lib.rs`: `ConnectionKey`, `ResolvedConnection`, `SecretRef`,
`ResolveError`) and, from SSH-13, the server file and the personal folder:

- **The files the Spelaion products share are `spelaion-files`'** (ADR-043), taken from
  `spelaion-common` by the transport's version tag: network profiles, `connection-types.toml`,
  `[vars]`, a reference's text and the shared entries' names, how snapshots are compared,
  `known_hosts` entries,
  `FileProblem`, atomic writes. Its guide is
  [`docs/files.md`](https://github.com/spelaion-dev/spelaion-common/blob/v0.4.0/docs/files.md).
  To change one: a pull request and a version there first (`transport.md`, "Trying a change of it
  here"). Here is what this product adds to each, and "What stays ours" below. **Never turn on its
  feature `secrets` in this crate**: CI builds it alone, where using it does not compile.
- `model.rs`: `ServerFile`, the server of ADR-017 as written, and `parse_server`. A password
  is a `PasswordRef`, its reference kept as text and never interpreted here yet. `check_version` is
  the shared check, saying that it was SpelaionSSH that wrote a newer file.
- `folder.rs`: the personal folder (`SPELAION_USER_DIR`, else SpelaionDB's own default, read
  the same way as its `load.rs`), ids and the walk of `servers/`.
- `config.rs`: `Config::load`, `list`, `folders`, `problems`, `server`, `inherited` and
  `resolve`. `resolve` handles a personal server with its folders' defaults; a team folder's
  is always `Untrusted`, and whatever needs a later item (a `$`, a `tunnel`, an `env`, a
  `password`) is `Invalid`, saying what and naming the folder file when the value is
  inherited.
- `inherit.rs` (SSH-32): `FolderFile` (`_folder.toml`, in `model.rs`) applied to a server:
  `InheritedServer` is the merged `ServerFile` plus the file of each `Field`. A folder file
  that does not load holds back every server below it (`Invalid`), never skipped: a lost
  `env = "prod"` would make a guarded server look like any other. A folder's SSH-only
  defaults (`Field::ssh_only`) do not reach a Telnet server.
- `vars.rs` (SSH-82): `${user.<name>}`, `${env:<NAME>}`, `$$`, read by `spelaion-files`, which
  also edits only the `[vars]` of `user.toml`. Added here: an empty value counts as missing, and
  `${env:<NAME>}` takes only the names `${user.<name>}` does (the shared reader takes any the
  system may have). `variables` first, to look each one up and tell every missing one together,
  then `expand`. `resolve` replaces the variables of the inherited server (`texts_mut`) before
  anything else: the missing `${user.…}` together (`MissingVariables`), then malformed ones and
  unset `${env:…}` (`Invalid`). Never in `password`. `resolve_with` takes the environment, for
  tests (edition 2024 makes `set_var` unsafe, which the workspace forbids).
- `save.rs`: merges a server's new values into the file's `toml_edit` document, so only the
  changed lines change; `atomic.rs` writes it (the shared one; a new file is its owner's only).
  `delete_personal_server` removes a server's file, loaded or not (SSH-21).
- `settings.rs` (SSH-48): `ssh/settings.toml`, the person's preferences: `Settings`, every
  field defaulted, checked by `Settings::invalid` (ranges, the window title's placeholders, a
  control character in a program: `x_server.program`, `kubernetes.kubectl`, `files.editor`),
  `load_settings` and `save_settings` (atomic, keeping comments, refusing to rewrite a file
  that does not load), and `settings_schema`.
- `tree.rs` (SSH-35): `Config::environment_badge`, a server's `env` named as the tree shows it
  (built-in and personal types until team folders are trusted), and `move_personal_server`,
  which renames a server's file into another folder and never over another server.
- `naming.rs`: `Config::new_personal_id`, a free id for a new server made from its name
  (characters a file cannot have become `-`, then `-2`, `-3`…, letter case aside).
- `schema/server.schema.json` and `schema/folder.schema.json`, kept equal to the types by a
  test (`SPELAIONSSH_WRITE_SCHEMA=1 cargo test -p spelaionssh-config` rewrites them).

- `types.rs` (SSH-116): `connection-types.toml`, read and checked by `spelaion-files` (every
  field, `deny_unknown_fields`, the masking patterns too) and merged here as SpelaionDB's
  `types.rs` does: looks personal, then the first team, then built-in; `guarded` is any layer's
  `confirm_execution || confirm_data_changes`, never turned off. Waivers are SpelaionDB's editor's
  only and never loosen `guarded`. When SpelaionDB adds a field, the whole file stops loading here
  until a version of `spelaion-files` has it: take it, with its line in `SPELAIONDB_FIELDS` or
  `SPELAIONDB_WAIVERS` of `tests/environment_types.rs`. A new safeguard goes in
  `safeguards_snapshot` only when it is on, or every folder already trusted would ask for a review.
  A masking pattern that is not one is said with its type, its place and its text
  (`MaskPatternProblem`): the shared error names neither, and only SpelaionDB masks, so the person
  may never have seen it. `FileProblem` has no reason for it: `MaskPatternProblem::of` finds it
  again from the sentence. What a file that does not load stops is in `tests/shared_files.rs`: the
  personal one, every server and cluster with a type; a trusted team folder's, all of that
  folder's servers and clusters, since what they were trusted with is not known. The personal layer
  is loaded; team layers are not, because no folder is trusted yet: SSH-39 loads them and
  passes the trusted ones to `resolve_type`, and a trusted folder's broken file then holds
  back the typed servers it touches. A type's name is an `EnvironmentName` (ADR-027, SSH-187):
  `BuiltIn { id: BuiltInType }` when no layer names a built-in type or the name a layer gives
  is exactly its English one (`BuiltInType::english_name`, trimmed), else `Written { text }`
  (a type of the files' own with no name is written as its id). Each interface words a
  built-in name from its own texts; `english()` and `Display` are the CLI's and MCP's.

- Port knocking (SSH-121): `knock` (a list of `KnockStep`) and `knock_pause_ms` in a server's
  file or a folder's, inherited like any field; `port_knock` in `config.rs` makes the
  connection's `PortKnock` and refuses it when the route starts with a proxy or a command
  (`docs/configuration.md` says why). SSH-33 gives `port_knock` the real route.
- Port forwards (SSH-68): `forwards` (a list of `ForwardEntry`: `type`, `port`, `to_host`,
  `to_port`, and `with_session` of SSH-174, written only when `true`) in a server's file or a
  folder's, inherited as a list that replaces;
  `checked_forwards` in `config.rs` gives `ResolvedConnection::forwards` and refuses a local or
  remote one without where it goes, a dynamic one with it, and a Telnet server's. `save.rs`
  writes `[[forwards]]` tables saved again as one `forwards = [{ … }]` line, the key spaced as
  any other (`tests/forwards.rs`, `save.rs`'s tests).

- `password = { secret = "keychain" }` (SSH-34): a personal server's own entry,
  `server_password_entry` (`ssh~/<id>/password`), as `SecretRef::Keychain`; the core reads
  it (`spelaionssh_core::secrets`). Every other reference is refused without repeating what is
  written (a password typed there by mistake would be shown) until SSH-83.
- `quick.rs` (SSH-38, CONN-5): `QuickTarget::parse` reads `user@host[:port]`, `ssh://…` and
  `telnet://…` (IPv6 in brackets), refusing what is not one and saying why; `text` writes it
  back; `key` is a `quick:` id, which no file's id can be (`:` is refused), one per target.
  `Config::resolve_quick` makes it a connection with every default: the agent, then a password
  or the server's questions; no profile, type or secret reference; every trusted folder's
  `known_hosts` as for a personal server.
- `schemes.rs` (SSH-49, TERM-4): the app's two color schemes (`builtin_schemes`, the
  family's light and dark looks) and the person's, one file each in `ssh/schemes/`
  (`load_schemes`, `save_scheme`, `delete_scheme`): colors only, `#rrggbb` or `#rrggbbaa`, with
  `deny_unknown_fields`. `choose_scheme` picks a session's: its files' `[terminal] scheme`, else
  the settings' `terminal.scheme` (`system` follows the app's theme); a name the person does
  not have falls back and is reported. `[terminal] scheme` is inherited as the other
  `[terminal]` fields (`Field::TerminalScheme`).
- `highlight.rs` (SSH-306, TERM-14): the person's highlighting rules,
  `[[terminal.highlight_rules]]` of `ssh/settings.toml` (`HighlightRule`;
  `ready_highlight_rules`, the default list, every one off), checked with the settings
  (`highlight_problem`). `Config::highlight` gives the ids a personal server's files name
  (`[terminal] highlight`, `Field::TerminalHighlight`), and always `None` for a team folder's,
  whose field is ignored rather than refused: a server moved there keeps its file as it is.
  Nothing here matches text, and a pattern is not checked here: the page has the only matcher.
- `profiles.rs` (SSH-33): `ProfileFile`, SpelaionDB's `TunnelFile`, read, checked and saved by
  `spelaion-files`. `Config` loads every
  layer's `tunnels/`; `find_profile` applies the lookup rules (several team folders is a
  refusal; a team folder's profile waits for trust, SSH-39); `route_of` makes the contract's
  route, refusing SSM, Kubernetes, password references (SSH-83) and a command after the first
  hop. A profile with a `[before]` (SSH-398, SSH-405) goes through `profile_before_connect.rs`,
  the barrier of whose program may run: `with_variables` replaces its `${user.…}` and `resolve`
  judges it again, and `route_of` puts it in `ResolvedRoute::before` or refuses it
  (`tests/profile_before_connect.rs`). `way_as_written` is only for what shows, checks or edits a
  profile. The server's variables and its profile's go through one `Replacer`, so every missing
  one is asked together. `save_personal_profile` gives why a profile is refused as a
  `ProfileProblem`, found again from the shared crate's sentence (`problem_said`; its test goes
  through every reason); `delete_personal_profile`
  refuses while `servers_naming_profile` names any. For the profile editor (SSH-36):
  `personal_profiles` lists the personal folder's, read or not; `personal_profile` is one as
  its file says it; `resolve_personal_profile` makes one a route on its own (its variables
  replaced, all the missing ones together, then `route_of`), for its connection test.
  `ProfileProxyKind::Socks4` (SSH-316, SpelaionDB's `socks4` since its v0.23.0) has a `user`,
  sent as its user id, and refuses a `password` when the file loads, as `validate_tunnel` does.

- `references.rs` (SSH-83): `secret_reference(text, &SecretOwner)` turns a reference's text
  into a `SecretRef` and names its entry: the owner's own (`SecretOwner::own_entry`: a
  server's `ssh~/…` or `ssh-repo:<folder>//…`, a profile's hop or proxy with SpelaionDB's
  `~/tunnel/…` or `repo:<folder>//tunnel/…`), a named one (raw in the personal layer,
  `repo:<folder>//<name>` in a team folder), refusing names with another entry's prefix and,
  from a team folder, `op://` and `cmd:` until trust (SSH-39). No message repeats the text.
  The core reads them (`spelaionssh_core::secrets`, `Programs` for `op` and `cmd:`).
  An entry SpelaionDB reads too is named by `spelaion-files` (`KeychainScope`), a server's own here
  (ADR-042): the folder in its full form (`open_folders::full`, `\\?\` on Windows), then `//`. A
  folder the shared crate would not name (a relative path written by hand) keeps the same form.
  `tests/keychain_names.rs` holds its names as text for each system. Never change one alone.
- `old_entries.rs` (SSH-313, ADR-042): the older names an entry may still be under, and only
  those that no other folder can have written. It looks at the disk and at both products' lists
  of trusted folders each time, never at what is loaded; anything it cannot look at or read is
  "not certain", and the name is not given out (the rule is `only_this_folder`, shared; the lists
  are read here). Of SpelaionDB's `trusted-workspaces.toml` it reads
  the paths and nothing else, for this check only.

- `added_keys.rs` (SSH-163): `ssh/keys.toml`, the key files the person added to the keys page
  (`expand_home` reads a path's leading `~/` as the home folder, as the page's paths do)
  (`added_keys`, `add_key_file`, `remove_key_file`); refused, and not written over, when it
  does not load. `key_passphrase_entry` names a key passphrase's keychain entry,
  `key:<canonical path>`, as SpelaionDB's ADR-090 does.
- `trust.rs` (SSH-39): `ssh/trusted-folders.toml` (`TrustFile`: per folder root, snapshots of
  servers, folder files, profiles and clusters as flattened `field = TOML value` pairs, the types'
  safeguards, `known_hosts` entries). `Config::resolve_with` gates a team server: not in the
  file is `Untrusted`; `Config::review` compares the server, every `_folder.toml` above it,
  its profile in the folder, the types and the folder's `known_hosts` (entry by entry), and
  any difference is `NeedsReview` before anything else is read. `trust_folder` and `accept_review` read the file again from disk,
  refuse one that does not load, and write it atomically. A team profile is used by a
  personal server only while trusted and unchanged. `trusted_known_hosts` (SSH-86) gives a
  trusted folder's `known_hosts` as `TeamKnownHosts`: its text read once, every entry not
  trusted left out as an empty line (lines keep their numbers). `resolve_with` puts them in
  `ResolvedConnection::team_known_hosts`: a team server its own folder's, a personal server
  every open trusted folder's. The core passes them to the transport as they are.
  A team folder's file never chooses a program: `cmd:`, `op://` and a hop's `command` are
  refused from one even trusted (AGENTS.md).
  The whole folder (SSH-84): `Config::folder_trust` is `NotOpen`, `Untrusted` or `Trusted`
  with every `ItemReview` (a server, a folder file, a profile, the types, `known_hosts`) as
  `folder_review` finds it, the same comparisons a server's review makes. `accept_items`
  takes the items as they were shown, compares them with the review against the trust file
  on disk, and refuses them all (`TrustError::ChangedSinceShown`) when one differs: a file
  changed again, an item accepted elsewhere, a forged list. A broken file is not an item.
- `Config::needs` and `named_secrets` (SSH-85): what a connection needs that may be missing,
  without reading a secret. Variables come from `resolve_with`'s `MissingVariables` (so the
  same gate applies first); named secrets from the inherited server's `password` and its
  route's hops and proxy, each as `NamedSecret { name, entry }` via `secret_reference`. A route
  named by a missing variable is not known yet: its secrets come on the next ask.
  `remove_user_variable` drops one key of `[vars]` with `toml_edit`, keeping the rest of the
  file (SpelaionDB's too) and never rewriting one that does not load.
- `snippets.rs` (SSH-73, WORK-9): `ssh/snippets/` of the personal folder, walked as `servers/`
  is (`find_servers`; a `_folder.toml` there is a problem). `SnippetFile` is
  `deny_unknown_fields`; `parse_snippet` checks the line (one line, only `${server.*}` and
  `$$`) and the keys (`settings::shortcut_problem`). `expand_snippet` replaces the variables for
  one session's `ServerValues` and refuses a value that would add a control character
  (`SnippetError::ControlCharacter`; a line that is not a snippet's is `Invalid(SnippetProblem)`,
  as `check_snippet_line` gives it). A
  security barrier (SSH-238, SSH-245): `ServerValues::name_from` and `server_from` (`ValuesFrom`,
  default `Elsewhere`) say who wrote the values, and a value not the person's goes in only when
  `value_refusal` (the allowlist: not empty, no leading `-` or `@`, not only dots, ASCII letters,
  digits and `. _ - : @`) finds nothing, each tag alone; otherwise `SnippetError::Refused {
  session, field, reason }`. Checked per value before it goes in, never on the finished line, and never
  changed to pass. Its unit tests try every character the item lists in each variable.
  `save_snippet`, `delete_snippet`, `export_snippets` and `import_snippets` (free ids only) write
  whole files atomically. Schemas: `snippet.schema.json`, `snippets-export.schema.json`.
  `tests/snippets.rs`.
- `team_snippets.rs` (ADR-031): a team folder's `snippets/`, walked as `servers/` is, into
  `Config::team_snippets` (`TeamSnippetEntry`, sorted by key; none for a folder out of reach).
  A security barrier. `TeamSnippetFile` has no `keys` nor `button`: `parse_team_snippet` names
  either at its line (as `UnknownField`) before serde's own refusal, then refuses a tab and
  whatever `check_snippet_line` refuses. Trust: `TrustedFolder::snippets`, a snapshot of every
  field but the description (the name is pinned, unlike a server's); `ReviewItem::Snippet(id)`
  in `folder_review_snapshot`, `trust_folder` and `accept_items` (never in `accept_review`, a
  server's). `Config::team_snippet(key)` is the gate the core's send goes through:
  `Unreachable`, `DoesNotLoad`, `Untrusted`, `NeedsReview` in that order. `check.rs` counts and
  fails them (`CheckReport::snippets`). Schema: `team-snippet.schema.json`.
  `tests/team_snippets.rs` tries the ways round it (an untrusted, unreachable or forged-trust
  folder, a changed line, swapped names, a change after the review was shown, keys, a button,
  a tab, a program, agent access), and `tests/check.rs`'s `snippets` fixture the check.
- `[session] login_commands` (SSH-73, TERM-11): `Field::SessionLoginCommands`, inherited as a
  whole list, SSH only, variables replaced (`texts_mut`), each line checked in resolution.
  `tests/login_commands.rs`.
- `tools.rs` (SSH-127, ADR-018): `ssh/tools.toml` in the personal folder only (`load_tools`,
  `deny_unknown_fields`, names and placeholders checked, `{password}` and the like refused),
  and `built_in()`: `rdp`, `vnc` and `browser` for each system. A person's tool of the same
  name wins. A server's `[[tools]]` (`ToolUse`: a name, a port and `open`) is checked in
  `check_server::tool_uses`; a server that opens in a tool needs no `user`. Its definitions
  are looked up in `resolve_with`, never from a team folder's files. `Field::Tools` is a
  list, replaced whole. A tool's `time_limit` (seconds, 1 to 3600, 60 by default) is for
  running before connecting. SSH-128 adds a web page's `scheme` (`http`/`https`) and `path`
  (`web_path_problem`: `/` first, a web address's characters only, so nothing a program could
  misread reaches its argument; `tests/tools.rs` tries a space, a quote, a backslash, a new
  line and an option), `default_port` (443 over `https` for a tool whose own port is 80), and
  `read_own_tools` / `save_own_tools` for Settings' Tools: one check (`own_tools_problem`) for
  loading and saving, `toml_edit` keeping comments, a file that does not load never overwritten.
- `before_connect.rs` (SSH-129): a server's `before_connect` (`Field::BeforeConnect`, a single
  value; `""` is none) is checked in `config::before_connect`, and its definition is looked up
  in `resolve_with` among the person's own tools only (`!built_in`). `ssh/before-connect.toml`
  keeps the person's yes to a team folder (`before_connect_allowed`, `allow_before_connect`);
  a file that does not load allows none and is never written over.
- `mcp_clients.rs` (SSH-300): SpelaionSSH's server set up in AI clients, whose files are other
  programs' and may hold tokens. A security barrier. `ClientHomes::of_the_person` finds each
  file (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `XDG_CONFIG_HOME`, and the packaged Claude Desktop of
  Windows under `%LOCALAPPDATA%\Packages\Claude_*`); `SPELAION_MCP_CLIENTS_HOME` puts them all
  in one folder, and **every script that starts the app sets it, so the person's own files are
  never read by a test**. JSON is edited in place with a scanner of our own that only finds
  where a member starts and ends, TOML with `toml_edit`'s spans; the result is then parsed and
  must equal the old tree plus our entry, or nothing is offered. The lines shown are the file's
  with every value but our `command`, `args` and `type`, and every comment, as `…`. The write
  checks the fingerprint, looks at the file again right before the rename (`atomic.rs`), and
  keeps `<file>.spelaionssh-backup-<time>`. An error names the file, a line and a column, never
  the parser's words, which quote the file. `lasting_program`: an AppImage's own file, none for a
  macOS app run from its random folder or from the disk image it was downloaded in (a volume
  called as the app; SSH-438). `tests/mcp_clients.rs`, over
  `tests/fixtures/mcp_clients/`.
- `agents.rs` (SSH-60): `ssh/agents.toml` in the personal folder, `deny_unknown_fields`;
  a folder written in it is made canonical (`team_folder_root`) when it can be, so it matches
  the root the app names a team folder by. A file that does not load turns access off for
  every server and is a problem. `Config::agent_access` (off for a server that is not
  there), `Config::agent_connections`, and `resolve_with` sets `ResolvedConnection::
  agent_access`. Nothing in a team folder is read for it. Its top-level `propose_connections`
  (ADR-035, SSH-275) is `Config::agents_may_propose` (off when the file does not load) and is
  written by `set_propose_connections`, which keeps the rest as written; `check` refuses it in
  a team folder's `agents.toml` at its line (`proposing_line`). `interactive_shells` (SSH-216,
  ADR-028) is the fourth field of `AgentAccess` (`#[serde(default)]`): `target_of` refuses it
  beside `containers` or a `cluster` (the file then gives nothing to anyone), and
  the writers never write it for an `AgentTarget::Containers` or `Cluster`. A
  proposal refuses it by name, like the other capabilities. `approve_in_app` (SSH-217,
  ADR-034) is the fifth field, and not a capability: `AgentAccess::any()` leaves it out (alone
  it gives nothing, and an entry is written when `any() || approve_in_app`), `target_of`
  refuses it beside `containers` or a `cluster` and the writer never writes it there, as
  `interactive_shells`. `access()` ORs it across a server's entries. What holds for every agent
  (SSH-318, ADR-039) is four more top-level fields, `Config::agent_rules` (`AgentRules`, the
  defaults when the file does not load, which gives nothing to anyone anyway). `wait_in_range`
  refuses an `approval_wait_seconds` outside `APPROVAL_WAIT_SECONDS` as the file is read, so the
  problem has its line. `set_agent_rule` writes one in place, keeping its comment, and writes
  `false` rather than taking the field out. The person's boxes are written one by one with
  `change_agent_access` (SSH-368), which reads the file and writes it under `changing_access`.
  Nothing writes a whole entry from outside: one undid what its caller had not read yet.
- `proposals.rs` (SSH-275, ADR-035): what an agent may propose, and the person's review.
  `check_proposal` checks each JSON item alone (`check_proposed`) against the allowlist
  (`PROPOSABLE_FIELDS`, every other field refused by name with a `ProposalRule`), the bounds,
  host, user, key-variable, profile, type and folder-path rules, and refuses a duplicate of
  an earlier item; nothing of the person's configuration is read there.
  `ProposedConnection::server_file` writes `$` as `$$` in every text that reads variables;
  `to_item` is what the store keeps, checked again whenever it is read back.
  `Config::review_proposal(destination, items, environment)` chooses free ids under the
  destination (`free_id`), puts the servers into a copy of the configuration
  (`with_personal_servers`) and flags each: inherited values that send or run something (with
  their folder file), duplicates of the person's connections, unknown profile, type or
  variable, no type. `ProposalReview::import` gives `save_import` the ticked ones. Its tests,
  `tests/proposals.rs`, try to get around each rule.
- `transfer.rs` (SSH-74): `Config::personal_items` (the chosen personal servers' texts, the
  personal folder files above them, the personal profiles they name), `check_item` (a text
  checked as its file would load, at its place) and `write_item` (atomic). Paths go through
  the id rules, so a name in a file cannot climb out of `servers/` or `tunnels/`.
  `used_item` gives an imported server with the folder files above it applied by the same
  `inherit` a file on disk gets: the texts the import writes, and for every other directory
  the file on disk. It says whether a value names `${env:…}` and whether the password
  reference comes from a folder file kept here. Any new inherited field that can carry a
  secret, a program or the machine's environment must be looked at there and in the core's
  `plan`.
- `left.rs` (SSH-319, ADR-040): nothing new starts with what an earlier server left at its path.
  `clearing` is the one place: it removes the password and the `agents.toml` entries (a server's
  and its containers', or a cluster's) of the paths given, writes, and gives everything back if the
  write fails, all under `changing_access`. `create` is it for one file, and refuses a path that is
  taken. Everything that puts a server or a cluster where there was none goes through it:
  `create_server`, `create_cluster`, `save_import`, `create_server_item`, `duplicate_folder`,
  `trust_folder`, `accept_review`, `accept_items`. A new way must too, with its test in
  `tests/left_at_a_path.rs`; anything else that names a server by its path and must not survive it
  is cleared there. Passwords are asked of `SavedPasswords`, which the core implements over the
  keychain (tests: `tests/support/passwords.rs`). In a team folder "new" means with no trust
  snapshot, so a server that comes back as it was keeps its access. `access_left` lists the paths
  with access and no file, looked for on disk; a team folder that is closed or out of reach is
  `Unavailable`, never one with no servers. `remove_left_access` looks again under the lock.
- `saved_secrets.rs` (SSH-446): what a change of the files does to the passwords saved by place, for
  the core to do over the keychain. `password_changes` compares two states of a profile, and
  `Config::own_password_after` a server as it is and as it would be, with its folders' defaults. The
  same server is the same host, port (22 with none) and user, as written, and a proxy's kind too. A
  new field that decides whom a password is sent to goes there (`SentTo`). Changing a folder's
  defaults or a variable's value does not pass through it yet.
- Writing in any layer (SSH-88): `Config::save_server` (an existing server's; a new one is
  `create_server`'s), and `delete_server` and `move_server`
  (in `folders.rs`), take a `ConnectionKey`. In a team folder they need it open, not read-only
  (`open_folders::is_read_only`, read from disk), reachable and trusted (the trust file on
  disk), and the server as trusted (`unchanged`: a changed or never-reviewed server is
  `LayerError::NeedsReview`); then they record that server's snapshot only (or remove it). A
  move is never over another server: in a layer the file is renamed and keeps the snapshot that was
  trusted; across layers its bytes are copied and the source deleted, into a team folder only a
  file that loads. `new_id_in` picks a free id per layer.
- `folders.rs` (SSH-304, CONN-6): a folder of the tree (`TreeFolder`) made, given defaults,
  renamed, moved, duplicated and deleted in any layer, with the layer rules of the point above:
  a team folder open, writable and trusted, and everything the app reads in the folder as it was
  trusted, then only that folder's snapshots recorded, from the bytes read before the change.
  A name goes through the id rules (`IdProblem`, `Hidden` for a leading dot), and links are
  looked for on disk, above the folder and inside it, right before the change: one inside
  refuses a rename, a move and a copy. Within a layer a folder moves with one `rename`, so what
  the app does not read goes with it; a copy, a deletion and a move across layers touch only the
  files the app reads, and leave the rest. What names a server by its path is the clusters
  (rewritten in the same layer; else the change is refused, naming them) and `agents.toml`.
  Agent access is kept only when `inherit` gives the server the same settings in its new place,
  never across layers and never for a copy. A new file that names a server by its id must be
  added there, and to `tests/folders.rs`, which tries to get around each rule.
- One server moved or deleted (SSH-314) is in `folders.rs` too, by the same rules and the same
  code: `Servers` is what a change is about (`In` a folder, or `One`), and `carry` does every move
  inside a layer. Access goes out of `agents.toml` first; what fails afterwards is undone (`Undo`),
  and access is given back only when the server's file is where it was (`put_back`). There is no
  other way to move or delete a server: do not add one that skips this. Whoever writes
  `agents.toml` holds `changing_access` from its first read to its last write: a move writes back
  the text it read, and without the lock it brings back what another change took out.
- Unreachable team folders (SSH-88): an open folder whose `.spelaion/` is not a directory is
  `FolderTrust::Unreachable`; its servers are `Listing::Unreachable` from the trust file's
  snapshots (host as last trusted), and resolving one is `ResolveError::Unreachable`, before
  the trust gate. `ssh/team-folders.toml` gains `read_only` per folder
  (`set_team_folder_read_only`), SpelaionSSH's own file.
- `server_figures.rs` (ADR-041): `ssh/server-figures.toml` in the personal folder,
  `deny_unknown_fields`, whose CPU, memory and disk are shown. `Config::shows_server_figures`
  gives the nearest entry's word (`nearest`), off for a quick connection and while the file does
  not load (a problem, `Config::server_figures_problem`). `set_server_figures` keeps the rest as
  written and writes no entry that says what the folders above already say. A server's file or
  `_folder.toml` that names it is refused as an unknown field. `follow` is how an entry goes with
  what it is about, after the servers' files changed and refusing nothing: `folders.rs`
  (`figures_follow`) for a move, a rename or a deletion, to another layer too, and `left.rs`'s
  `clearing` for the `server` entry left where a new one goes (ADR-040), a folder's staying.
  `tests/server_figures.rs`, `tests/server_figures_follow.rs`.
- `open_folders.rs` (SSH-84): `ssh/team-folders.toml`, the open team folders by canonical
  root (`team_folder_root`: a directory with a `.spelaion` directory, Windows' `\\?\` drive
  prefix dropped). `load` makes each canonical again every time the list is read, since a folder's
  letters can change case, or a link can take its place, while it is open: `FolderRoot` is what
  names trust and keychain entries, and SpelaionDB uses the path of the moment (ADR-042). A folder
  whose path changed is untrusted until the person accepts it again. Opening trusts nothing, closing keeps the trust, a broken file opens none
  and is not written over. `files_fingerprint` hashes names, sizes and times of every file
  the configuration reads (the personal ones and each open folder's `.spelaion/`), never their
  text: the app compares it every two seconds to notice a pull or a share's change.
  `UnreadFiles` (SSH-374) keeps the files a read could not open: another program holding one (an
  antivirus, one that synchronises folders) changes neither its size nor its time, so the
  fingerprint does not notice when it lets go. One that is not valid or not text is not waited for.

- `weakens_connection(&FieldChange)` (SSH-158): a change of a server's or folder file's key
  that `Field::named` reads as a field whose `weakens_connection()` is true, turned on
  (`after` is `true` and `before` was not). The review's mark and `check`'s warning come from
  `Field`, never from a list of names.
- `log.rs` (SSH-50): `[session_log]` of the settings (`SessionLogSettings`, checked by
  `Settings::invalid`: an absolute folder or none, a name pattern with no folder and only its
  placeholders) and `SessionLog`, what `resolve` gives when a connection's log is on.
  `SessionLog::file` makes the server's name and host safe (separators, the characters Windows
  refuses, control characters, device names, `.` and `..`) so the file is always directly in
  the folder; its unit tests try to get out. `[session] log` is `Field::SessionLog`,
  inherited and SSH only like the rest of `[session]`.
- `check.rs`: `check_team_folder(root)` for `spelaionssh check` (SSH-87). It walks the team
  folder with the same readers as `Config` (`find_servers`, `find_profiles`, `load_types`,
  `inherit`), never `Config::load`, which reads the personal folder. Each server is checked by
  `config::check_server`, the body of `resolve_server` that keeps each reason's `Field`, with a
  stand-in for each variable; a profile is checked through `route_of` only when a server names
  it (one that serves SpelaionDB alone is not an error). A finding points at the key's line
  with `toml_edit::Document` spans, in the file the value came from.

- `import.rs` (CONN-7): what every import gives, `ConnectionImport { servers, profiles,
  notes }`, `profile_name` (an equal profile is shared, a different one with the same name
  gets a number) and `save_import(personal, import, passwords)`, which writes profiles first, then servers, keeping any
  file already there, and skips a server whose profile failed (`ImportWriteError`). Each
  note's `reason` is a `NoteReason` (SSH-248), with its parts (`PathProblem`, `JumpProblem`,
  `ProxyProblem`, `ForwardProblem`, `PuttySetting`, `OpensshBlock`): the source's words as
  it wrote them, never a sentence; its `Display` is the command line's English, which the
  tests read. A new note is a new variant, worded by the window in both languages. A source's
  text written to a field with variables (`texts_mut` of `config.rs` and `profiles.rs`) goes
  through `literal` (`$` → `$$`), a server's name through `literal_name` (escaped only when it
  would read otherwise: the tree shows it as written), and any other field, a `[session.env]`
  key or a certificate, as it is. `profile_name` leaves no `$` in a profile's name, which a
  `tunnel` repeats.
- `import_openssh.rs` (SSH-69, CONN-7): `import_openssh(text, folder)` parses an OpenSSH
  `config` into blocks (global, `Host` patterns, `Match`) with `ssh`'s first-value rule per
  host (`effective`) without touching the disk. `hops_of` turns a `ProxyJump` into
  `ProfileHop`s, recursively through each jump's own options, with a circle refused. Tested
  over `tests/fixtures/openssh/config`.
- `import_putty.rs` (SSH-70, CONN-7): `putty_sessions_from_reg` reads a registry export
  (UTF-16 with its BOM or UTF-8, `REGEDIT4` or version 5) and `putty_sessions_from_dir` the
  Unix folder, both into `PuttySession`s with PuTTY's name escaping undone; `import_putty`
  maps them. The live registry is never read: no crate that calls the system's registry API
  (the proposed rule of ADR-030/032 on crates whose work is unsafe calls). A proxy that is a
  program (Telnet, a local command, exec, subsystem) refuses the session. `way_of` follows an
  SSH jump through the saved session it names, whole, as PuTTY's `sshproxy.c` does (any other
  host, through the proxy of `Default Settings`), so one profile has the outermost proxy and
  every hop; a problem on the way refuses the session (`NoteReason::JumpSession` names whose
  proxy it is), and so do a saved session on it that is not an SSH one
  (`ProxyProblem::SessionNotSsh`; a host that is no session is always SSH, whatever
  `Default Settings` says), a circle and more than `MAX_JUMPS`. A stored
  `ProxyPassword` becomes `PasswordRef "keychain"` and a note, or only a note for SOCKS4, which
  has none. `ProxyDNS` (0 No, 1 Auto, 2 Yes; Auto is No for SOCKS4) has no field in a profile,
  whose proxy always gets the name: `PuttySetting::ProxyDns` says when PuTTY resolved it here.
  Tested over `tests/fixtures/putty/sessions.reg`, made up.
- `import_winsshterm.rs` (SSH-70, CONN-7): `import_winsshterm(text, folder)` reads
  `connections.xml` with `roxmltree` (no unsafe; a DTD is refused), its `Container`s as
  folders. `KNOWN` lists the attributes read; any other is named in the report, never its
  value. The encrypted `Password` is never decoded. Tested over
  `tests/fixtures/winsshterm/connections.xml`, made up from the format's public description:
  never the owner's real file.

- `clusters.rs` (SSH-102, CONT-11): `clusters/<id>.toml` in every layer (`ClusterFile`,
  `deny_unknown_fields`; `parse_cluster` refuses a `kubectl` or a `kubeconfig` saying why),
  walked with `find_servers` (a `_folder.toml` there is a problem). `Config::clusters`,
  `cluster`, `resolve_cluster(_with)`: the trust gate (`cluster_review`: the entry's snapshot
  and the types' safeguards), then the variables of `texts_mut` (context, namespace, label
  values, workload name; never `server`, `env` or a label key) through the same `Replacer`,
  then `check_cluster`, which mirrors the core's name checks (`kube.rs`) and keeps each reason's
  field for `check`. `server` is a server of the entry's own layer. Snapshots are in
  `TrustedFolder::clusters`; `ReviewItem::Cluster` in the folder review and `accept_items`;
  `check_team_folder` checks each entry with a stand-in per variable (`CheckReport::clusters`).
  `Config::save_cluster(key, file)` (SSH-199; `create_cluster` for a new one) writes one as `save_server` does: the same gates
  in a team folder (open, writable, trusted, the entry `cluster_unchanged`), then that entry's
  snapshot only; `save::save_cluster` keeps the file's comments and writes `selector` and
  `workload` inline. `new_cluster_id_in` picks a free id under the layer's `clusters/`.
  `tests/saving_clusters.rs` tries each refusal.

- **Local shells** (SSH-108, WORK-8): `Protocol::Local`, a server file with no `host` and its
  own `program` and `args` (a folder cannot give them). `parse_server` requires `host` unless the
  file itself says `protocol = "local"`; the schema says the same with an `if`/`else`.
  `Config::resolve_with` returns `ResolveError::LocalShell` as soon as the inherited protocol is
  local, so every gate built on `resolve` (sessions, files, forwards, agents) refuses it;
  `agent_servers`/`agent_connections` filter it out. `resolve_local` refuses a team key first
  (`LOCAL_IN_TEAM_FOLDER`, also `check_server`'s answer for a team file), then
  `local_shell_problems` refuses every server-only field. `Settings::local_shell` is
  `[local_shell]`; `QuickTarget::protocol` is a `RemoteProtocol`, so the quick connection never
  names a local shell. `tests/local_shell.rs`.

Still to come: SSH-60 (`ssh/agents.toml`).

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
  the one open folder that has it; several is a refusal. A profile with `ssm`, `kubernetes` or
  `before` is refused for a server, never used in part.
- **Trust is pinned to content** and is SpelaionSSH's own (`ssh/trusted-folders.toml`). A
  server is resolved only when it, every `_folder.toml` above it, its network profile and the
  environment types are as trusted. Before that: no variable replaced, no secret reference
  given out, no command named. What the app's own editor saves records its own snapshot.
- **A repository's file never chooses a program**, and has no field for agent access: that is
  only the person's `ssh/agents.toml`.
- **Keychain entry names carry the team folder's canonical path**, which no file can choose:
  two repositories never share an entry. A network profile's entries have SpelaionDB's names,
  so a bastion's password is typed once for both products; those names are `spelaion-files`',
  never written here.
- **What asks first is a guarded environment type** (`Environment::guarded`): one whose type
  in `connection-types.toml` has `confirm_execution` or `confirm_data_changes`. Never the
  tone.
- A relative path in a team folder hangs from the repository's root; `~/` is the home. A
  private key inside a team folder is refused.

## What stays ours of the shared files
- **How an item's snapshot is taken** (`snapshot_of` in `trust.rs`), so that it says the same as it
  always has, free tables (a session's `env`, a cluster's `selector`) included: another text would
  ask for the review of folders already trusted. A `password` that is not a reference is not copied.
  A new free table gets its line in `tests/shared_files.rs`.
- `tests/fixtures/trusted_by_0_11` is a personal and a team folder with the trust file 0.11.1 wrote.
  Never write that file again with a newer version: it is what proves that an update asks nothing.
- The file of trust, the types' own snapshot, how the layers add up, the names only SpelaionSSH gave
  entries (`old_entries.rs`), and that a team's file never names a program.

## Reading SpelaionDB
What is not in `spelaion-files` yet is read in its code, not in a description of it:
`gh api repos/spelaion-dev/spelaiondb/contents/<path>` (`crates/spelaion-config/src`). ADR-017 was
written against commit `ae18589`; if a format has changed since, that is an ADR here.

## Learned building it
- **A TOML error's display quotes the file's line**, and that line may be a password written
  by mistake (`password = "…"`, or a misspelt `pasword = "…"`). Build a problem from the
  error's `message()` and `span()` only (`FileProblem::from_toml`), never its `Display`.
  `PasswordRef` reads through `toml::Value` so that every refusal of it is fixed text.
- **A problem's reason is typed for the window to word it** (SSH-153): build one with
  `FileProblem::unreadable`, `folder_unreadable`, `name_not_text` or `.because(ProblemReason::…)`;
  `from_toml` types serde's "unknown field `x`" and "missing field `x`" and keeps the rest as the
  reader's words. `new` alone gives `Other`, the English as written: what is not typed yet
  (the validations of profiles, types and settings).
- `toml` needs its `preserve_order` feature for a map to keep the file's order
  (`[session] env`); without it the variables come back sorted.
- `toml::to_string` writes a nested struct as a `[table]`: a new file's deeper tables are made
  inline (`password = { secret = "…" }`) and their keys re-spaced (`KeyMut::fmt`).

## Tests
Round trips that change only the edited lines; each inherited field at each level; each
refusal of `resolve`, in order; a pull that changes `host` giving out nothing until accepted;
two repositories with the same secret name kept apart; fixtures of real SpelaionDB files that
must still load in both. `check` has a fixture per error and per warning.
