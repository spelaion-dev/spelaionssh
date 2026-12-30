# Contracts between crates

What each crate gives the others, what it may ask of them, and the rules at each boundary.
Several agents build these crates at the same time; this is what lets their work fit.

- Where a contract is already code, the code is the contract and this document only points to
  it: the public types of `spelaionssh-config` and `spelaionssh-core`, and of the transport,
  which is another repository's (below), with tests for the rules that can be tested.
- Where it is not code yet, it is written here as the signatures to deliver, marked **to
  arrive** with the work item that brings them. An item may change a name or a parameter it
  finds wrong; it changes this document in the same pull request.
- The reasons are in `adr/`; how the pieces fit is in `architecture.md`.

## Who depends on whom

```
 apps/desktop ──────────────┐            apps/cli
      │                     │            │      │
      │                     ▼            ▼      │
      │              spelaionssh-core ◄─ spelaionssh-mcp
      │               │      │     │            │
      ▼               ▼      ▼     ▼            │
 spelaionssh-config ◄─┘  spelaion-transport     │
      ▲                  spelaionssh-store ◄────┘
      └─────────────────────────────────────────┘

 outside this repository, by version tag:  spelaion-transport ─► spelaion-secret
                                           spelaion-files ─────► spelaion-secret
 spelaionssh-config and spelaionssh-core depend on spelaion-files; the core alone with `secrets`
```

`spelaion-transport` and `spelaion-files`, and `spelaion-secret` under both, are the code the three
Spelaion products share, in [`spelaion-common`](https://github.com/spelaion-dev/spelaion-common)
(ADR-043). Their version is a tag, written once: `[workspace.dependencies]` of the root
`Cargo.toml`. CI's `deny` job checks that the commit in `Cargo.lock` is that tag's.

| Crate | Depends on | Never |
|---|---|---|
| `spelaionssh-config` | `spelaion-files`, without its feature `secrets` | the network; a secret's value |
| `spelaion-transport` (`spelaion-common`) | `spelaion-secret`, beside it there | the configuration, Tauri, any product |
| `spelaion-files` (`spelaion-common`) | `spelaion-secret`, beside it there | the network, Tauri, any product; without `secrets`, the keychain and running a program |
| `spelaionssh-store` | nothing of ours | secrets, session output |
| `spelaionssh-core` | config, transport, store, `spelaion-files` with `secrets` | Tauri, an adapter |
| `spelaionssh-mcp` | core, config, store | the transport directly |
| `apps/desktop` | core, config; mcp, for its executable started as `<app> mcp` alone | the transport or the store directly |
| `apps/cli` | mcp, config | the core for `check` |
| `apps/cli` | mcp, config, core | the core for `check` |
| `spelaionssh-testing` (`testing/support`) | nothing | being a normal dependency: it is only a dev-dependency |

- A type two crates share lives in the lower one. The configuration and the transport do not
  know each other, so each has its own `AuthMethod` and `ProxyKind`, and the core's `route`
  module is the one place where one becomes the other, with exhaustive matches.
- An adapter gets the transport's prompt types through the core's re-exports
  (`spelaionssh_core::Interaction` and the rest), never by depending on the transport. The key
  files' functions come the same way (`spelaionssh_core::{generate_key, change_passphrase,
  save_as_openssh, public_line, KeyFileError}`, SSH-164).
- Tests that need a real server read its address through `spelaionssh-testing`, which skips
  them loudly when the variable is not set (`testing/docker/README.md`).
- A test of the store, the core, the MCP server or the CLI makes its folder with
  `spelaionssh_testing::folder()`, not with `tempfile`, which says nothing when it cannot remove
  one. On Windows it often could not: the state file is closed by a thread of its own, a little
  after the last `Store` goes, and by then `tempfile` had given up (SSH-418).
- `spelaionssh check` uses only `spelaionssh-config`, which cannot read a secret: that is why
  it can run anywhere. What reads one (the keychain, a password's program) is behind the feature
  `secrets` of `spelaion-files`, which only the core turns on. A build of the whole workspace
  turns it on for every crate, so CI also builds `spelaionssh-config` by itself.

## Configuration → core

In code: `spelaionssh_config::{ConnectionKey, ConnectionId, FolderRoot, ResolvedConnection,
ResolvedEndpoint, ResolvedRoute, ResolvedHop, ResolvedProxy, SecretRef, Environment, Tone,
TerminalOptions, SessionOptions, NetworkOptions, PortKnock, Knock, KnockProtocol, AgentAccess,
ResolveError, FieldChange, ClusterKey, ResolvedCluster, ClusterPods, ClusterError,
ResolvedLocal, LocalShellSettings, RemoteProtocol}`.
The files they are resolved from are in `configuration.md` (ADR-017).

To arrive, with the first items of the configuration (SSH-13, SSH-39, SSH-82):

```rust
impl Config {
    /// The personal folder and the open team folders. A broken file is a problem to show,
    /// not a failure to load the rest.
    pub fn load(personal: &Path, folders: &[FolderRoot]) -> Config;
    /// Everything the tree shows, trusted or not. No variable replaced, no secret named.
    pub fn list(&self) -> Vec<ConnectionSummary>;
    pub fn resolve(&self, key: &ConnectionKey) -> Result<ResolvedConnection, ResolveError>;
}
```

Rules:

- **`resolve` refuses in this order**, and resolves nothing of the item before refusing: it
  exists; its folder is trusted; it is as it was when trusted; every per-person variable it
  and its route use has a value (all the missing ones are returned together); it is valid.
- **No secret's value, ever.** A password is a `SecretRef`. For the keychain the
  configuration computes the entry's full name, which carries the team folder's path, and
  the core only reads it.
- **`ResolvedConnection` is complete**: inheritance applied, variables replaced, the route
  written in full (ADR-006). The core asks the configuration nothing else to open it. Its
  `forwards` (SSH-68) are the server's `[[forwards]]`, checked; the app starts them with
  `Core::open_forward`, and the core itself starts those with `with_session` when a session of
  the server connects, and stops them when its last session closes (SSH-174).
- For SSH the server is the `ResolvedEndpoint`, not a hop of `ResolvedRoute`: the route is
  only how to get near it.
- **What asks first is `ResolvedConnection::guarded`**, never the tone: the core and the
  window ask it before a session joins an input group, before a paste of several lines and
  before agents get access (ADR-017).
- **Agent access comes from the person's own file**, never from a server's: the
  configuration reads `ssh/agents.toml` and nothing in a team folder can change the answer.
  What the person turns on or off is written only by
  `spelaionssh_config::change_agent_access(personal, target, AgentChange, allowed)`: one switch,
  applied to what the file says at that moment, under the lock that every writer of the file
  holds, with `allowed` asked in between (SSH-368). It keeps every other entry and comment,
  removes the entry of a server that gets nothing, and refuses a file that does not load
  (`AgentsWriteError::Broken`) instead of overwriting it. There is no function that writes a whole
  entry: a page would send it as it last read it.
  `Config::agent_servers` lists every server with its access and whether it is guarded (one
  whose type cannot be told counts as guarded); `Config::agents_problem` says why the file
  does not load.
- **Nothing new starts with what was left at its path** (ADR-040). Whatever puts a server or a
  cluster where there was none first removes the agent access given at that path and the password
  saved for it, and answers what it removed (`Cleared`). An adapter asks the core:
  `Core::{create_server, create_cluster, import_connections, import_personal, accept_proposal,
  duplicate_folder, trust_folder, accept_items}`, or `spelaionssh_core::import_connections` with no
  `Core`. `Config::save_server` and `save_cluster` only edit: they refuse a path with no file
  (`LayerError::NotThere`). If the access cannot be removed, nothing is written; if the keychain
  does not answer, it is written and `LeftPassword::MayRemain` says so. The configuration asks for
  passwords to be removed through `SavedPasswords`, and never sees one.
  `Core::access_left` lists the access given where there is no server (`LeftPlace::NoServer`), or
  in a team folder that cannot be read now (`Unavailable`); only `Core::remove_left_access` removes
  it, exactly as the person was shown it.
- **Saving a server or a network profile sees to its saved passwords** (SEC-1): none stays for
  another server. An entry `keychain` names a place, and a change of the files can put another
  server there: another host, port or user, or another kind of proxy. An adapter asks
  `Core::{save_server, save_profile, delete_profile}`, never `Config` nor `save_personal_profile`.
  What is at a place that gets another server is removed before the file is written, or nothing is
  written (`ServerSaveError::PasswordLeft`, `ProfileChangeError::PasswordLeft`); the password of a
  hop that only changes its place goes with it, or `ProfileSaved::passwords_lost` says that it is
  asked again. When a file that says who the server is does not load, nothing is written
  (`ServerSaveError::Unknown`). What nothing reads any more is removed last, and what may remain is
  answered. A password typed meanwhile is remembered only if the files still have its server there.
  A profile that an encrypted file replaces follows it too, in ADR-023's order (its passwords, then
  its file), and an imported one: where the keychain does not remove what an earlier one left, it
  is written to ask (`ImportWritten::passwords_left`). It does not cover what changes the files
  outside these calls (by hand, another program, a pull), nor a folder's defaults or a variable.
- **A team's `known_hosts` comes as the person trusted it**: `ResolvedConnection::
  team_known_hosts` holds each trusted folder's file as text, every entry not trusted left
  out (ADR-014, SSH-86). The core hands it to the transport as it is, and nothing reads a
  team's file from disk after the configuration did.
- **The session log is the person's** (TERM-8, SSH-50): `ResolvedConnection::log` is
  `Some` when the server's or a folder's `[session] log` says `true`, or says nothing and the
  settings' `every_session` is on (`Config::with_session_log`). Its directory and file name
  pattern are always the settings'; `SessionLog::file` makes the server's name and host safe,
  so the file is always directly in that directory. The core writes the server's output
  there, never what is typed; a file it cannot write is `CoreEvent::SessionLogFailed`, and
  the session goes on.
- **Shared files keep SpelaionDB's format.** The configuration never writes a field of its
  own to a network profile, `user.toml`, `known_hosts` or the environment types, and keeps
  what it does not read when it edits one.
- **Imports write only new personal files** (SSH-69, SSH-70): `import_openssh(text, folder)`,
  `import_putty(sessions, folder)` (the sessions read by `putty_sessions_from_reg` or
  `putty_sessions_from_dir`) and `import_winsshterm(text, folder)` return a
  `ConnectionImport { servers, profiles, notes }` and write nothing; `save_import` writes into
  the personal folder and never replaces a file already there. Everything of the source it
  does not import is an `ImportNote`, whose `reason` is a `NoteReason` with the source's
  words as written (SSH-248), and no note, error or file holds a stored password. A file
  `save_import` did not write says why in an `ImportWriteError`. The
  registry is never read: on Windows PuTTY's sessions come from a `.reg` export. A file that is
  not the source's is a `PuttySessionsError` (a line's `RegistryExportProblem`) or a
  `WinSshTermError`, whose `Display` is the command line's English.
- **A local shell is not a server** (SSH-108, WORK-8): a file whose protocol is `local` (its
  own, or a folder's) is refused by `resolve` with `ResolveError::LocalShell`, so nothing that
  goes through `resolve` (a session over SSH or Telnet, files, forwards, an agent's call)
  reaches it; `agent_servers` and `agent_connections` leave it out and `agent_access` gives it
  nothing. `Config::resolve_local(key)` gives a `ResolvedLocal { key, name, program, args,
  environment, terminal }` only for a personal file, refusing a team folder's, trusted or not,
  before reading it; `Config::resolve_default_shell()` gives the one `[local_shell]` names
  (`Config::with_local_shell`), `program: None` for the system's own. A quick connection's
  protocol is a `RemoteProtocol` (SSH or Telnet): what is typed is never a local shell.
- `ResolveError` is never a failure of the program. Each variant is something the person
  does first; the window turns `NeedsReview` and `MissingVariables` into their dialogs
  (ADR-014) and then asks again.
- **AI clients** (SSH-300) are other programs' files, apart from `Config`: `client_state`,
  `client_change` and `set_up_client(client, homes, command, fingerprint)` for an `AiClient`
  (Claude Code, Claude Desktop, Codex). A change is a `ClientChange` whose lines hide every value
  but our entry's own, and only the change whose `fingerprint` was shown is written
  (`ClientFileError::Changed` otherwise), atomically and with a copy kept. No error carries text
  of a file. `lasting_program` gives the path a client can start, or none. Only the window calls
  them: no tool of an agent does, and they give no access to any server.
- **Clusters** (SSH-102, CONT-11, ADR-015): `Config::clusters()` lists every cluster entry
  (`ClusterSummary`, keyed by `ClusterKey { folder, id }`) as written, trusted or not;
  `Config::resolve_cluster(key)` gives a `ResolvedCluster { key, name, context, namespace,
  pods: All | Selector(labels) | Workload { kind, name }, environment, server }` or a
  `ClusterError`, refusing in `resolve`'s order (it exists; its folder is reachable and
  trusted; it and the environment types are as trusted; every variable has a value; it is
  valid). Every name is checked after its variables are replaced. A cluster file has no field
  for a program, a kubeconfig or a credential, so none can come from one; `server` is a
  `ConnectionKey` of the entry's own folder, resolved by `resolve` when it is used. A team
  folder's review has a `ReviewItem::Cluster(id)` per entry that changed, is new or is gone.
  `Config::save_cluster(key, file)` edits one in its layer under `save_server`'s gates
  (`create_cluster` writes a new one) and records that entry's snapshot only (SSH-199); `new_cluster_id_in` picks a free id.
- **Team snippets** (ADR-031): `Config::team_snippets()` gives the `TeamSnippet { key:
  TeamSnippetKey { folder, id }, name, description, line, file }`s that may be offered (their
  folder open, reachable and trusted; each as it was trusted) and a `FileProblem` per snippet
  file of an open folder that does not load. `Config::team_snippet(key)` gives one or a
  `TeamSnippetError` (`NotFound`, `Unreachable`, `Untrusted`, `NeedsReview { key, changes }`,
  `DoesNotLoad`). A team snippet file (`TeamSnippetFile`: `schema_version`, `name`,
  `description`, `line`) has no keys, no button and no other field; its line has no control
  character, a tab included. Trust pins every field but the description; a folder's review has
  a `ReviewItem::Snippet(id)` per snippet that changed, is new or is gone. `check_team_folder`
  counts them (`CheckReport::snippets`) and fails each one that does not load.

## Shared files → configuration and core

`spelaion-files` (ADR-043) has the formats SpelaionDB and SpelaionAPI read too: network profiles,
`connection-types.toml`, the `[vars]` of `user.toml`, the text of a secret reference and the names
of the keychain entries both products read, how two snapshots of an item are compared, the
entries of a `known_hosts`, atomic writes, and a file's problem (`FileProblem`). With `secrets`, the
system keychain and the programs that give a password. Its guide is
[`docs/files.md`](https://github.com/spelaion-dev/spelaion-common/blob/v0.4.0/docs/files.md).

An adapter never depends on it: it takes those types from `spelaionssh_config`, and the keychain's
from `spelaionssh_core::secrets`. What it does not decide, and stays here: how the layers add up,
the file of trust, which items it has and how a snapshot is taken, the names only SpelaionSSH gave
entries, which layer may name a program, and what a person reads when something fails
(`docs/agent-map/configuration.md`).

## Transport → core

In code: `spelaion_transport::{RouteSpec, HopSpec, ProxySpec, ProxyKind, AuthMethod,
ConnectOptions, Target, Interaction, NonInteractive, HostInfo, SecretRequest,
KeyPassphraseAnswer, AnotherConnection, Secret, RouteStage, ConnectionState, TransportError,
ProxyFailure, KnownHosts, connect, Connection, SessionChannel, ChannelEvent, ByteStream,
ProgramEnd, KnockSequence, Knock, KnockProtocol, knock, Algorithms, connect_logged, LogEvent,
Via, HostKeyVerdict, AuthOutcome, ChannelKind}`.
The code is `spelaion-common`'s, and how it works inside is in its
[`docs/transport.md`](https://github.com/spelaion-dev/spelaion-common/blob/v0.4.0/docs/transport.md).
What follows is what the core asks of it: a version that does not keep it is not taken.

`Secret` is `spelaion-secret`'s, under the transport's name. Port knocking (`RouteSpec::knock`
and the rest, SSH-121): `Route::connect` knocks at the first hop before connecting to it, and
refuses a route that starts with a proxy or with a command; a plain stream with no hops (Telnet, `open_stream`) calls `knock` itself.
`RouteSpec::legacy_algorithms` is the server's switch (ADR-019, SSH-130), which offers the
route's last hop alone the legacy key exchanges and ciphers after the modern ones (the core
sets it only for an SSH server, never for a stream's jump hosts), and `Connection::algorithms()
-> Option<Algorithms>`, what the last key exchange agreed on, whose `legacy()` names what only
the switch offers.

`connect` and `Connection` are there (SSH-14), with `SessionChannel` (a PTY, a shell, a
command or a subsystem; its output as `ChannelEvent`s) and `KnownHosts`, which `connect` takes
too: the files a route's host keys are checked against (the trusted team folders' as
`TeamFile`s, their text as the person trusted it; the user's; the app's own), resolved by the
core for each connection. `open_stream` is there too
(SSH-25): what a Telnet session speaks over, the route kept alive as long as
the stream.

```rust
/// Opens the route and returns the connection to its last hop, authenticated.
pub async fn connect(
    route: &RouteSpec,
    known_hosts: &KnownHosts,
    interaction: Arc<dyn Interaction>,
    observer: impl Fn(RouteStage) + Send + Sync + 'static,
) -> Result<Connection, TransportError>;

/// `connect`, telling `log` what each hop does and the channels opened afterwards: the
/// connection log (TERM-12, SSH-124). The caller keeps the events (in memory, and in a file
/// only when the person asks); `LogEvent`'s `Display` is the line a person reads. No event
/// can hold a secret: no field of these types is a password, a passphrase, an answer to a
/// server's question or typed input; a key is its path and public fingerprint.
// `HopSpec::certificate` (SSH-31): the OpenSSH certificate the server's own file names for
// its key; without it, `<key>-cert.pub` beside the key. A network profile's hop has none.
pub async fn connect_logged(
    route: &RouteSpec,
    known_hosts: &KnownHosts,
    interaction: Arc<dyn Interaction>,
    observer: impl Fn(RouteStage) + Send + Sync + 'static,
    log: impl Fn(LogEvent) + Send + Sync + 'static,
) -> Result<Connection, TransportError>;

/// A byte stream to `target`: from the route's last hop; with no hops, through the proxy;
/// with neither, a plain TCP connection. Each way, `target` has the route's `connect_timeout`
/// to answer.
pub async fn open_stream(
    route: &RouteSpec,
    known_hosts: &KnownHosts,
    target: &Target,
    interaction: Arc<dyn Interaction>,
    observer: impl Fn(RouteStage) + Send + Sync + 'static,
) -> Result<ByteStream, TransportError>;

impl Connection {
    pub fn state(&self) -> ConnectionState;
    /// Resolves when the state is no longer `Up`.
    pub async fn ended(&self) -> ConnectionState;
    /// The state as it changes, without holding the connection.
    pub fn state_changes(&self) -> watch::Receiver<ConnectionState>;
    /// A session channel: for a shell with a PTY, a command, or a subsystem (SFTP). One the
    /// server refuses is `SessionRefused { open, .. }`, `open` being `sessions_open()` then;
    /// one it does not answer within the route's `connect_timeout` is `Timeout`.
    pub async fn open_session(&self) -> Result<SessionChannel, TransportError>;
    /// Session channels open now: each `SessionChannel` until it is closed (by either side)
    /// or dropped, and each stream made from one until it is dropped, with its `ProgramEnd` if
    /// it has one. Forwards never count.
    pub fn sessions_open(&self) -> usize;
    /// What to ask before a second connection of this route: its last hop and `limit`.
    pub fn another_connection(&self, limit: usize) -> AnotherConnection;
    /// A `direct-tcpip` channel from the server: a forward, or a stream to another host. It has
    /// no time limit.
    pub async fn open_direct_tcpip(&self, target: &Target) -> Result<ByteStream, TransportError>;
    pub async fn close(&self);
}
```

Rules:

- **One connection carries every use of a server**: the shell, SFTP, commands and forwards
  are channels of the same `Connection` (ADR-003). Opening one more is cheap; phase 0
  measured 2 to 6 ms.
- **The chain lives as long as the `Connection`.** Closing it, or dropping its last handle,
  closes every hop. A hop that goes down takes the connection to `Down` with that hop named.
- **A channel is closed explicitly.** Phase 0 found that a dropped `russh` channel is not
  closed and keeps its session on the server: `SessionChannel` closes on drop, or the
  transport does it for it.
- **A server may refuse one more session channel** (OpenSSH's `MaxSessions`, 10 by default).
  The transport reports it as its own error, apart from a failure of the connection, which
  stays usable. What the core does then is ADR-021:
  - it asks the person through `Interaction::confirm_another_connection` before it opens a
    second connection of the same route;
  - the transport never opens one on its own;
  - `NonInteractive` (the MCP server, the command line) answers no.

  `SessionRefused` says how many session channels the connection had open,
  `Connection::sessions_open()` counts them, and
  `Interaction::confirm_another_connection(&AnotherConnection) -> bool` (host, port and user
  of the last hop, and the limit) answers no by default; every wrapper of an `Interaction`
  forwards it (SSH-146). The core asks it (SSH-147): see "A server's connections" below.
- **A server may not answer the opening of a session channel** (SSH-335). It ends as `Timeout`
  at the route's `connect_timeout`, and the connection stays up: its other channels may be
  working. It is not a refusal, so nobody is asked for a second connection, and nothing opens
  one or asks for the channel again. A channel the server confirms once nobody waits for it
  (after the limit, or when whoever asked is gone) is closed, never used.
- **Nor what is asked of it afterwards** (SSH-337). What is asked on a session channel (a
  terminal, a variable, the agent's or X11's forwarding, a shell, SFTP) and a remote forward have
  the same limit and end the same way; the session channel is closed, and a remote forward the
  server starts late is stopped. A remote forward whose end the server does not confirm goes on
  being refused: a late connection to it never reaches another forward of the same port. Two have
  no limit in the transport:
  - **a command's start** (`exec`): once asked for, it may be running, so its caller's own limit
    ends it, and says that it timed out, never that it did not start (SSH-333). A caller with no
    limit of its own asks with `exec_answered`, whose start has the same limit as the rest
    (SSH-341);
  - **a forward's `direct-tcpip` channel**: the server answers once it has reached the target or
    given up, and OpenSSH waits for it. It is closed if whoever asked is gone by then.
- **Nothing is reopened or re-run.** `ConnectionState` only moves forward.
- **Prompts go through `Interaction` and nowhere else.** The transport never reads a
  terminal or an environment variable for a secret.
- `ByteStream` is `AsyncRead + AsyncWrite + Send + Unpin`.
- `SessionChannel::into_stream_and_end` gives a `ByteStream` and its `ProgramEnd`, whose
  `exit_status` is asked once the stream ended: a server sends the status after the end of file.
  It has no time limit of its own (SSH-344). One that is kept and not asked stops nothing: what
  the program goes on writing is read and thrown away.

## Core → adapters

In code: `spelaionssh_core::{Core, Subscription, SessionSummary}` (SSH-17: SSH sessions with
a shell and a PTY, each an actor), `session` (identity and lifecycle), `view` (output and
backpressure), `event` (what the core announces), `route` (a resolved connection as the
transport takes it) and `prompt` (SSH-22: a session's questions as data for a window). What
is in code:

```rust
impl Core {
    /// Resolves with `config`; checks every server's key against `known_hosts` (ADR-007).
    pub fn new(config: Config, known_hosts: KnownHosts) -> Core;
    /// Every later change, in order. Subscribe, then ask `sessions`, then follow these.
    pub fn subscribe(&self) -> Subscription<CoreEvent>;
    pub fn sessions(&self) -> Vec<SessionSummary>;
    /// The files as they are now (a connection was added or changed): later `open`s resolve
    /// with them; sessions already open keep what they resolved (SSH-20).
    pub fn reload(&self, config: Config);

    /// Resolves the connection and starts a session. It returns as soon as the session
    /// exists: connecting goes on behind, announced as events.
    pub async fn open(
        &self,
        key: &ConnectionKey,
        size: TerminalSize,
        interaction: Arc<dyn Interaction>,
    ) -> Result<SessionId, ResolveError>;
    /// Only from disconnected or failed, as the person asks (TERM-6): the same session and
    /// id, its views and output kept; its connection resolved again. Anything else is left as
    /// it is.
    pub fn reconnect(
        &self,
        session: SessionId,
        interaction: Arc<dyn Interaction>,
    ) -> Result<(), ResolveError>;
    pub fn close(&self, session: SessionId);
    /// A quick connection (CONN-5): `target` (`QuickTarget::parse` reads what was typed) with
    /// every default and no file saved. Its summary has no `connection`; it reconnects from
    /// the same target.
    pub fn open_quick(
        &self,
        target: &QuickTarget,
        size: TerminalSize,
        interaction: Arc<dyn Interaction>,
    ) -> SessionId;
    /// The session's connection log so far (TERM-12): what each hop of its route did (the
    /// transport's `LogEvent`s, which hold no secret), what the core did with the connection,
    /// and why each life stopped. Each line is also announced, as `CoreEvent::SessionLog`.
    pub fn session_log(&self, session: SessionId) -> Vec<LogLine>;

    /// "Test connection" (ROUTE-5): the server's tool that runs before connecting and its
    /// profile's program, then each part of the server's route (proxy, hops, the server itself)
    /// reached in order on a connection of its own, its questions asked through `interaction`. No
    /// session is opened and nothing typed is remembered. A tool that fails, or a failure to
    /// connect, is a step of the result (`CheckOutcome::Failed`, the parts after it `NotTried`),
    /// not an error: the error is only for what stops it starting (it does not resolve, a password
    /// reference cannot be read).
    pub async fn check_connection(
        &self,
        key: &ConnectionKey,
        interaction: Arc<dyn Interaction>,
    ) -> Result<ConnectionCheck, CheckError>;
    /// The same for a personal network profile alone: its proxy and its hops, the last one
    /// logged in to.
    pub async fn check_profile(
        &self,
        name: &str,
        interaction: Arc<dyn Interaction>,
    ) -> Result<ConnectionCheck, CheckError>;

    /// Every `known_hosts` checked against, line by line (SSH-132): the app's own, the
    /// person's, each trusted team folder's.
    pub fn known_hosts(&self) -> KnownHostsListing;
    /// Removes line `line` of the app's own `known_hosts`, only if it still says `text`. The
    /// next connection to that host asks for its key as a first-time one. Nothing connects; no
    /// other file can be named.
    pub fn forget_host_key(&self, line: usize, text: &str) -> Result<(), KnownHostsError>;
    /// One `@cert-authority` line in the app's own file: the host certificates `key` signs are
    /// trusted for `hosts`.
    pub fn trust_host_authority(&self, hosts: &str, key: &str) -> Result<(), KnownHostsError>;
    /// Adds the post-quantum host key that hop `hop` (from 1) of the session's route proved and
    /// the session offers (ADR-029), beside the old line in the app's own file. The person's
    /// alone: no agent's call reaches it. The offer goes from every session that has it.
    pub fn add_host_key(&self, session: SessionId, hop: u32) -> Result<(), KnownHostsError>;

    pub fn attach(&self, session: SessionId, sink: Arc<dyn ViewSink>) -> Option<ViewId>;
    pub fn detach(&self, view: ViewId);
    /// The view has drawn the session's output up to `offset`.
    pub fn acknowledge(&self, view: ViewId, offset: u64);
    /// The person is in this view now: it becomes its session's speaking view (ADR-020).
    pub fn focus(&self, view: ViewId);
    pub fn resize(&self, view: ViewId, size: TerminalSize);
    pub fn write(&self, session: SessionId, bytes: Vec<u8>, origin: InputOrigin);
}
```

Telnet sessions are there (SSH-25): `open` opens a Telnet connection like an SSH one, with
the same lifecycle and views; its kind is `SessionKind::Telnet`. Reconnecting is there
(SSH-37). Input groups are there (SSH-42, ADR-009):

```rust
impl Core {
    /// Into `group`, or a new group of its own with `None`; it leaves the one it was in.
    pub fn join(
        &self,
        group: Option<GroupId>,
        session: SessionId,
        joining: Joining, // NotAsked | PersonAgreed
    ) -> Result<GroupId, GroupError>; // NoSession | NoGroup | MustAsk { name }
    pub fn leave(&self, session: SessionId);
    pub fn groups(&self) -> Vec<InputGroup>; // { group, members, not_connected }
    /// The command bar (WORK-5, SSH-44): `line`, then Enter, to each chosen session.
    pub fn send_line(
        &self,
        sessions: &[SessionId],
        line: &str,
        sending: Sending, // NotAsked | PersonAgreed
    ) -> Result<LineSent, LineError>; // LineSent { sent, not_connected }
                                      // LineError: NotOneLine | NoSession | MustAsk { names }
    pub fn command_history(&self) -> Vec<String>;
    /// Snippets (WORK-9, SSH-73): each chosen session's line, then the line sent.
    pub fn preview_snippet(
        &self,
        sessions: &[SessionId],
        line: &str,
    ) -> Result<Vec<SnippetLine>, SnippetSendError>; // SnippetLine { session, name, line, connected }
    pub fn send_snippet(
        &self,
        sessions: &[SessionId],
        line: &str,
        sending: Sending,
    ) -> Result<LineSent, SnippetSendError>;
    // SnippetSendError: … | Refused { refused: [RefusedValue { session, name, field, reason }] }
    // (SSH-238, SSH-245: a value someone else wrote fails the allowlist; no session gets it)
    // SnippetSendError: Invalid(SnippetProblem) | ControlCharacter { session }
    //                   | NoValue { session, field } | NoSession | MustAsk { names }
    //                   | Team(TeamSnippetError)
    /// A team folder's snippet (ADR-031), by its key: the line is the configuration's, never
    /// the window's, and only while the folder is trusted and the snippet as it was trusted.
    pub fn preview_team_snippet(&self, sessions: &[SessionId], key: &TeamSnippetKey)
        -> Result<Vec<SnippetLine>, SnippetSendError>;
    pub fn send_team_snippet(&self, sessions: &[SessionId], key: &TeamSnippetKey, sending: Sending)
        -> Result<LineSent, SnippetSendError>;
    // TeamSnippetKey { folder: FolderRoot, id }
    // TeamSnippetError: NotFound { key } | Unreachable { folder } | Untrusted { folder }
    //                   | NeedsReview { key, changes } | DoesNotLoad(Box<FileProblem>)
    /// The command runner (WORK-11, SSH-139, `runner`): the line each server gets, then the
    /// run, refused whole unless confirmed (and confirmed apart for a guarded server).
    pub fn plan_run(&self, servers: &[ConnectionKey], line: &str)
        -> Result<Vec<PlannedServer>, PlanError>; // PlannedServer { key, name, line, guarded }
    // PlanError: NoServers | Refused { servers: [RefusedServer { key, name, field, reason }] }
    //            | Invalid(SnippetProblem) | ControlCharacter { server } | NoValue { server, field }
    //            | NotSsh { server } | Unknown { server, error: Box<ResolveError> }
    pub fn start_run(
        &self,
        servers: &[ConnectionKey],
        line: &str,
        options: RunOptions, // { terminal, at_once (1..=16), limits: CommandLimits }
        confirmation: Confirmation, // NotAsked | Servers | ServersAndGuarded
        asking: Asking, // Fn(&ConnectionKey) -> Arc<dyn Interaction>: each server's prompts
    ) -> Result<RunId, StartError>;
    // StartError: Plan | NotConfirmed | MustConfirmGuarded { names } | NoRun | StillRunning | NoServer
    // A row's ServerState::Unreachable { why: NotReached } (SSH-246): NotSsh | Unresolved(ResolveError)
    //   | Unreached(Unreached) | NoFreeSession { said } | NoTerminal(Unreached) | NotStarted(Unreached)
    /// One row again, once the run has ended: only that server, asked for by the person.
    pub fn run_again(&self, run: RunId, row: usize, confirmation: Confirmation, asking: Asking)
        -> Result<(), StartError>;
    pub fn runs(&self) -> &Runs; // subscribe, get (RunSummary), output, stop, forget, report
}
```

Rules:

- **The command runner runs nothing it was not told to** (WORK-11, SSH-139): `start_run`
  plans again from the configuration as it is, and refuses the whole run before connecting
  anywhere unless the person confirmed it (`Confirmation::Servers`), and a server whose
  environment type asks first apart (`ServersAndGuarded`). Every server is connected first,
  through the usual prompts; then the commands run, `at_once` at a time, each on a channel of
  its own with `agents::run_on_channel` (the agents' code: a time limit that counts from
  when the command is asked for, output kept up to a size and marked when cut). A stop leaves what had not started `NotRun`. Nothing runs again
  but the row the person names, once the run has ended. Results live in memory until
  `Runs::forget`; `Runs::report` is the text the person may save.
- **The core resolves.** `open` takes a `ConnectionKey` and calls the configuration itself:
  no adapter can open something the configuration refused, so trust cannot be skipped.
- **Never silent about a legacy algorithm** (ADR-019): a session whose connection agreed one
  announces `CoreEvent::LegacyAlgorithms` with their names once, as soon as the connection is
  up and before its terminal opens, and `SessionSummary::legacy_algorithms` keeps them for an
  adapter that comes later. A session that uses none announces nothing.
- **Every session over SSH says its key exchanges** (AUTH-10): `CoreEvent::KeyExchanges`
  gives, once and before the terminal opens, each hop's key exchange, the host key its server
  proved itself with (`HostKeyPart`) and how the person logged in (`LoginPart`), each
  post-quantum or not as ADR-029 decides it, and `SessionSummary::key_exchanges` keeps them.
  `HopKeyExchange::post_quantum_throughout` says whether every part of every hop is. An
  adapter shows it; it never refuses, and never calls a connection safe against quantum
  computers.
- **A server's CPU, memory and disk are read only while they are seen** (ADR-041, TERM-13).
  `Config::shows_server_figures(FiguresTarget)` says whether the person turned them on, from
  their own `ssh/server-figures.toml`; `set_server_figures` writes it, and `Core::reload` makes
  the open sessions follow. `CoreEvent::ServerFigures { session, figures }` gives what an SSH
  terminal shows, `None` when it shows none, and `SessionSummary::server_figures` keeps it: a
  `ServerFigures`, the one enum of the reader's lifecycle (`Starting`, `Reading`, `Paused`,
  `NotAvailable` and why). They are numbers only: no text of the server's is in them. An adapter
  says which sessions each of its windows shows, each time that changes, with
  `Core::window_shows(window, sessions)`: none for a window minimised or gone. Until it does,
  nothing is read. No MCP tool returns them.
- **A known host's session offers the hybrid key its server proves** (ADR-029, SSH-219):
  `CoreEvent::HostKeyOffers` gives every `HostKeyOffer` that stands now (its hop from 1, host,
  port, fingerprint and `HostKeyOfferPlace`), none once each is added or the connection ends,
  and `SessionSummary::host_key_offers` keeps them. The place says what may be done: `AppFile`
  is added with `Core::add_host_key`; `TeamFile { file, line }` is for the team to pin, and
  adding it is `KnownHostsError::NotOffered`. An adapter names an offer by its session and hop,
  never by a key. The transport asks for a proof, and so offers anything, only when
  `Interaction::gains_host_keys` says a person is there; it answers no by default, every
  wrapper of an `Interaction` must forward it, and only a window's prompts answer yes.
- **A local program is a session too** (SSH-92, ADR-015): `Core::open_local(LocalProgram {
  name, program, args, env, container }, size)` (`env`: variables set for it over this process's;
  `container`: a `LocalContainer`, what it opens in a container or a pod, for an engine's client:
  `Logs`, or `Shell { ends }` with the program's arguments that end that shell) gives a
  `SessionKind::Local` session, with the same lifecycle,
  views, copy of the screen and backpressure as a server's. It has no connection; reconnecting
  starts the program again.
  - The program is found first (`tools::find_program`; on Windows only with a `PATHEXT`
    extension, never an extensionless file), and refused with why. It runs from its list of
    arguments in `portable-pty` (ConPTY, `openpty`), never a shell line.
  - Its end is the child's exit status, since ConPTY keeps its output open.
  - While no view is attached, the session answers ConPTY's `ESC[6n` with its copy of the
    screen's cursor; a view's terminal answers it otherwise.
  - Closing ends the program and what it started; the pseudo-terminal is closed on a thread
    of its own, since ConPTY's close can block.
- **A local shell is a local program** (SSH-108): `Core::open` of a saved one (its
  `ResolveError::LocalShell` taken to `Config::resolve_local`) and `Core::open_local_shell(size)`
  (the settings' shell) start one with `connection` set to its key, if saved, and guarded as its
  environment type says. With no program named it is `local::default_shell()`'s: `pwsh`, Windows
  PowerShell or `ComSpec` on Windows; `$SHELL` elsewhere (with `-l` on macOS), else `/bin/zsh`
  or `/bin/sh`. It starts in the home folder, with `TERM` set to the term type on Unix.
  `local::found_shells()` lists the shells of this computer for the settings to offer.
- **Never silent about a session's options either** (SSH-71, TERM-7): before its terminal
  opens, a session asks for its `[session] env` variables and, when its file turns it on,
  agent forwarding; neither refusal fails it. It announces `CoreEvent::SessionNotices` once
  (`SessionNotice::AgentForwarded`, a warning while it lasts; `AgentForwardingRefused`;
  `EnvRefused { names }`), and `SessionSummary::notices` keeps them. A session with nothing to
  say announces nothing.
- **A start directory (SSH-120, TERM-10)**: a shell whose server's `[session]` names
  `start_directory` (and no `command`) starts there. Before the shell, on channels of its own of
  the session's connection, the core sends ADR-022's probe and then `cd -- '<directory>'`; the
  session's channel then runs the fixed `cd -- '<directory>' 2>/dev/null; exec
  "${SHELL:-/bin/sh}" -l` (`start_directory::shell_in`). Any failure starts the shell as usual
  and announces `SessionNotice::StartDirectoryNotUsed { directory, problem }`
  (`StartDirectoryProblem::{Missing { detail }, ShellNotPosix, NoAnswer, Unwritable}`).
  Nothing is typed into the shell. `Files::start_folder` is where an explorer opens: the
  directory when it is a folder, else the home folder with `not_opened`.
- **A path from a terminal (SSH-58, FILE-7)**: `Files::locate(path) -> Located { path, kind }`,
  the absolute form the server gives (a relative path from the home folder) and what it is, a
  link followed. A missing path is `FilesError::NoSuchFile`. Through SFTP, or ADR-022's quoted
  commands without it. The directory a shell reports (OSC 7) is read by the page's terminal,
  not by the core (ADR-020), and so are its marks of a command's start and end (OSC 133, TERM-15).
- **X11 forwarding (SSH-72)** goes to the display of the person's settings, else the app's
  `DISPLAY`, only once it answers. Otherwise the session opens without it, with
  `SessionNotice::X11Unavailable { display, why }`; else `X11Forwarded { display }` (a
  warning) or `X11Refused`. The server gets a made-up `MIT-MAGIC-COOKIE-1`. An `x11` channel
  is accepted only from the last hop once asked, and joined to the display only when its first
  packet carries that cookie; the display gets its own cookie from `.Xauthority`, or none. A
  server's file only turns forwarding on: the display is never a file's.
- **The person's X server (SSH-133)** is `Core::x_server()` (`x_server::XServer`): `set(settings,
  display)`, `status()`, `start()`, `start_with_app()` and `stop()`, with one state,
  `XServerState::{NotSet, Off, Started, AlreadyRunning}`. Its program and arguments come only
  from the settings' `[x_server]`, run from a list. A session with X11 asks it first
  (`for_session`) unless `start = "never"`. A start that does not answer within
  `x_server::START_LIMIT` (10 s) is stopped and is the session's `X11Unavailable`. `stop` stops
  only what it started, and so does dropping the core; the desktop calls it when the app
  exits.
- **Failing to connect is a state, not an error.** `open` fails only with a `ResolveError`.
  A host key, a password, a hop that does not answer: the session exists and goes to
  `Failed`, where the person can read why and try again.
- **The lifecycle is `SessionState::may_become`**, tested. A lost connection goes to
  `Disconnected` and stays there until the person asks: nothing reconnects on its own, and
  nothing typed or run before is sent again. A dead network is found by the keep-alives
  (the server's own interval and count, else `connection.keepalive_interval` of the
  settings: `Config::with_keepalive_interval`), and the session is `Disconnected` with
  `Lost` and why.
- **Reconnecting** (`Core::reconnect`, TERM-6) is a new life of the same session: from
  `Disconnected` or `Failed` back to `Connecting`, the same id and views. Its output follows
  the old in the same stream, after a reset the core writes into it (attributes, cursor,
  keys, mouse, bracketed paste, and the alternate screen if a program had it), so the old
  output stays as history. Input that arrived while it was down was dropped then.
- **Output is one stream of bytes per session**, counted from 0 and never restarted, not even
  by a reconnect. Every `OutputBatch` says where it starts.
- **Attaching** (ADR-020): the view gets the session's state, then its rebuilt screen, then
  the live stream. The rebuilt screen is the output the core still holds, replayed from
  wherever it starts (for the view's history), then the core's copy of the screen drawn on
  top: attributes reset, the normal screen, the alternate one if a program is on it, the
  cursor and the input modes. It is not part of the stream; the live stream starts at the
  offset at which the copy was taken. The replay arrives as `OutputBatch`es and the copy
  through `ViewSink::screen`, raw bytes with no offset, once, between the two. A view that
  attaches late must not assume a clean screen before it.
- **The core's copy of the screen** (ADR-020): each session feeds its output to a terminal
  parser of its own, at the session's size, resized with it and never apart. It is read to
  rebuild views and changes nothing in the stream.
- **Backpressure**: a view acknowledges the offset it has drawn up to. While the slowest
  attached view is `HIGH_WATER_BYTES` or more behind, the session reads nothing from the
  network. A view that is not on screen acknowledges what it receives without drawing it. A
  session with no view keeps reading and keeps only its most recent output:
  `RECENT_OUTPUT_DEFAULT_BYTES` (1 MiB) unless the person's settings say otherwise.
- **Batches**: at most `BATCH_MAX_BYTES`; one leaves when it is full or when the view's frame
  ends, whichever comes first. Raw bytes all the way: never text, JSON or base64.
- **Size**: a session has one size, that of the view the person last typed in or resized.
  Other views of the same session show it at that size. A container's or a pod's shell resized
  as it opens is told its size once more, one row less and then right: its engine's client may
  have missed it. No view and no copy of the screen sees that step. Podman's is told once, when
  its shell runs: a size before that can leave it taking none.
- **Input that cannot reach a program is dropped**: while connecting, disconnected or
  failed there is none, and nothing is kept to be sent when there is one.
- **Input** is bytes in the order `write` was called, per session. The core repeats it to the
  session's input group only when `InputOrigin::reaches_group` says so. The page never fans
  input out.
- **Input groups** (ADR-009, SSH-42). A session is in at most one group; joining another
  leaves the first, and a group with no members is gone, its id never used again.
  - A view's input that its session lets through (the speaking view's, below) goes to every
    member, that member included, queued for each under one lock: every member gets the
    group's inputs in the same order, whoever typed them. A member's own copy goes round the
    group too, so an agent's or the command bar's input written to it at the same moment may
    land before it; each origin's inputs keep their order.
  - An agent's input and the command bar's go to their session only. A view that is not its
    session's speaking view reaches nobody.
  - A terminal's answers go to their own session only (ADR-024). The session's copy of the
    screen notes each query its program asks a terminal and has not had answered (cursor
    position, normal and extended; status; primary and secondary attributes; DECRQM; OSC 4,
    10, 11 and 12 with `?`; the text area's size and the window's in pixels), at most 16 of
    each kind, and whether focus reports (mode 1004) are on. A speaking view's input that,
    whole, has the form xterm.js gives an answer of a kind the program waits for is that
    answer, and counts as it; a focus report is an answer while reports are on. Everything
    else is typed, and repeated. What is waited for is forgotten when the speaking view
    changes (a view attaching included) and on a new life of the session. A key byte for byte
    equal to the awaited answer, pressed in the instant before it, is taken for it: ADR-024
    accepts that. The page filters nothing.
  - A member that is not connected (connecting, disconnected, failed) is skipped: it drops
    the input and never gets it later. `CoreEvent::GroupChanged { group, members,
    not_connected }` is announced on every change of the members and whenever a member
    connects or stops being connected; no members means the group is gone. `Core::groups`
    lists them for an adapter that subscribed late.
  - A session whose connection asks first (`ResolvedConnection::guarded`) joins only with
    `Joining::PersonAgreed`, which the window passes once it asked, naming the session, and the
    person said yes; otherwise `GroupError::MustAsk`. Asking before a paste of several lines
    is the window's (ADR-009).
  - **The command bar** (WORK-5, SSH-44): `send_line` checks everything before it sends
    anything: the line has no control character but a tab (no line break), every session
    exists, and every one whose connection asks first was agreed to with
    `Sending::PersonAgreed` (else `LineError::MustAsk`, naming them in the order chosen). It
    then writes the line and `
` to each chosen session (each once) as
    `InputOrigin::CommandBar`, which never reaches a group: a chosen member of a group gets it,
    the others do not. A chosen session that is not connected is skipped (`not_connected`) and
    never gets it later. `command_history` gives the last 100 lines sent, the newest last,
    with no repeat in a row: kept in memory only, never written, and never sent again but by
    the person.
  - **Snippets** (WORK-9, SSH-73): `send_snippet` sends as `send_line` does, each session's
    line made from its own values (`${server.name|host|port|user|tags}`, kept in its entry from
    the connection it last opened with; `$$` is a `$`). Every line is made, and every session
    checked, before anything is sent: a line that is not a snippet's, a session without a value
    the line uses (`NoValue`, naming it), a session that is not there, or one that asks first
    without `PersonAgreed`, and none gets it. Not kept in the command bar's history. A team
    folder's snippet (ADR-031) is sent by `send_team_snippet`, by its key: the core reads its
    line from its own configuration (`Config::team_snippet`), which refuses it unless its folder
    is open, reachable and trusted and the snippet is as it was trusted (`TeamSnippetError`),
    and then sends it exactly as `send_snippet` does. No agent's call reaches either.
  - **Login commands** (TERM-11, SSH-73): `ResolvedConnection::session.login_commands`, sent by
    the session's actor once per SSH login (opening, or `reconnect`), once the shell's output
    has settled and no cursor answer is awaited; never on an attach, a move or by the core on
    its own, and never repeated to a group.
  - Input that is not a view's (the command bar's, a snippet's, an agent's) right after a
    view's cursor position answer waits out the same moment a view's does (SSH-184), and is
    never taken as that answer.
  - A member receiving a group's input keeps its full pace while it is typed into (SSH-112),
    and waits after a cursor answer as a view's input does (SSH-184).
- **One view speaks** (ADR-020). Input with `InputOrigin::View(v)` reaches the session only
  if `v` is its speaking view (the one attached last, then the one last given to `focus`;
  when the speaking view detaches, the one attached last among those still attached, until
  another is given to `focus`) and `v` has acknowledged the offset at which its live stream
  starts, that is, has drawn its rebuilt screen. Anything else is dropped and never sent
  later: it is a terminal's answer to a query, or a focus report, meant for another view.
  The page sends every input of a terminal, marked with its view, and filters nothing. A
  speaking view's answers never reach its input group (ADR-024, below).
- **After a cursor answer, a moment** (SSH-184). The first input of a session after a view's
  cursor position answer (`ESC [ row ; col R`, whole) goes once 100 ms have passed since the
  answer, over SSH, Telnet and a local pseudo-terminal alike: BusyBox's shell asks where the
  cursor is at every prompt and drops the keys that reach it right after the answer. Nothing
  is dropped, reordered or added; input not right after an answer never waits.
- **Telnet** (ADR-012): the core negotiates over the stream `open_stream` gives (ECHO and
  SGA from the device; SGA, NAWS and TTYPE from this side; anything else refused, a
  subnegotiation kept to 64 bytes) and translates `terminal.encoding` both ways (as it does
  for SSH: what reaches the screen copy and the views is UTF-8); what the
  person types is escaped (`IAC` doubled, a bare CR sent as CR NUL). It types nothing for the
  person and stores no Telnet password. An encoding it does not know fails the session,
  naming it; a device the stream cannot reach is `FailureKind::Unreachable`. The device
  closing the connection is `Disconnected { Ended }`.
- **Prompts** belong to whoever asked: the `Interaction` given to `open` or `reconnect` is
  the window's, so a prompt appears there. The MCP server gives `NonInteractive`.
- **A window asks through `prompt::Prompts`**, never with an `Interaction` of its own:
  `Prompts::interaction(owner, connection, asker)` turns each question into a `Prompt` (its
  id, the connection's name, a `Question`) that the adapter's `Asker` only shows, and
  `Prompts::answer(owner, id, Answer)` takes the person's answer. The core checks it there:
  only an unknown server's key or a second connection takes `Answer::Accept`, only a question
  for a secret takes `Answer::Secret`, and an answer that does not fit cancels its question;
  only its owner answers a question; a question nobody can see is cancelled; one whose
  session stops waiting is withdrawn (`Asker::withdraw`); `cancel_owner` cancels a closed
  window's. A changed or revoked key is never a `Question`: it is the session's failure.
- **A refused key names its file and line**: `FailureKind::HostKeyChanged`,
  `HostKeyRevoked` and `HybridHostKeyMissing` (a pinned post-quantum hybrid key the server did
  not present, ADR-029) carry a `StoredKey` (the host, the `known_hosts` file and its line,
  counted from 1), for the window's blocking error (AUTH-4). `Question::UnknownHost` says
  whether the key is a post-quantum hybrid one (`post_quantum`), as the transport's `HostInfo`
  does.
- **Every failure carries its values** (SSH-178), so the window words it in the person's
  language: `HostKeyRejected`, `Authentication` (the user and the ways of logging in tried,
  `LoginTried`, in order), `Timeout` (its seconds) and `SessionRefused` (how many sessions
  were open) name their hop as a `FailedHop`, counted from 1, with its host; `Unreachable`
  names a `FailedPlace` (a hop, or a Telnet device's host and port); `Proxy` names the proxy
  and its `ProxyProblem`; `SavedContainer` its `SavedContainerProblem`. What a server, a proxy or the system said is a `detail` kept in its
  own words, and `Other` carries only that. A hop's, the route's, a connection's and a
  password's failures are `Hop`, `Route`, `Connect` and `Secrets` with their typed problems
  (SSH-236). `Failure::message` stays the transport's English
  sentence, for logs and details. The transport's `TransportError::Auth` lists its attempts as
  `AuthAttempt`s, whose text is the message's.
- **A server's connections** (ADR-003, ADR-021). The sessions of a saved connection share
  one `Connection`: a session's channel goes to the first of the route's connections with a
  free slot, and the first connection opens without asking. When every connection of the
  route is full, the person who opened the session is asked through its `Interaction`
  (`confirm_another_connection`, a `Question` in the window through `prompt::Prompts`); with
  yes, a second connection of the route opens (every hop and host key checked again, with
  the secrets that session read when it opened) and the channel opens there; with no, or with `NonInteractive`, the
  session is `Failed` with `FailureKind::SessionRefused` and the refusal's message. The
  answer is for that request alone. A connection closes when its last channel does, and
  nothing reopens it; one going down does not take another.
  `CoreEvent::SessionOnConnection` and `SessionSummary::connection_number` say which
  connection of its route a session is on (1 the first). The core's own work (container
  lists, following the folder, checks, when they arrive) never asks: it gets the refusal.
  The channel a server's figures are read on (ADR-041) is lent, never held: when the server
  refuses a session to anything else the person or a waiting transfer started, the core takes
  that channel back and tries again before it asks, or fails. It keeps no connection open.
- **A session belongs to no window.** `close` ends it; closing a window only detaches its
  views. Asking the person before closing the last view of a live session is the window's
  job, not the core's.
- **Types that reach the page** are these, generated to TypeScript (SSH-19), never written
  by hand. Their `serde` names are the wire format: renaming one is changing the contract.

## Files and transfers

In code: `spelaionssh_core::files::{Files, FilesError, RemotePath, Entry, EntryKind, Metadata,
Listing}` and `Core::open_files` (SSH-51, ADR-010).

```rust
impl Core {
    /// The files of `key`'s server: an SFTP channel on its route's connection (no second
    /// login when one is open), connecting as a session would when there is none.
    pub async fn open_files(&self, key: &ConnectionKey, interaction: Arc<dyn Interaction>)
        -> Result<Files, FilesError>;
}

impl Files {
    pub fn list(&self, folder: &RemotePath) -> Listing;           // batches as they arrive
    pub async fn list_all(&self, folder: &RemotePath) -> Result<Vec<Entry>, FilesError>;
    pub async fn stat(&self, path: &RemotePath) -> Result<Metadata, FilesError>;   // follows
    pub async fn lstat(&self, path: &RemotePath) -> Result<Metadata, FilesError>;  // does not
    pub async fn real_path(&self, path: &RemotePath) -> Result<RemotePath, FilesError>;
    pub async fn make_folder / remove_file / remove_folder / remove_tree(&self, path: &RemotePath);
    pub async fn rename(&self, from: &RemotePath, to: &RemotePath, replace: bool);
    pub async fn set_permissions(&self, path: &RemotePath, mode: u32);
    pub async fn set_times(&self, path: &RemotePath, modified: u32, accessed: u32);
    pub async fn read_link(&self, link: &RemotePath) -> Result<RemotePath, FilesError>;
    pub async fn make_symlink(&self, link: &RemotePath, target: &RemotePath);
    pub async fn make_hardlink(&self, existing: &RemotePath, link: &RemotePath);
    pub async fn owner_names(&self, uids: &[u32], gids: &[u32])
        -> (HashMap<u32, String>, HashMap<u32, String>);
    pub async fn download(&self, remote: &RemotePath, local: &Path) -> Result<u64, FilesError>;
    pub async fn upload(&self, local: &Path, remote: &RemotePath) -> Result<u64, FilesError>;
    pub fn name_text(&self, name: &[u8]) -> String;                // in files.name_encoding
    pub fn name_bytes(&self, typed: &str) -> Result<Vec<u8>, FilesError>;
}
```

- **A path is the server's bytes** (`RemotePath`, `Entry::name`): a name that is not UTF-8 is
  listed and used again byte for byte; `display` is for showing it.
- **Every SFTP channel is a session of the server's connection**, asked of its route actor as
  the person's work (ADR-021): the explorer's, and one more for each download or upload, so a
  listing never waits behind a transfer's reads. A route whose connections are full asks the
  person before a second one, as a session does.
- **Only a regular file is opened**: `download` of a FIFO, a socket or a device is
  `FilesError::NotARegularFile`, refused before anything is sent. A request that times out
  replaces the explorer's channel and is not sent again (`FilesError::TimedOut`).
- **SCP is only for a server that may have no SFTP**: one that refuses the subsystem, or closes
  the channel without an answer while its connection stays up, or agrees and has no program for it
  (exit status 127, a shell's "not found"; SSH-344). A connection lost while SFTP starts is
  `FilesError::StartLost`, and a channel closed once the server agreed, with any other status or
  none, is `StartClosed`: neither tries SCP, connects again or asks again.
- **A command the server does not answer** ends at the server's `connect_timeout` (SSH-341): files
  by commands and SCP, installing a key, a host's containers. It is `Unavailable` when the command
  only reads, and `MayHaveRun` (of `FilesError` and of `ContainerError`) when it changes something:
  it may have been done, and it is not sent again. Once started, a command is waited for as long as
  it takes, except the short ones that only read (the questions asked to open the files, the
  search for the SFTP program, the list of containers), whose silence has the same limit.
- **Nothing of a file's contents reaches an adapter's page**: they go between the disk and the
  server in the core. An upload is written beside its name and renamed over it once whole.
- **Editing locally** (SSH-56, FILE-5): `Core::edits()` gives the core's `Edits`, shared by
  every window (`spelaionssh_core::edits::{Edits, EditId, EditState, EditEvent, EditSummary,
  Resolution}`). `open(owner, connection, files, remote)` downloads a regular file to a private
  folder and watches it, returning its id and local path; each save is uploaded, never over a
  server copy that changed meanwhile (`EditState::Conflict` until `resolve`); `close`,
  `close_owner`, `close_all` delete the local copies; `list`, `state`, `subscribe`.
  `edits::open_in_editor(program, file)` (SSH-170) runs the editor of the person's settings
  (`spelaionssh_config::FileSettings::editor_program`) with the local path as its one argument,
  and chooses a local text editor when the setting is empty. The remote filename cannot select the program.
  On Linux with none of the editors it looks for, it fails with `EditorError::NoTextEditor`
  (their names), which the page words as choosing a program in Settings → Files → Editor.
- **The transfer queue** (SSH-52): `Core::transfers()` gives the core's `Transfers`, shared by
  every window (`spelaionssh_core::transfers::{Transfers, Job, WhenExists, TransferState,
  Waiting, TransferEvent, TransferSummary, TransferId}`). `add(connection, files, job,
  exists)` queues a `Job::Download` or `Job::Upload` of a file or a folder's tree; `pause`,
  `resume` (also a failed one, from what is already there), `cancel`, `list`, `state`,
  `subscribe` (every `TransferEvent`), `clear_finished`. `TransferState` is the one lifecycle:
  `Queued { waiting }`, `Running { done, total, bytes_per_second }`, `Paused`, `Done`,
  `Failed`, `Cancelled`. A `Job::Sync` is only made by `Core::start_sync` (below).
  - At most `RUNNING_PER_CONNECTION` (2) run at once per server's connection, each on its own
    SFTP channel asked as the app's work: a full connection makes it wait at the head of the
    queue (`Waiting::NoFreeSession`), never fail and never log in again (ADR-021).
  - Every downloaded child must be one local name (`FilesError::UnsafeName` otherwise, and
    nothing of the folder is written). The core works relative to a held directory handle,
    refuses links in the destination tree and writes each file to a new file renamed over its
    name, with the mode any new file gets there. A resumed download appends to the file it
    left while that is a regular file with one link and no longer than the source; any other
    existing file gets its prefix copied into a new file renamed over it.
  - `WhenExists` is the window's answer for the batch: replace, skip, resume, rename (the new
    one gets the first free `name (2).ext`, never an existing name) or newer only (replaced
    when both times are known and the source's is later). A paused or failed transfer goes on
    with the same answer. An upload is
    staged in a private folder of its own beside its target (`.spelaion-upload-*`, mode 0700,
    its file made with `O_EXCL` and no mode asked, so it gets the folder's group and the
    server's umask) and renamed over the target once whole. A resumed upload continues from
    the last offset the server confirmed (every 64 MiB, and at a pause), without reading
    anything back, while the local file has the same size and modification time and the
    staging is still its own; otherwise it starts over. A cancelled upload removes its
    staging; a failed one cleared from the list does once its server's files are open again.
    A staging that stops being the upload's own is never written, published or removed:
    `FilesError::UploadNotProtected`.
  - Links, FIFOs, sockets and devices in a tree are left, never opened.
- **Comparing and synchronising two folders** (FILE-11): `compare::compare(files, local,
  remote, read)` reads both trees and gives a `Comparison`: its `rows` in tree order, each
  `Found` on one side, on both (different or the same) or `SetAside` with why. Dropping its
  future stops it. Size and modification time decide, to the second (`by_size` and
  `server_without_times` say when only the size could). A link is never followed, a server's
  name that is not one plain name here is set aside, and a folder that could not be read whole
  is set aside with everything in it, on both sides: it is never "empty".
  - `sync::Review` holds what the person chooses: `choose(direction, delete)` and
    `leave_out(row, out)`, each a new `revision`. It says what is done with every row and the
    `totals`. No direction is chosen at first, and no deletion.
  - `Core::start_sync(key, files, review, revision, deletions_confirmed)` queues it as one
    `Job::Sync`. It refuses a revision that is not the review's (`NotAsShown`) and, without the
    confirmation, deletions on a guarded server or one whose type cannot be told
    (`MustConfirmGuarded`).
  - Only the listed steps run. Each looks at both sides again before it touches anything, and
    a copy once more before its file takes its name: what is not as it was compared is skipped
    (`SyncTrouble::Changed`). Deletions come after every copy and only when none failed; a
    folder goes only once empty. `Transfers::sync_problems` lists what was skipped or failed,
    and a retry does only what failed.
- **As another user** (FILE-8, SSH-59): `Core::open_files_as(key, user, interaction)` starts
  the server's SFTP program through `sudo -u <user>` for the explorer and every transfer of
  those files. The program's fixed path is found first (`test -x`); `sudo -n` is tried on
  every channel, and only where `sudo` says it wants a password is the login user's own given
  on its input (`sudo -k -S`, so it is read whatever `sudo` remembers): asked once
  (`SecretRequest::Password`), kept in memory for those files' later channels. A password is
  never written where `sudo` would not read it, which would hand it to the SFTP program. `user` must be a plain account name (letters, digits, `_`, `-`, `.`), refused
  before the server is asked otherwise; no other name reaches the command line.
- **A server without SFTP** (FILE-6, SSH-57): `open_files` gives `Files` all the same, where the
  server has `scp`; `without_sftp_subsystem()` says so and `missing()` lists what cannot be
  done (`Missing::NamesNotUtf8`, `Times`, `OwnerNames`, `Resume`), each refused with its reason.
  Listings and changes go by commands (`stat -c`, `mv`, `rm`, `ln`, `chmod`…), every path
  quoted as one word; contents by the SCP protocol (`scp -f` / `scp -t` on the server), an
  upload under a temporary name renamed once whole. The queue sends each file by SCP, whole.
- **A server's `[files]`** (FILE-9, SSH-123), in `ResolvedConnection::files`
  (`spelaionssh_config::FileOptions`): `protocol` forces SCP (as without SFTP, even where the
  server has it) or SFTP (never falling back); `port` puts the files on a connection of their
  own, through the same route and with the same credentials, in the same route actor (no
  "another connection?" question; a password typed at the shell's prompt answers the files'
  while a connection it logged in is up, ADR-025); and
  `name_encoding` is what `name_text` shows and `name_bytes` types. Everything else takes and
  gives names as the server's bytes. An unknown encoding is `FilesError::UnknownNameEncoding`
  when the files open; a typed character it lacks is `FilesError::NotInNameEncoding`.
- What follows is not here yet: editing a remote file, and the panels.

## Containers

In code: `spelaionssh_core::containers::{HostContainers, Container, ContainerState,
ContainerEngine, ContainerAction, ContainerError, container_name}` (SSH-93, ADR-015).

```rust
impl Core {
    /// The host's `docker`, else its `podman`, asked on channels of its connection. A `docker`
    /// that is Podman is `podman` (SSH-400).
    pub async fn host_containers(&self, key: &ConnectionKey, interaction: Arc<dyn Interaction>)
        -> Result<HostContainers, ContainerError>;
    /// Start, stop or restart a container; the window has asked the person first.
    pub async fn container_action(&self, key: &ConnectionKey, engine: ContainerEngine,
        name: &str, action: ContainerAction, interaction: Arc<dyn Interaction>)
        -> Result<(), ContainerError>;
    /// A session in a container of the host: its shell or its followed logs (SSH-94).
    pub fn open_container(&self, key: &ConnectionKey, target: ContainerTarget,
        size: TerminalSize, interaction: Arc<dyn Interaction>)
        -> Result<SessionId, ContainerError>;
    /// This machine's own `docker`, else `podman` (SSH-98, CONT-13), from a list of
    /// arguments; `NoEngine` where neither is found.
    pub async fn local_containers(&self, engines: &LocalEngines)
        -> Result<HostContainers, ContainerError>;
    pub async fn local_container_action(&self, engines: &LocalEngines,
        engine: ContainerEngine, name: &str, action: ContainerAction)
        -> Result<(), ContainerError>;
    /// A local container's shell or logs, as a `SessionKind::Local` session behind a
    /// pseudo-terminal: the same arguments as the host's command, as a list.
    pub fn open_local_container(&self, engines: &LocalEngines, target: ContainerTarget,
        size: TerminalSize) -> Result<SessionId, ContainerError>;
}
```

- **This machine's engines** (`LocalEngines { path, env }`, SSH-98): by default this process's
  `PATH` and environment, so the person's Docker context or `DOCKER_HOST` is used as their
  own terminal would. The engine is found with `tools::find_program_on` (with `PATHEXT` on
  Windows) and run by its full path, each argument one, never a shell; on Windows with no
  console window of its own. A test gives its own daemon here and never reaches the machine's.
  `LocalEngines::installed()` names the engine found on that `PATH` without running it, or
  `None`: the window shows nothing of this machine's containers then (SSH-183).

- **A container session** (`SessionKind::ContainerShell`, `ContainerLogs`) is the host's
  connection with its program made the engine's: `docker exec -it <name> sh -c '…'` (the first
  of `bash` and `sh` the image has) or `docker logs --follow --tail 500 <name>`, on an exec
  channel with a PTY of the host's connection. The script puts `SPELAION_SESSION=<number>.<its
  process id>.` in the shell's environment. It has the usual lifecycle, views, buffer,
  resize, session log and input. The host's own `[session]` options (environment, agent and
  X11 forwarding) are not used for it. Reconnecting opens the same container again.
- **Closing a shell's session ends its shell** (SSH-349), in a container or a pod, of a host or of
  this machine: an engine leaves it running when its client goes. `Core::close` returns at once,
  as ever; then the core runs a fixed script in the container, `<engine> exec <name> sh -c '…' sh
  <number>`, that sends HUP to the process whose environment carries that number and its own id,
  and to no other. The number is the core's, new for each life of the session. When it finds no
  shell it is run again every 250 ms: the engine of a session closed as it opens may start the
  shell after the script looked. It is sent on the
  connection the session has, never on a new one, and that connection stays until it is done, for
  5 s at most; what came of it is a line of the connection log. Nothing is sent for a shell that
  ended by itself, a connection lost, or followed logs, whose program ends with its channel.
  `Core::end_container_shells(limit)` closes every such session and waits for all of them to
  end, those of sessions just closed included, for `limit` in all: an adapter calls it as it
  quits, for an installer that ends it too.
- **While an update is installed** (SSH-423, SSH-424): `Core::under_way()` lists what would end
  with the app, each a `Work` with a number never used again: the live sessions (a `LifeId`: each time
  one starts to connect is a life of its own), the transfers queued, running or paused and the runs
  not over (a `StartId`: one tried again is another), the forwards opening or listening, a tool's and
  a session's own among them, the files open for editing, the short changes (`Change`, SSH-429: a
  public key being installed, a startup file being added to, a container being started, stopped or
  restarted, a folder being deleted) and the X server the app started. `Core::hold_new_work()` stops
  anything more from starting until the `HeldWork` it gives is dropped: a session of any kind that
  opens or connects again fails at once with `FailureKind::UpdateInstalling` and reaches nothing, a
  transfer added or tried again with `TransferFailure::UpdateInstalling`, and a forward, a run, an
  edit or a short change is refused with the `UpdateInstalling` of its own error (the X server, with
  a text). A session's own forward, and the X server it needs, still start, as their session was
  live before: `Work::came_with` gives its life, and whoever was told of that session was told of
  them. `HeldWork::under_way()` is what was already going on, read once nothing more can start, so
  that nothing starts unseen between the last question to the person and the end of the app; all of
  it goes on meanwhile. Not in the list: a file panel's other operations, each one request to the
  server, and what agents have under way, in processes of their own (SSH-428): that is
  `agents_work::AgentsWork` over the personal folder, for the app on Windows, whose installer closes
  them. `under_way()` says whether there is some; `hold()` lets no call of an agent start until the
  `AgentsHeld` it gives is dropped, with `under_way()` of its own, read once none can start, or
  answers `None` when one was starting and did not end doing so. `installer_starts()` keeps calls out
  after the app has ended, for two minutes at most, and `installer_is_over()` lets them in again. A call refused then has the
  `UpdateInstalling` of `AgentError` and its audit entry.
- **A container saved as a connection** (SSH-96, CONT-6): a server whose file has
  `[container]` resolves with `ResolvedConnection::container` (`SavedContainer { engine,
  find: Name | Label { key, value }, session }`, every text allowlisted by the configuration).
  `Core::open` opens it like any server; once its connection is up, the session lists the
  host's containers with the fixed listing (`find_saved`, on a channel of the same
  connection) and picks the one it names here, so no name or label ever reaches a command line.
  Exactly one match opens as a container session (`in_container`); none, or several, is
  `SessionState::Failed` with `FailureKind::SavedContainer`, whose `SavedContainerProblem`
  names the engine, what it looked for (`SavedContainerBy`) and the containers there are, for
  the window to word (SSH-178). The session keeps the
  server's name and kind. Reconnecting looks it up again.
- When its program ends, the core asks the engine whether the container still runs (`inspect
  --format '{{.State.Running}}'`, on a channel of the same connection). If not, or if the
  engine no longer has it, the session is `Disconnected` with
  `DisconnectReason::ContainerEnded`; otherwise `Ended`, as for a shell.

- `HostContainers` is an answer in every case: `Listed { engine, containers }`, `NoEngine`
  (neither is on the account's `PATH`), or `NotAllowed { engine, message }` (the engine refused
  this account, in its own words). `ContainerError` is for a host not reached, a server that
  takes no more sessions, an engine that failed, and a name refused.
- Every command is ADR-022's parts 1 to 3: a fixed program and verb, fixed options, and a name
  that `container_name` accepted (`[a-zA-Z0-9][a-zA-Z0-9_.-]*`, at most 128), written bare. A
  name it refuses is `InvalidName`, and nothing is sent. No probe of the shell is needed.
- What the engine says is read from its JSON: Docker's `--format '{{json .}}'`, one value per
  line; Podman's `--format json`, one array. Never its table.
- **A `docker` that is Podman** (Fedora's and RHEL's `podman-docker`, SSH-400) is known by its
  listing, whose lines have `Id` where Docker's have `ID`: `podman` is asked next, and `engine`
  is `Podman`. The same goes for this machine's, an agent's listing and a saved container, also
  one that names `docker`. With no `podman` on the `PATH` it is an error that says so.
- The channels are on the host's shared connection (ADR-021), its shell's port, asking as a
  session would in the window that called.

### Kubernetes

In code: `spelaionssh_core::kube::{Kubectl, KubeError, Namespace, NamespacePhase, Workload,
WorkloadKind, Pod, PodPhase, Container, ContainerState, PodTarget, OpenAllError}`,
`Core::open_pod_on_host`, `Core::open_pods_grouped`, `Core::open_local_pod`,
`Core::open_local_pods_grouped` and the settings' `spelaionssh_config::KubernetesSettings`
(CONT-7, SSH-99, SSH-101, ADR-015).

```rust
impl Kubectl {
    pub fn from_settings(settings: &KubernetesSettings) -> Result<Self, KubeError>;
    /// The host's own kubectl, on its connection (CONT-10, SSH-104).
    pub fn on_host(core: &Core, key: ConnectionKey, interaction: Arc<dyn Interaction>) -> Self;
    pub async fn contexts(&self) -> Result<Vec<String>, KubeError>;
    pub async fn namespaces(&self, context: &str) -> Result<Vec<Namespace>, KubeError>;
    pub async fn workloads(&self, context: &str, namespace: &str) -> Result<Vec<Workload>, KubeError>;
    pub async fn pods(&self, context: &str, namespace: &str,
        selector: Option<&BTreeMap<String, String>>) -> Result<Vec<Pod>, KubeError>;
    pub async fn pods_of(&self, context: &str, namespace: &str, workload: &Workload)
        -> Result<Vec<Pod>, KubeError>;
    /// The program of a pod's session through the person's own kubectl (SSH-101); `Failed`
    /// for a host's.
    pub fn local_program(&self, target: &PodTarget) -> Result<LocalProgram, KubeError>;
}

impl Core {
    /// A session in a pod's container through the host's kubectl: its shell or its followed
    /// logs (CONT-10, SSH-104).
    pub fn open_pod_on_host(&self, key: &ConnectionKey, target: PodTarget,
        size: TerminalSize, interaction: Arc<dyn Interaction>) -> Result<SessionId, KubeError>;
    /// A session in each of `targets` through the host's kubectl, all in one new input group
    /// (SSH-100, CONT-8, ADR-009): a workload's pods, in the order of `targets`.
    pub fn open_pods_grouped(&self, key: &ConnectionKey, targets: Vec<PodTarget>,
        size: TerminalSize, joining: Joining, interaction: Arc<dyn Interaction>)
        -> Result<(GroupId, Vec<SessionId>), OpenAllError>;
    /// The same two through the person's own kubectl, as sessions on this machine (SSH-101).
    pub fn open_local_pod(&self, kubectl: &Kubectl, target: PodTarget, size: TerminalSize)
        -> Result<SessionId, KubeError>;
    pub fn open_local_pods_grouped(&self, kubectl: &Kubectl, targets: Vec<PodTarget>,
        size: TerminalSize) -> Result<(GroupId, Vec<SessionId>), OpenAllError>;
}
```

- **The program and the kubeconfig come only from the settings' `[kubernetes]`.** The program
  is found with `tools::find_program` (`PATHEXT` on Windows). A kubeconfig named is passed as
  `--kubeconfig=` and as `KUBECONFIG`; with none, `kubectl` reads its own default.
- **Listings are only `config get-contexts` and `get`**, each with `--context=` (contexts
  excepted), `--output=json` and a request timeout, within `kube::LIMIT`. Besides them only
  `port-forward` (see Forwards) and, on a host, a pod session's `exec` and `logs` run. Nothing
  changes the current context or writes a kubeconfig.
- **Names are checked before anything runs** (`BadName`): a context that starts with `-` or
  holds a control character, a namespace that is not a DNS label, a selector's key or value
  that is not a label's. Each goes as one `--flag=value` argument.
- **On a host** (`on_host`), the same listings run the host's `kubectl` on an exec channel of
  its shared connection, through its whole route, with the host's own kubeconfig (no
  `--kubeconfig`). The command is ADR-022's: the fixed program `kubectl`, fixed options, and
  checked names written bare; any argument holding something other than letters, digits and
  `_ . / : @ = , -` is `BadName` before the host is asked. Exit status 127 is `NotInstalled`;
  a host not reached is `HostUnavailable`.
- **A pod session on a host** (`open_pod_on_host`, `PodTarget { context, namespace, pod,
  container, session }`) is a container session (above) whose program is the host's
  `kubectl exec -it --context=… --namespace=… <pod> [--container=…] -- sh -c '…'` (the same
  script) or `kubectl logs --follow --tail=500 …`, every name checked as above before anything
  is sent (`BadName`). Its kind is `ContainerShell` or `ContainerLogs`, its name `<pod>` or
  `<pod>/<container>`. What the host's account may not do is `kubectl`'s message in the
  session, which then ends. When its program ends the core asks `kubectl get pod … --output=
  jsonpath={.status.phase}{.metadata.deletionTimestamp}`: anything but `Running` (a pod gone,
  finished or being deleted) is `ContainerEnded`. Reconnecting opens the same pod again.
- **A workload's pods together** (`open_pods_grouped`, SSH-100): every target's names are
  checked, and the host's connection resolved, before any session opens; a guarded (production)
  host with `Joining::NotAsked` is `OpenAllError::Group(GroupError::MustAsk)` and opens nothing,
  as is an empty list (`NoPods`) or a bad name (`Kube(BadName)`). Each pod then opens as
  `open_pod_on_host` does and joins the group the first one made; when one fails, every session
  already opened is closed and nothing is left in a group. A pod that ends shows it in its own
  session (`ContainerEnded`), stays in the group (skipped while not connected) and is never
  replaced.
- **A pod session through the person's own `kubectl`** (`open_local_pod`,
  `open_local_pods_grouped`, SSH-101) is a session of a program on this machine
  (`open_local`): the settings' program run from a list of arguments, `exec -it --context=…
  --namespace=… [--container=…] <pod> -- sh -c '…'` (the same script) or `logs --follow
  --tail=500 …`, with the settings' kubeconfig as `--kubeconfig=` and `KUBECONFIG`. Every name
  is checked as above before anything runs (`BadName`), for every target before any session
  opens; a program that cannot start is `NotInstalled`. A local group is never guarded: no
  connection has an environment type.
- **A cluster entry** (SSH-102, CONT-11): `Core::resolve_cluster(key)` gives the configuration's
  `ResolvedCluster` (below); `Kubectl::for_cluster(core, cluster, settings, interaction)` is
  the `kubectl` of the server it names (`on_host`), else the person's (`from_settings`), never
  anything of the entry's file; `Kubectl::cluster_pods(cluster)` lists the pods it means, in
  its context and namespace: all, those of its selector, or its workload's (`NoWorkload` when
  the namespace has none of that kind and name). `onboarding::cluster_missing_values` and
  `give_cluster_values` (`Core::cluster_missing_values`, `give_cluster_values`) ask and save an
  entry's missing `${user.*}` variables, as a server's are (TEAM-8, SSH-199).
- **States, with `kubectl`'s own words:** `NotInstalled`, `Unauthorized`, `Forbidden`,
  `Unreachable`, `TimedOut`, `HostUnavailable`, `Failed`, `Unreadable`. A listing is run when asked for, never
  polled.

## Forwards

In code: `spelaionssh_core::forwards::{Forwards, Forward, ForwardState, ForwardId, ForwardEvent,
ForwardSummary, ForwardOwner, KubeTarget}`, `Core::open_forward(key, forward, interaction)` and
`Core::forwards()` (FWD-1 to FWD-3, SSH-67); `kube::Kubectl::port_forward` (CONT-9, SSH-103); in
the transport `Connection::forward_remote` and `RemoteForward`.

- **A forward is a job of the core** with one lifecycle: `Opening`, `Listening { port }`,
  `Failed { message }`, `Stopped`. `Forwards` lists them, says each change (`subscribe`), stops
  one and clears the finished ones.
- **On the server's connection**, the one its sessions use, or one the route actor holds open
  for it with no terminal (a hold takes no session slot; ADR-021). Its `direct-tcpip` channels
  are not sessions.
- **Local and dynamic forwards listen on `127.0.0.1` only.** A dynamic one is a SOCKS5 proxy (no
  authentication, `CONNECT` to an address or a name the server resolves). A remote one asks the
  server to listen on its own `localhost` and connects what arrives to its target from this
  machine.
- **Nothing reopens on its own**: a forward whose connection ends is `Failed`, with why.
- **Whose it is:** `ForwardSummary::owner` is `ForwardOwner::Connection(key)` for a server's, or
  `ForwardOwner::Cluster { context }` for a Kubernetes one.
- **A Kubernetes forward** (`Forward::Kubernetes`) is `kubectl port-forward --address=127.0.0.1`
  to a pod or a service, with the context, namespace and target checked first as every
  Kubernetes name is. It is `Listening` once `kubectl` says where. When `kubectl` exits (its pod
  went, the cluster closed it) it is `Failed` with `kubectl`'s message, and is not started
  again; stopping it kills `kubectl`.

## External tools

In code: `spelaionssh_config::{ToolDefinition, ToolUse, ToolScheme, ResolvedTool, OwnTool}`,
`ResolvedConnection::tools`, `read_own_tools` and `save_own_tools`. In the core,
`spelaionssh_core::tools::{Tools, ToolId, ToolState, ToolEvent, ToolSummary, ToolAvailability,
tool_availability}`, `Core::start_tool(key, name, interaction)` and `Core::tools()` (CONN-8,
ADR-018, SSH-127, SSH-128).

- **Only the person starts a tool.** No agent, no MCP call and no reconnect reaches
  `start_tool`.
- **A tool's definition comes only from the person's `ssh/tools.toml` or the app's own**
  (`ResolvedTool::definition`; `None` is "not set up", a state to show). A server's file names
  tools and ports, never programs.
- **Refused before anything starts, saying why:** an unknown tool, one not set up, a program not
  on this machine. On Windows a program is found only with an extension of `PATHEXT`
  (ADR-015's finding).
- **Arguments:** `tools::tool_arguments` fills the placeholders inside each argument. It refuses
  a value that would make an argument an option, and a value with a control character. The
  program starts from that list, with no shell.
- **Whether it can start here:** `tools::tool_availability(definition)` is `Ready`, `NotSetUp`
  (no tool of that name) or `ProgramMissing { program }`, the lookup `start_tool` makes: the
  window shows it beside the tool and never hides one (SSH-128).
- **A web page:** `ResolvedTool::scheme` (`http` unless the server says `https`) and `path`
  (checked by `web_path_problem`, `/` when absent) fill `{scheme}` and `{path}`; over `https` a
  tool whose own port is 80 takes 443.
- **The person's own tools** are read and written with `read_own_tools` and `save_own_tools`
  (`OwnTool`), in the personal folder only, checked as loading checks them; a file that does not
  load is never overwritten.
- **One lifecycle:** `Starting`, `Running { forward }`, `Ended { code }`, `Failed { message }`.
  With a route, the forward (`127.0.0.1`, a free port, a stream through the route's jump
  servers to the server's port) is listed in `Forwards` and closes when the program ends, or
  when the person stops it if the tool detaches.

### Before connecting

In code: `ResolvedConnection::before_connect` (`ResolvedBeforeConnect { name, definition }`),
`spelaionssh_config::{before_connect_allowed, allow_before_connect, BEFORE_CONNECT_FILE}`,
`ConnectStage::BeforeConnect { tool }`, `FailureKind::BeforeConnect`, and
`Interaction::confirm_tool_before_connecting(&ToolBeforeConnecting)` (default no), asked as the
prompt `Question::ToolBeforeConnecting` (SSH-129).

- **Only the person's own tool runs:** `definition` comes only from their `ssh/tools.toml`,
  never from a tool the app brings; `None` fails the session saying so.
- **A team server's first use asks the person,** through the session's interaction, before the
  tool runs. Only a yes is kept, in the personal folder, by the folder's root and the tool's
  name; an interaction that does not override the method (the command line, the MCP server)
  says no.
- **The session's actor runs it** as the first stage of connecting, when its route has no
  connection up (`Routes::is_up`), to its end, within the tool's `time_limit`, from its list of
  arguments with no shell. A failure, a time out or a program that does not start is
  `Failed { stage: BeforeConnect, kind: BeforeConnect }` and no route is opened. Its output goes
  to the views and the copy of the screen, and never to the session's log. Closing the session
  kills it.
- **Every other route runs it in the route's actor** (SSH-180), before each connection opens,
  as the request's `BeforeRun` says: `Runs { personal }` for what the person started (the
  explorer and its transfers, a forward, a container's channel, a command), `Ran` when the
  session ran it just now, `Never` for an agent's call (such a route is not opened). A
  connection already up never runs it. A failure is `Unavailable::BeforeConnect`, shown as
  `before_connect::Stopped::described()` (the English message and the last 2 KiB of the
  output) in `FilesError::Unavailable`, `ForwardState::Failed` or `ContainerError`. A tool
  started on the server (`tools::run`) runs it first with `before_connect::prepare`, and a
  failure is `ToolState::Failed` with the same text.
- **A connection test runs it too** (`check::begin`, SSH-441), as its first step (`CheckPart::Tool`),
  asking as a session would. A failure or a no is that step's (`CheckOutcome::Failed`), and nothing
  after it is tried, the profile's program included.
- **Agents:** `agent_call` refuses a server with `before_connect` (`AgentError::
  RunsBeforeConnecting`), audited like any refusal.

#### A network profile's program

In code: `ResolvedRoute::before` (`ResolvedProfileProgram { profile, written, program, args,
time_limit }`), `ConnectStage::ProfileProgram { profile, program }`, `FailureKind::ProfileProgram
{ profile, program, problem }`, `CheckPart::Program` and `ReviewFlag::RunsProfileProgram` (ADR-046,
SSH-405).

- **The configuration says whether it may run.** `ResolvedRoute::before` is only there when the
  profile and the server are both the person's own. The other cases do not resolve:
  `RouteProblem::{ProgramBeforeInTeamFolder, ProgramBeforeForTeamServer}`. What the variables leave
  is checked again (`ProgramBeforeReplaced`).
- **The route's actor runs it**, after the server's own tool and before the first connection of the
  route: not while one that serves is up. Only for `Asker::Person` with `BeforeRun::Runs` or `Ran`;
  anything else is `Unavailable::BeforeConnect` with `BeforeConnectProblem::OnlyWhenStarted`. The
  routes no actor opens run it themselves: a Telnet device's session, a connection test and a
  started tool.
- **One run at a time for each profile** (`Routes::profile_programs`). Who asked before a run ended
  shares its result (`ProfilePrograms::ask`, `Asked::run`; ADR-047): a request of a route asks when it
  is made, not when the actor takes it, and asks again after the server's own tool if that ran for it.
- **The route's passwords are read after both** (ADR-047), by who runs them. For a route's actor the
  request carries `RouteToOpen::Unread`, whose reader (`SecretsReader`) is used once they have ended
  well; a failure is `Unavailable::NotRead`, shown as when they are read before. A route with nothing
  to run first carries `RouteToOpen::Ready`.
- **What it or a password's command wrote is in no `Debug`:** the texts that may hold it are a `Said`,
  which prints there only the app's own sentence (`CheckStep::said`, `Unreached`, a session's
  `Failure`, `ForwardState::Failed`, `ToolState::Failed`, `SecretFailure::Program`).
- **On Unix it has no terminal:** it leads a session of its own.
- **It and what it starts are one:** they are stopped together at the time limit, and when the future
  is dropped. Not what it set apart from itself on purpose (`setsid`, `CREATE_BREAKAWAY_FROM_JOB`):
  `TimedOut` says that it may still be running, and so does `NotStopped` of all of it. The server's
  tool runs through the same code.
- **Agents:** every gate resolves through `agents::resolved`, which refuses such a server
  (`AgentError::ProfileRunsProgram`) without naming the program, also when it is refused to the
  person with a reason that names it.

## Secrets

- The configuration gives a `SecretRef`; the core reads it when connecting, into a `Secret`,
  and hands it to the transport inside the `RouteSpec` (`route::plan`). Nothing else holds
  it, and it is dropped when the route is up.
- `SecretRef::Keychain` is the entry the configuration named (`ssh~/<id>/password` for a
  personal server's own), in the brand's keychain service `Spelaion` (`spelaionssh_core::secrets`).
  A team folder's is `repo:<folder>//…` or `ssh-repo:<folder>//…`, named as SpelaionDB names them
  (ADR-042). The core reads, asks for and deletes one only through its `entries.rs`, which also
  looks under the older names that `spelaionssh_config::old_entries(personal, entry)` gives: only
  those that no other folder can have written. A value found under one is moved when it is read.
  An empty entry is asked through `Interaction::ask_password` with `can_remember`, and the
  transport calls `Interaction::remember_password` only once the server accepted the password;
  the core writes it and reads it back. A write not kept is `CoreEvent::SecretNotSaved`.
- `SecretRef::Prompt` is asked through the session's `Interaction`, except where ADR-025 keeps
  what was typed: a password typed at a hop's prompt and accepted is kept in the core's memory
  (`spelaionssh_core::TypedPasswords`, one per core) for that hop of that saved entry (its
  `ConnectionKey`, the hop, its user and host), and answers that hop's prompt on another
  connection of the entry that the person opens (the route actor's `ServingTyped`, for
  `Asker::Person` on a key that is not `is_quick`). The transport asks for it with
  `Interaction::typed_password`, tells `typed_password_accepted` and `forget_typed_password`
  (a refusal); every other interaction answers none. It is forgotten when the last connection it
  logged in ends, on "Lock keys" (`TypedPasswords::forget_all`), and when refused; the keys
  page sees only `TypedPasswords::by_server` (names and counts). Never a keyboard-interactive
  answer, a route's own password, an agent's, the app's own work or a quick connection.
- `SecretRef::Command` and `OnePassword` run a program: only from the personal layer, which
  the configuration has already checked before giving the reference; a team folder's file
  never chooses a program to run, trusted or not.
- `spelaionssh_core::transfer` (ADR-023) is the only code that puts a secret's value in a file,
  and only encrypted with the person's passphrase, for an import that puts it back into a
  keychain. The configuration gives it texts (`personal_items`, `check_item`, `write_item`),
  never a value.
- A `Secret` is not serializable and prints as `***`. No error message, log line, audit
  entry, event or MCP result holds one; a test in each of those places says so.
- A `Secret` is wiped (`zeroize`) when dropped, each clone too. A buffer built from one (a
  proxy's handshake, the line written to `sudo`, a password program's output) is a
  `Zeroizing` buffer sized before it is filled, so growing it leaves no copy behind. What is
  handed to russh or the keychain is theirs: those copies are not ours to wipe.

## Store and MCP

In code: `spelaionssh_store::{Store, StoreError, ConnectionRef, RecentConnection,
SCHEMA_VERSION, FILE_NAME}`, and the audit (SSH-60): `Store::append_audit`, `Store::audit`,
`AuditEntry` (with the `proposal` it is about, ADR-035, and the `session` and `duration` of an
agent's call, SSH-301), `AuditRecord` (with what went, for the record of a clearing),
`AuditAction`, `AuditOutcome`; its clearing (SSH-317, ADR-038): `Store::audit_clearable` counts
what would go (`AuditClearable`: an `AuditCleared` and the last sequence counted) and
`Store::clear_audit(up_to, record)` deletes up to it and writes the record; the proposals (SSH-275): `Store::add_proposal`, `Store::proposals`,
`Store::proposal`, `Store::answer_proposal`, `Store::proposal_origin`,
`Store::proposal_origins` (every mark, for the tree, SSH-276) and
`Store::clear_proposal_origin`, with `ProposalId`, `ProposalState`, `NewProposal`,
`ProposalAdded`, `ProposalAnswer`, `ProposalAnswered`, `StoredProposal`, `ProposalOrigin`;
`Store::audit_query(AuditQuery)`
reads the latest entries of one connection, tool or outcome (SSH-64), or whose text holds
`search` (its wildcards literal), or that are of one `session`, older than the entry
`older_than` names (SSH-261: a page's cursor, stable while another process appends);
`Store::audit_page` gives with them how many the filters keep in all (`AuditPage`), and
`Store::audit_sessions` the runs of the MCP server (`AuditSession`, SSH-301). The workspace to restore (SSH-46):
`Store::save_workspace` (whole, every time), `Store::workspace`, `Store::begin_run` (how the
previous run ended: `PreviousRun::{None, Ended, CutShort}`) and `Store::end_run`, with
`Workspace`, `SavedWindow` (with `FilesPanel`, the sizes of the window's files panel, SSH-266),
`SavedTab`, `SavedLayout`, `SharedLayout`, `SavedPane` and `SplitDirection`. The app reaches them only through `spelaionssh_core::workspace`:
`Workspaces::{open, start, save, end}`, and the rule `reopen(previous, asked)`, which says
`Reopen::Connect` only when the person asked for it (`tabs.reopen_sessions`) and the last run
ended; after a crash every restored tab waits for the person. The servers at hand (SSH-137,
CONN-9): `Store::{record_opened, recent, pin, unpin, pinned, moved, all_moved, forget, forget_all}`, reached by the app
only through `spelaionssh_core::at_hand`: `AtHand::{open, list, opened, pin, unpin, moved,
forget}`, whose `AtHandList` holds the pinned keys in the order they were pinned, then at most
`RECENT_SHOWN` recent keys that are not pinned. Only keys: whether one still names a server,
and whether a team folder's server may be used, is decided when it opens, as from the tree. The
app records a session the person opened (`open_session`), and the move and deletion of a server,
or of every server of a folder at once.

**A folder of the tree** (SSH-304, CONN-6) is `spelaionssh_config::TreeFolder`: a layer and a path
under its `servers/`. `Config::{folder_contents, folder_defaults, save_folder_defaults,
create_folder}` read and write one; renaming, moving, duplicating and deleting one is asked of
`Core::{rename_folder, move_folder, duplicate_folder, delete_folder}`, never of `Config` by an
adapter, because the core refuses while a server in it is in use and takes the saved passwords
along. They answer `FolderChanged`: each server's old and new key, the servers agents no longer
reach, those whose password did not move, and the paths where the keychain may still hold one that
is not of the server there. `duplicate_folder` answers the copy and what was removed from its
servers' paths, and `delete_folder` its servers and those whose password the keychain may still
hold. A refusal changes nothing.

**One server** (SSH-314) is moved and deleted by the same rules, asked of
`Core::{move_server, delete_server}`, never of `Config` by an adapter. `move_server` answers
`ServerChanged`, with the same as `FolderChanged`; `delete_server` answers the server when the
keychain did not remove its password. A move is refused while something of the server is open, and
both while a cluster that cannot follow is reached through it.

- `spelaionssh-store` offers typed functions; no SQL leaves it. Audit entries are appended,
  never changed, and deleted only all at once by the person's clearing; an agent's call is written before its result is returned.
- `spelaionssh-mcp` drives the core like any adapter, with `NonInteractive`. A command an
  agent runs has its own channel and no view; its input is `InputOrigin::Agent`.
- **Every call of an agent goes through `spelaionssh_core::agents`** (SSH-60):
  `Core::agent_connections(audit, client)` lists only what `ssh/agents.toml` lets agents see;
  `Core::agent_call(audit, AgentCall, run)` checks that the server is visible and the call's
  `Capability` is on, resolves the connection through the configuration's gate, runs `run`,
  and appends the `AuditEntry` (a refusal's too) before returning. When the entry cannot be
  written, the result is dropped (`AgentError::NotAudited`). An adapter never checks access
  itself and never writes the audit itself; `AuditLog` is implemented for `Store`.
- The table refuses, from any program, an update of an audit entry, an insert over one, and a
  delete of one with no later record of a clearing; the record of a clearing is never deleted
  (ADR-038).
- **Only the app clears the audit** (SSH-317, ADR-038): `Core::agent_audit_clearable` says how
  many calls there are, from when to when and the last one counted, and
  `Core::clear_agent_audit(up_to)` deletes up to that one and leaves an
  `AuditAction::ClearAudit` entry by `PERSON`, both or neither; `None` when nothing was left. The
  MCP server and the CLI never call them. That entry is of no session and is not a call:
  `AuditQuery::calls_only` leaves it out.
- `Core::agent_run_command(audit, client, key, command, CommandLimits, Withdrawal)` (SSH-61) runs a
  command for an agent through `agent_call`: its own channel, no PTY, no input, never asking
  (`NonInteractive`, and a server out of sessions refuses at once). `spelaionssh-mcp` turns
  its `CommandOutput` into a tool result, marked as data.
- `Core::agent_list_directory`, `agent_read_file` and `agent_write_file` (SSH-63; the last with
  a `Withdrawal` too) do the same for files, each under its capability, with `FileLimits`; a file's content is `FileContent::Text`
  or `Binary`, never guessed further.
- **Containers and pods for agents** (SSH-106, CONT-12, `agents_inside.rs`):
  `Core::agent_containers`, `agent_run_in_container`, `agent_read_container_file` and
  `agent_write_container_file` take a host's `ConnectionKey`; `agent_pods`, `agent_run_in_pod`,
  `agent_read_pod_file` and `agent_write_pod_file` take a `ClusterKey` and the person's
  `KubernetesSettings`. Each is gated by `ssh/agents.toml`'s `AgentTarget::Containers` or
  `AgentTarget::Cluster` (never the server's own access), resolves the host (or the cluster
  entry and its server) through the configuration's gate, refuses a host with a tool before
  connecting, and audits through `Core::agent_audited` with `AuditEntry::inside` (the container
  or pod) and, for a cluster, `AuditEntry::cluster` instead of `connection`. A pod call first
  checks that the pod is one of those the entry means now. Inside, everything runs the
  container's `sh`: a command is written to its input (the host's line is ADR-022's fixed
  program, options and bare names: `docker exec -i <name> sh`, `kubectl exec -i --context=…
  --namespace=… <pod> [--container=…] -- sh`); a file is read or written by a fixed script with
  its path quoted after the probe of the host's shell; the person's own `kubectl` gets the same
  words as a list of arguments. A failure is audited in the core's words only
  (`agents::Failure`): what an engine, `kubectl` or the container printed goes to the agent,
  never to the audit.
- **Agents' shells of their own** (SSH-216, ADR-028, `agent_shells.rs`):
  `Core::agent_open_shell(audit, client, key)` (a `ShellOpened` with its `ShellId`, `shell-N`),
  `agent_send_input(audit, client, shell, text, keys, Withdrawal)` (`InputSent`), `agent_read_screen(audit,
  client, shell, WaitFor, timeout)` (`ScreenRead`: the 40 lines, the cursor, the alternate
  screen and how the wait ended, `Waited`) and `agent_close_shell(audit, client, shell)`, each
  audited through `Core::agent_audited` under `Capability::InteractiveShells` (closing needs
  none). The shells live in the core's own `AgentShells`, never in the directory of sessions:
  no `SessionId`, no view, no input group. A shell is a channel of the agent's kept connection
  (`agent_channel`) with `request_pty(TERMINAL, COLUMNS, ROWS)` and `shell()`, nothing else; its
  driver holds the route's lease, so the connection's idle time starts once its last shell has
  closed. A shell keeps the `ResolvedConnection` it was opened on: at each `agent_send_input` and
  `agent_read_screen`, before anyone is asked, one that now leads elsewhere, by another way or as
  another login closes it, and the call is `AgentError::ShellEnded` (SSH-325). `ShellLimits` bounds them (2 per server, 4 in all, 10 minutes idle,
  `Core::set_agent_shell_limits`). Input is checked by the core (`Key`, no control character in
  text but a newline or a tab) before anything is sent, and the audit keeps a line of text only
  when it came back on the screen where it was typed. `AgentAccess::interactive_shells` is a
  server's alone: `Core::change_agent_access` refuses it for containers and clusters
  (`AgentAccessError::ShellsOnAServerOnly`), and the config's writer never writes it there.
- **What holds for every agent** (SSH-318, ADR-039): `AgentRules` (`read_only`,
  `approve_every_write`, `approval_wait_seconds` within `APPROVAL_WAIT_SECONDS`, and
  `approval_notice`, which only the app reads) is `Config::agent_rules`, at the top of the person's `ssh/agents.toml`, and
  `AgentServers::rules`. Every call of an agent, on a server, in a container or in a pod, passes
  one function of `agents.rs`, `every_agent`, before what it names is looked at: with `read_only`
  one that runs, writes, opens a shell or uses one is `AgentError::ReadOnly`, and otherwise it
  says whether the person approves it first and how long it waits. `Core::set_agent_rule(AgentRule,
  GuardedConfirmation)` writes one, and needs `GivenTwice` when turning one off loosens a guarded
  server, its containers or a guarded cluster; no tool of the MCP server calls it.
  `Core::agent_visible` gives the rules with what is left of each access, and the listings say
  them in a second text block, the rows staying alone in the first.
- **Approval in the app** (SSH-217, ADR-034, `spelaionssh_core::approval`): on a server whose
  `AgentAccess::approve_in_app` is on (a server's alone: `Core::change_agent_access`
  refuses it elsewhere with `AgentAccessError::ApprovalOnAServerOnly`, and turning it off on a
  guarded server needs `GivenTwice`), or everywhere with `AgentRules::approve_every_write`,
  `agent_run_command`, `agent_write_file`, `agent_send_input` and their like in containers and
  pods (`agent_run_in_container`, `agent_write_container_file`, `agent_run_in_pod`,
  `agent_write_pod_file`) ask before they run, in the core: one question at a time per server,
  its containers included, and per cluster entry, and `MOST_WAITING` (5) in all, counted by the
  endpoint. An `ApprovalRequest` (its random `ApprovalId`, the `ApprovalTarget`: a server, a
  container of one or a pod of a cluster entry, each with its name; the
  client, and the `ApprovalCall`: the command, the path and size, or the text, keys and the
  shell's screen) is sent to the app's endpoint with how long it waits, the file's
  `approval_wait_seconds` (`Core::set_approval_limits` for tests); `time_left()` is what is left. The adapter passes a `Withdrawal`
  (`Withdrawal::when(future)` ends when the client gives the call up; `Withdrawal::never()`
  for a caller with no client), and a call withdrawn, refused, unanswered or with no app is
  `AgentError::NotApproved { id, why }`, nothing run. Once approved, the call passes its gate
  again over the files as they are then (`Core::agent_check_again`, with `Config::load_now`),
  and is `AgentError::ChangedSinceAsked`, nothing run, when the gate refuses it or gives another
  server, container or cluster entry than the one asked about (ADR-039). The request and the answer are one
  `AuditAction::ApproveInApp` entry, written before the call's own. The app's side is
  `ApprovalEndpoint::open(personal)` (with its `ApprovalNotices`: `ApprovalNotice::Asked` and
  `Ended` with `ApprovalEnded`), `waiting()` and `answer(id, ApprovalAnswer)` (`NotWaiting`
  when the question ended), and `Core::refuse_and_make_read_only(endpoint, id)`, which refuses
  first and then writes `read_only`; `EndpointError::Taken` when another program holds the address
  (`EndpointAddress::of(personal)`: a named pipe on Windows, `ssh/approval.sock` elsewhere).
  The wire, the key in `ssh/approval.key` and the proofs are the core's alone: the app shows
  the request and passes the answer, and decides nothing.
- **Agents propose connections; only the person adds them** (SSH-275, ADR-035, MCP-9):
  `Core::agent_propose_connections(store, client, items)` gives a `ProposalReceipt` or an
  `AgentError` (`ProposingOff`, `TooManyProposed`, `TooManyWaiting`), audited with the proposal
  in one transaction. The app's side: `Core::waiting_proposals`, `Core::proposal_review(store,
  id, destination)` (a `ProposalToReview` around the config crate's `ProposalReview`, its
  `ReviewedConnection`s with `ReviewFlag`s), `Core::accept_proposal(store, id, destination,
  ticked)` (`ProposalAccepted`, each connection not added with a typed `NotAdded`: kept, or
  the import's `ImportWriteError`, for the app to word in each language),
  `Core::refuse_proposal`, `Core::proposal_origin` and
  `Core::clear_proposal_origin`; `Core::set_propose_connections` writes the switch. The
  store's `ProposalState` (waiting, accepted, refused) is the lifecycle, changed only by
  `Store::answer_proposal`. The app reaches them through `spelaionssh_core::proposals::Proposals`
  (SSH-276), the core's handle on the person's `ssh/state.db` as `AtHand` is, so the app never
  depends on the store: `waiting`, `review`, `accept`, `refuse`, `marks` (every connection's
  mark, by `ConnectionKey`), `mark` and `clear_mark`.
- **Turning agent access on is the core's** (SSH-64, MCP-8):
  `Core::change_agent_access(AgentTarget, AgentChange, GuardedConfirmation)`, for a server, its
  containers or a cluster entry's pods, refuses to turn a capability on for a guarded
  server or cluster unless
  the person confirmed twice (`GivenTwice`, `AgentAccessError::NeedsSecondConfirmation`);
  turning one off never asks, but turning `approve_in_app` off asks as turning one on does.
  It takes one `AgentSwitch` and whether it is on, never a whole `AgentAccess` (SSH-368): a page
  with an old row cannot write it back, and `GivenTwice` confirms that one change alone.
  The app's page asks the two questions and says so; it decides nothing. `Core::agent_servers`, `Core::agent_audit(AuditQuery)`
  and `Core::agent_audit_sessions` are what the page reads, and
  `Core::export_agent_audit(AuditQuery, AuditFormat, file)` (`audit_export`) writes the entries
  the filters keep where the person chose;
  the core re-exports the audit's types so the app never depends on the store.

## Errors

- `thiserror` in the libraries, `anyhow` only in the binaries.
- A message names what failed in the person's terms: the hop counted from 1 and its host,
  the file and its line. Never a secret.
- What the window must tell apart is a type (`FailureKind`, `ResolveError`), never a message
  to search in.
- **What the window words is a type with its values, never an English sentence** (SSH-153). A
  file that does not load is a `FileProblem` whose `reason` (`ProblemReason`) names why with its
  values: a field, a version, the system's or the TOML reader's own words in `detail`. Its
  `message` is the English for the command line and the logs; the window words `reason`. A new
  problem the configuration writes gets a variant, not a sentence in `Other`.
  A refusal to save, move or delete a server is a `LayerError` whose variants carry their
  values (an id's `IdProblem`, a `FileProblem`, a file and the system's words); a connection
  test's failed part carries the same `FailureKind` a session that did not connect has.
- **The rest of a command's failures are typed too** (SSH-206). The libraries' errors behind
  a save, delete, open, test, trust, export or load carry their values: `SettingProblem` (and
  `ShortcutProblem`) in `InvalidSetting`, `IdProblem` in a profile's or an exported item's
  name, `HostsProblem` and `AuthorityKeyProblem` in `KnownHostsError`, `ContainerNameProblem`
  and `KubeName` in the container and Kubernetes errors, the agent's `AgentKind` in
  `AgentError`. The core's `find_program`, `open_local`, `open_local_shell` and `start_shell`
  answer `ProgramMissing`; `start_tool` answers `StartToolError`, `open_forward`
  `OpenForwardError`, `in_container` `InContainerError`, `edits::open_in_program`
  `EditorError`. A session that did not connect because the hop before could not open the
  channel is `TransportError::Tunnel` and `FailureKind::NotForwarded`; an unknown
  `terminal.encoding`, the route's secrets that stopped being read and a local shell that did
  not start have kinds of their own.
- **The last English is typed** (SSH-236). Each error keeps its `Display`, the same English
  as before, for the command line, `check`, the MCP server and the logs; what the window words
  is its typed problem:
  - The transport's `TransportError::Hop { hop, host, problem: HopProblem }` (a `KeyProblem`,
    a certificate, a `known_hosts` line's `HostLineProblem`, a channel's `ChannelStep` and
    `ChannelRequest`), `Connect { hop, host, problem: ConnectProblem }` (what the server or the
    SSH library said, a `NoCommonAlgorithm` with its `AlgorithmKind`, lists and
    `LegacySwitch`, a first hop's `CommandProblem`) and `Route(RouteProblem)`, which replaces
    `Other`. `AgentError::Key` carries a `KeyProblem`; `KeyFileError` adds `NeedsPassphrase`
    and `NotAPublicKey`.
  - The core's `FailureKind` adds `Hop`, `Route`, `Connect`, `Secrets` (a `SecretFailure`:
    whose password, a `SecretWhose`, and why: the keychain's `KeychainFailure`, an environment
    variable, or a program's `ProgramHow` and its output) and `CoreClosing`;
    `BeforeConnectProblem` adds `ProgramMissing`, `DidNotStart`, `Arguments` (an
    `ArgumentProblem`) and `OnlyWhenStarted`. A route's failure behind the files, the
    containers and Kubernetes is an `Unreached`: its `FailureKind`, and what a tool run before
    connecting said. `KubeError::NotInstalled` says why in a `KubectlMissing`.
  - The configuration's validation is `InvalidConnection` (`ResolveError::Invalid`), whose
    `ConnectionProblem`s are a `ServerProblem` with the field and the folder file it came
    from, `InvalidProfile` (`ProfileResolveError::Invalid`), `ProfileProblem`,
    `ToolsProblem`, `SchemeProblem`, `SnippetProblem`, `VariableProblem`, `TunnelProblem`,
    `RouteProblem` and `SecretReferenceProblem`. A cluster entry's is `InvalidCluster`
    (`ClusterError::Invalid`, SSH-250), whose `ClusterProblem`s each name the field they are
    about (`field()`, where `check` points).
  The command runner's and a snippet's line (SSH-246) are values too: `NotReached`,
  `SnippetError::Invalid(SnippetProblem)` and `ControlCharacter`, `PlanError::Unknown`'s
  `ResolveError`.
  An import's report (SSH-248) is too: each `ImportNote`'s `NoteReason`, and `save_import`'s
  `ImportWriteError`.
  Still English on purpose: the snippet import messages (`SnippetImport::Refused`), `ProblemReason::Other`, a forward's or an
  external tool's `Failed { message }`, `ConnectionState::Down`, `DisconnectReason::Lost`, and
  the agent-only `Unreached::for_agent`; none of them reaches a `ReasonItem`.

## Not fixed yet

| What | Where it is decided |
|---|---|
| The schema of forwards and of a saved container | SSH-67, SSH-96 |
| The 45 ms a channel's first output takes through a hop | SSH-110 |
| Typing latency of other sessions while one floods | SSH-112 |
| Containers and pods | a section here with the area's first item (SSH-93) |

## Changing a contract

A pull request that changes a public type of a crate, or a rule above, changes this document
in the same pull request and says so in its description. If the change goes against an ADR,
the new ADR comes first (ADR-016).

A change to the transport's or the shared files' comes first in `spelaion-common`, with its tests,
and is a version there; then a pull request here takes that version, with this document and
whatever the core has to change (`docs/agent-map/transport.md`, "Taking a new version").
