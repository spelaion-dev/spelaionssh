# Core

`crates/spelaionssh-core`: everything that happens with a connection (ADR-001, ADR-004,
ADR-009, ADR-010). It does not depend on Tauri; the desktop app and the MCP server drive it.

## State
The session manager is there (SSH-17): `Core` (`src/core.rs`), a directory of sessions behind
a lock never held across an `.await`; each session an actor (`src/actor.rs`) with an SSH
shell and a PTY on its server's shared connection (`src/routes.rs`, SSH-147), or a Telnet
stream (SSH-25: `src/telnet.rs` the negotiation, pure and tested byte by byte,
`src/charset.rs` the device's encoding); its recent output (`src/output.rs`), its copy of the
screen (`src/screen.rs`, SSH-143) and its attached views (`src/views.rs`). Around it the
contract: `session` (identity and lifecycle),
`view` (output and backpressure), `event`, `route` (a resolved connection as the
transport takes it) and `prompt` (SSH-22: the questions a session asks, as data a window shows,
and the check of each answer against its question; `tests/prompts.rs` tries to get around it
against the containers). Quick connections (SSH-38): `Core::open_quick` resolves a `QuickTarget` and starts a session
like any other, with no `connection` in its summary; its entry keeps the target, which
`reconnect` resolves again (`tests/quick.rs`). The connection log (SSH-156, TERM-12, `src/connection_log.rs`): each session's `Recorder` keeps
its lines for its life (`Core::session_log`) and announces each (`CoreEvent::SessionLog`). A
connection is opened with `connect_logged` (`routes.rs`, `Wanted::log`), or a Telnet stream with
`open_stream_logged`; the session stops recording what its connection tells once its own
channel is open, since the connection then serves other sessions too (ADR-021). A life that
stops says why. `tests/connection_log.rs` finds no password, passphrase or wrong answer in a
log. Reconnecting on request is there (SSH-37: `Core::reconnect`, the
actor's loop of lives in `actor::run`). "Test connection" is `src/check.rs` (SSH-36, ROUTE-5).
What runs before connecting is a step of its own, before the route's (`check::First`: the
server's tool, SSH-441, then the profile's program), and nothing after one that fails is tried.
`Core::check_connection` and `Core::check_profile` read the route's secrets as a session does,
connect on a connection of their own (never the shared one of `routes.rs`, so every hop and
host key is checked again), and place a failure on the last part the transport said it started
(`RouteStage`), or on the server when the error is `TransportError::Target`; nothing typed is
remembered. `tests/profile_route.rs` tries a proxy and two hops, a failing second hop, and a
Telnet device behind a profile. The known hosts page's changes are the core's (SSH-132:
`Core::known_hosts`, `forget_host_key`, `trust_host_authority`, over the transport's
`KnownHosts`; `tests/known_hosts_page.rs` removes a key and is asked again, unblocks a changed
key only by removing its line, trusts a host authority, and tries to write the person's own
file). Input groups are there (SSH-42, `src/groups.rs`; see "Input groups" below). The file
client with SSH-51 and the transfer queue with SSH-52, forwards with
SSH-67. A session's options (SSH-71): `start_shell` asks for each `[session] env` variable and
agent forwarding before the terminal, the terminal of `[terminal] type`, then the command or
the shell; what was refused, and a forwarded agent, are `SessionNotice`s announced once
(`tests/session_options.rs`). A start directory (SSH-120, TERM-10, `src/start_directory.rs`):
SSH has no request for one, so `start_shell` asks `shell_in` first, on unleased channels of
the session's connection (`containers::exec_within`, as `find_saved`): ADR-022's probe, then
`cd -- '<dir>'`, its exit status the answer. Then the session's channel `exec`s the fixed
`cd -- '<dir>' 2>/dev/null; exec "${SHELL:-/bin/sh}" -l` instead of asking for the shell
(the server shows no message of the day for it). Nothing is typed into the shell, so TERM-11's
rules are never needed. A failure is `SessionNotice::StartDirectoryNotUsed` and the usual
shell; on a server with `MaxSessions 1` the questions' channel is refused (`NoAnswer`). A
`[session] command` is never wrapped. `Files::start_folder` resolves the directory with SFTP
(`real_path`, then `stat`), else the home folder with `not_opened`. `tests/start_directory.rs`:
a name with spaces, a quote and a command (`pwd` is it, the command never ran), the explorer,
a reconnect, a missing directory, `~/`, a command, and `fish`/`tcsh` refused. X11 (SSH-72): `actor::x11` takes the display from
`SessionOptions::x11_display` (the settings) or `DISPLAY`, checks it answers in 2 s, and only
then asks for X11; otherwise the session opens with `X11Unavailable` (`tests/x11.rs`). The
person's X server (SSH-133, `src/x_server.rs`): `XServer` holds the settings and the child it
started (`kill_on_drop`) behind a tokio `Mutex`, so two sessions never start two; `actor::x11`
calls `for_session` first. `tests/x_server.rs`'s X server is the test binary listening on a TCP
display. External tools (SSH-127, `src/tools.rs`): `Core::start_tool`
resolves the server, its tool and the tool's program (`find_program`, `PATHEXT` on Windows),
and with a route opens `Route::connect_observed` to the jump servers, where each local
connection is a `Route::stream` to the server's port. The forward goes in `Forwards` with
`attach`, so stopping it stops the listener. The program starts from `tool_arguments`, and the
forward closes when it ends (`tests/tools.rs`, whose stand-in program is the test binary run
with an exact filter).
Local sessions (SSH-92, `src/local.rs`): `LocalPty` wraps
`portable-pty`. A reader thread feeds a bounded channel, so the slowest view holds the program
back, and keeps reading after the session is gone. A waiter thread reports the child's exit,
and `close` drops it all on a thread of its own. On Unix the child is ended by a signal to its
number, which may be another program's once its end is collected: `Stop` collects it, and
forgets the number, under the lock that ending the child takes (SSH-431).
`actor::run_local` and `live_local` mirror the shell's loop, with `Command::Restart` for "reconnect"; `local_output` answers `ESC[6n`
while `Views::is_empty`. `tests/local.rs` runs on every system with no testing/docker (the
stand-in is the test binary; `stty size` or `mode con` for the size).
Local shells (SSH-108): `Core::open` takes `ResolveError::LocalShell` to
`Config::resolve_local` and `start_shell`; `open_local_shell` starts the settings' shell. Both
end in `spawn_local(LocalStart)`, which sets the summary's `connection` and the entry's
`guarded`. `local::default_shell` and `found_shells` pick and list the shells; a shell starts in
`local::home()` with `shell_environment` (TERM and COLORTERM on Unix, nothing on Windows).
`tests/local_shell.rs` types into the real default shell (every 2 s until it answers: ConPTY can
lose what arrives before the prompt) and refuses a team folder's shell and a missing program.
Before connecting (SSH-129, `src/before_connect.rs`): `Actor::
before_connect` runs first in `live`, while the state is `ConnectStage::BeforeConnect`. A team
server's tool asks `Interaction::confirm_tool_before_connecting` unless
`before_connect_allowed`, and keeps a yes with `allow_before_connect`. `before_connect::run`
reads both pipes into 64 KiB, kills the child at `time_limit`, and its output goes through
`emit_utf8`, past the log. `agent_check` refuses such a server (`tests/before_connect.rs`).
SSH-180: the ask and the run are `before_connect::prepare`, shared. The session skips it when
`Routes::is_up`, and tells the route `BeforeRun::Ran` when it ran it. `RouteActor::connect` runs
`before_connecting` first, so the explorer, transfers, forwards and container channels run it
once per connection of the route (`BeforeRun` travels in `Wanted`; `Files` keeps it in its
`Opener`); `tools::run` runs it before a started tool's route or program. Each shows
`Stopped::described()` where it shows its error (`tests/before_connect_routes.rs`).
SSH-405: `src/before_connect/` has what runs a program, for both the tool and a network profile's
`[before]`: `tree.rs` holds a program with all it starts (a job object on Windows, a session of its
own on Unix), `program.rs` runs one to its end within its limit, and `profile.rs` finds a profile's
program and runs it once for those who wait. `RouteActor::profile_program` runs it before the first
connection of a route, only for `Asker::Person`; `Actor::live` (for a Telnet device), `check::begin`
and `tools::run` open routes with no actor and run it themselves. SSH-444: the route's passwords are
read after it and after the server's tool (`routes::RouteToOpen`, `secrets::SecretsReader`,
`route::runs_first`), and what a program wrote goes in a `Said` (`src/said.rs`), never a `String`. `routes::Step` tells a session what its route's
opening does (`tests/profile_before_connect.rs`, which needs no Docker).

The servers at hand (SSH-137, `src/at_hand.rs`): `AtHand` opens the personal state file and
keeps keys only, the pinned ones in the order they were pinned and at most `RECENT_SHOWN` recent
ones that are not pinned (`AtHandList::of`). It decides nothing about a server: opening one goes
through the configuration's gate like any other, so a pin of a team folder's server never lets it
skip trust or review.

The tree's folders (SSH-304, `src/folders.rs`): the configuration changes the files; the core
refuses first when a server in the folder is in use (`InUse`: a session, even an ended one whose
tab is open, a transfer that is not over, a forward, a file being edited), because each holds the
server's old key. Deleting is not refused for that. The saved passwords go to the new keys once the
files have moved; an entry already at a new key is replaced or removed, so a server never gets
another's password. One the keychain does not move is reported (`FolderChanged::passwords_lost`),
not undone, and removed from the old path too: another server may be put there. Where the keychain
does not remove one either, `passwords_left` names the path (`tests/folders.rs`). What an older
name of the new key held is removed too (`entries::forget_old`). One server moved
or deleted (`Core::{move_server, delete_server}`, SSH-314) follows the same rules with the same code.

Not there yet, and refused or skipped rather than half done: a password read from the
keychain, 1Password or a command (the session fails saying so; the configuration does not
resolve such a server yet anyway); the app's own work that ADR-021 says
never asks (container lists, following the folder) does not exist yet, so only the tests use
`Asker::App`.

## Contract
`docs/contracts.md`, "Core → adapters", and "Secrets". The types that reach the page are
these: their `serde` names are the wire format.

## Sessions
- A session is an actor: a tokio task that owns its channel, its buffer of recent output,
  its copy of the screen (ADR-020) and its attached views, and is spoken to through a
  channel. No `Mutex` guard across an `.await`.
- Its life is `SessionState`, moved only as `SessionState::may_become` allows. A lost
  connection goes to `Disconnected` and waits for the person. Nothing reconnects on its own;
  nothing typed or run is sent again.
- `open` takes a `ConnectionKey` and resolves it itself. Failing to connect is the state
  `Failed`, not an error of `open`.
- A session belongs to no window. Closing a window detaches its views.
- **Lives** (`LifeId`, SSH-423): each time a session goes from stopped to live, or opens, it takes a
  new number, under the directory's lock (`Directory::new_life`; `Shared::changed` gives it to one
  that connects again). While `Core::hold_new_work` is held, a life that starts fails before its
  log file, its tool before connecting, its network or its program: `Actor::life_refused`, the
  first thing `live` and `live_local` do. Another kind of life has to ask it too.
- **Work an update cuts** (`under_way.rs`, SSH-424): the registries of transfers, forwards, runs and
  edits each keep a `held` of their own, set and read under their own lock, and refuse what is new
  while it is set. `hold_new_work` sets all of them before it reads any list: whatever is not
  refused is listed. Something new that runs on its own and would be cut needs a `Work`, a list and
  that refusal. What has no registry of its own is in `Starts` (SSH-429): `start` gives a `Going`,
  under way until it is dropped, so no way out of an operation forgets it. The short changes are
  there (`Change`: a key installed, a startup file, a container, a folder deleted), and the X server
  the app started. What a session brings by connecting, its own forwards and its X server, carries
  its `LifeId` (`Work::came_with`) and is never refused: whoever was told of the session is not asked
  again. `tests/held_work.rs`, `tests/edits_slow_server.rs` and `tests/x_server.rs`, with no
  testing/docker.

## Telnet (ADR-012)
- The negotiation is `telnet::Negotiation`: bytes in, bytes out, no waiting. RFC 1143 without
  `WANTNO` (this side never turns an option off on its own): an option is answered only when
  it changes, so two ends never loop. The opening offers `WILL NAWS`, `WILL TTYPE`, `DO SGA`,
  `DO ECHO`; anything else the device offers or asks is refused once.
- The encoding (`terminal.encoding`) is the actor's, for SSH and Telnet alike (SSH-157): the
  terminal speaks UTF-8, `Charset` decodes what the server sends in `emit` (keeping a character
  split across reads), before the screen copy and the views, and encodes what is typed (`?` for
  what the encoding cannot hold). UTF-8 passes through untouched. An encoding it does not know
  fails the session before connecting, naming it (`tests/encoding.rs`).
- BusyBox's `telnetd` (testing/docker) asks for NAWS but never for TTYPE: the terminal type's
  answer is tested in the unit tests only. Through hops and proxies the stream is tested in
  the transport (`tests/stream.rs`): the configuration does not read network profiles yet.

## Output and views
- One stream of bytes per session, counted from 0, never restarted. Raw bytes to every view.
  The core parses them only to keep its copy of the screen (ADR-020), with a terminal parser
  at the session's size, resized with it and never apart; the copy changes nothing in the
  stream.
- A view attaching gets the state, then its rebuilt screen (the buffered output replayed for
  its history, then the copy of the screen on top), then the live stream from the offset at
  which the copy was taken (SSH-143).
- One view speaks: only the speaking view's input reaches the session (the one attached
  last, then the one given to `focus`; when it detaches, the one attached last among those
  still attached, until another is focused), and only once it has acknowledged the start of
  its live stream. The rest is dropped, never sent later (SSH-144). What a group does with
  an answer is ADR-024's (below, "Input groups").
- `over_high_water`: the slowest attached view holds the session back. The actor then stops
  reading from the network, which is what slows the server. A session with no view keeps
  reading and keeps only its most recent output.
- A batch is at most `BATCH_MAX_BYTES` and leaves when it is full or when the view's frame
  ends, whichever comes first (ADR-005's evidence: taken literally, "one per frame" was not
  what was measured).
- `pacing` (SSH-112): for `TYPING_WINDOW` (250 ms) after the person types into a session from
  a view, every other session sends at most one batch per `FRAME` (16 ms), of at most
  `TYPING_BATCH_MAX_BYTES` (128 KiB): a window's sessions share one way to the page, and a
  flood's batches back to back are what that key waited behind (13 ms at p95 on Windows, 5.6
  with the pace; ADR-005's evidence). The session typed into is never held back, and an
  agent's input or the command bar's does not count. The shared `Typing` is one per core, not
  per window: typing in one window also slows a flood in another, briefly. Tested against a
  real server in `tests/sessions.rs` (`while_one_session_is_typed_into_another_...`).

## Views and moves: what phase 0 found (ADR-004's evidence)
- **Moving a view does not touch the connection**: across 19 attaches and 18 detaches and
  the window that opened the session closed, one TCP connection, the same shell and the same
  connection as the server sees it. A view that goes away (its window closed) is dropped
  when sending to it fails; the session does not notice.
- **Not everything a view sends was typed.** xterm.js answers the program's queries (cursor
  position, device attributes, colors, modes) and reports focus through the same input as
  keys. With two views attached both answer, and a view rebuilt from a replay answers every
  query in the replay again: 98 such inputs in one run in which nobody typed. Delivered as
  they came, the extra answers reached vim as keys and destroyed what had been typed in it.
  What held, and ADR-020 made the rule: **only one view's input reaches the program** (the
  one the person is in), and **nothing a view sends while it draws its rebuilt screen**. The
  core can tell when that ends from the acknowledgements it already gets (ADR-005): once the
  view has acknowledged the rebuilt bytes. The page cannot tell an answer from a key and
  must not try.
- **Replaying the buffer rebuilds a screen exactly only while the buffer still holds the
  program's start.** A shell, vim and htop just started came out identical, cell by cell.
  Once htop had written more than the buffer (1 MiB, about two and a half minutes at ten
  redraws a second), the replayed view was on the normal screen instead of the alternate
  one, a quarter of its rows wrong until htop redrew them, and when htop quit the shell's
  screen was not behind it. Making the program redraw (a PTY resize) fixed the rows, not
  the mode.
- **A copy of the screen kept in the core** (a terminal emulator without a window, the
  `vt100` crate in the spike) rebuilt every case exactly in 2.5 to 4.7 KB, but carries no
  history and only the active screen. ADR-020 adopted it (SSH-143), on top of the replay
  for the history; never resize such a copy apart from the views it mirrors (the
  experiment's first try did and came out one row off).

## Input groups (ADR-009)
The core repeats input to a group; the page never does. The same order to every member; a
member that is not connected is skipped and does not get it later; an agent's input and the
command bar's never reach a group (`InputOrigin::reaches_group`). A guarded connection asks
before joining.
- `groups::Groups` is who is in which group, kept in the directory (`core.rs`) under its lock.
  `Core::join`/`leave`/`groups`; `Joining::PersonAgreed` is how the window says it asked.
- The path of a keystroke: `Command::Write` reaches the typed-in member's actor, which applies
  ADR-020's speaking view (`Views::may_speak`) and takes the view's size, then
  `Actor::past_the_group` hands it to `Shared::repeat`. Under the directory's lock that queues
  `Command::FromGroup` (an `Arc<[u8]>`) for every member, itself included, which is the whole
  ordering guarantee: no member writes a group's input any other way. `FromGroup` is
  crate-private, so no adapter can make one, and `without_a_program` drops it (skipped,
  never later).
- ADR-024 (`src/answers.rs`): the copy of the screen's parser is a `vt100::Parser<Queries>`;
  `Queries` (its `unhandled_csi`/`unhandled_osc` callbacks) counts the queries waiting, by
  kind, up to 16 each, and the focus mode. `past_the_group` asks `take_answer` for every
  view input that passed `may_speak`, grouped or not (so the count is right when it joins):
  an answer is written here only. `about_views` forgets the counts when the speaking view
  changes; `again`/`again_local` reset them; a local session's own answer to ConPTY's
  `ESC[6n` (no view attached) is counted as the answer. vt100 handles `CSI 8 t` itself (a
  resize), not a query; `CSI ? 1004 h` reaches `unhandled_csi` through `decset`. The
  spike's real BusyBox captures are `tests/fixtures/terminal-answers/`.
- `GroupChanged::not_connected` comes from the directory's states; it is re-announced from
  `Shared::changed` when a member's connectedness changes, and when a removed session leaves.
- A member given a group's input keeps full pace for `TYPING_WINDOW` (`Actor::group_typed`),
  or `pacing` would hold its echo a frame as "another session" (SSH-112).
- The command bar (SSH-44, `src/command_bar.rs`): `Core::send_line` checks under the
  directory's lock (`is_one_line`, each session there, `Entry::guarded` unless
  `Sending::PersonAgreed`), keeps the line in `Directory::command_history` (`History`, 100
  lines, in memory), then queues `Command::Write` with `InputOrigin::CommandBar` for each
  connected one: an all-or-nothing check, then one write each. `tests/command_bar.rs` runs on
  every system (local stand-ins answering `got:<line>`): a line to one session alone and one
  member of a group reaches those two and not the other member, while typing in the group
  still reaches every member; the production question and the refusals use servers on a port
  nothing listens on.
- Snippets (SSH-73, `src/snippets.rs`): `Entry::values` (`ServerValues`) is set when a session
  opens (`server_values`, `local_values`) and again on `reconnect`; tags come from the
  configuration's listing. `Core::snippet_lines` checks and expands every line under the lock
  before `send_snippet` queues one `Command::Write` (`InputOrigin::CommandBar`) each; the
  expansion itself is the config crate's `expand_snippet`. Who wrote the values (SSH-238) is
  set here and nowhere else: `server_values` marks a team folder's connection (`key.folder`)
  and any container's or pod's name `Elsewhere`; `LocalStart::name_from` is `Elsewhere` for
  `open_local` (a local container's engine names it) and for a team folder's saved shell's
  name, the person's for a shell named by settings or by its program. When any chosen
  session's value is refused (SSH-245), `snippet_lines` checks every session first and returns
  `SnippetSendError::Refused` naming each one, before the production question: the preview and
  the send both refuse, and no session gets the line.
  `tests/command_bar.rs` covers it with local stand-ins, and a trusted team folder with a
  server per hostile value (each beside clean sessions, one of them connected and watched to
  get nothing) and one renamed after trust, and a container and pods on a personal server
  (`web-0/app` refused for its `/`, the server's own `My box/x` not); `tests/snippets.rs` (the target as `127.0.0.1` and `localhost`) sends
  `${server.host}` to a group's two members and each gets its own host.
- Team snippets (ADR-031): `Core::preview_team_snippet` and `send_team_snippet` take a
  `TeamSnippetKey`, read the line from `shared.config()` through `Config::team_snippet` (the
  trust gate) and then go through `preview_snippet` / `send_snippet` unchanged, so values are
  checked the same way. A refused gate is `SnippetSendError::Team`. The adapter reloads the
  configuration first (`reloaded_core`), so the file is compared with trust as it is at send
  time. `tests/team_snippets.rs`: the gate without a server, and against testing/docker's
  target as a team server, a trusted snippet's line arrives, a renamed team server's name is
  refused for every chosen session, and a snippet changed after trust reaches none.
- The command runner (SSH-139, `src/runner.rs`, ADR-011's code): `Runs` (in `Shared`, every
  window's) keeps each run's `RunSummary`, outputs and a `watch` stop; `Runs::set` is the one
  place a row's `ServerState` changes, and a run is `Ended` once every row is done (a stop or
  an end is never undone by `set_run`). `drive` connects every row first (`person_channel`,
  the person's prompts through `Asking`, one `Interaction` per server so dialogs name it),
  then runs `agents::run_on_channel` (a PTY first when `terminal`), `at_once` at a time. Why a
  row never ran is a `NotReached` (SSH-246): the route's `Unreached`, the resolve error, the
  server's own words for no free session, or a channel step (`NoTerminal`, `NotStarted`, from
  `agents::ChannelFailed`); `person_channel` gives `NotOpened`, never English. A
  stop aborts what is connecting and drops opened channels unrun (`NotRun`); a running
  command ends as `Stopped`. The time limit and a stop cover the terminal, the start and the
  input as well (SSH-333): `tests/command_unanswered.rs` has a server that never answers one,
  for a run and for an agent's command. `tests/runner.rs` plans and refuses everywhere; with the target
  it runs on twelve names of it (`s01`…`s10`, `fails`, a port nothing listens on), stops a run
  with two of six running (2 `Stopped`, 4 `NotRun`), checks that a production server's mark
  is written only after `ServersAndGuarded`, and the time limit (a terminal's `read`) and the
  output cut. `plan_run` refuses the whole plan with `PlanError::Refused` (every server whose
  value fails the allowlist, SSH-238 and SSH-245), so `start_run` and `run_again` start
  nothing. Its test, with no server, plans and starts every hostile value beside clean servers
  through a trusted team folder, and a renamed server.
- Login commands (SSH-73, `src/login_commands.rs`): `Actor::login` is set by each SSH login in
  `live_ssh` and by nothing else; `connected` wakes at `LoginCommands::due` (first output, then
  `SETTLE` of quiet; while `Queries::waiting`, the cursor answer first; `SILENT` and
  `UNANSWERED` as fallbacks) and writes them all once. `tests/login_commands.rs` (the target's
  BusyBox shell): once on opening, nothing on attach, detach or time passing, nothing after the
  shell ends, once more after `reconnect`.
- `settle`: input that is not a view's waits after a cursor answer too (`AfterAnswer::wait_after`),
  so the command bar's and a snippet's first characters are not dropped by BusyBox.
- `tests/groups.rs`: membership and the production question with no server; against the
  target, 50 members with three typists at once (the same order in all, PERF-8 measured from
  when the core hands each view the echo; with `SPELAION_PERF8_OUT` set it writes the spreads
  there for the release's table instead of asserting them, SSH-182), a member skipped and
  reconnected, and an agent's,
  the command bar's and a silent view's input kept from the group; each member's terminal
  answering its own program's cursor query (the target's shell is BusyBox `ash`, whose
  prompt asks too) with only its own answer reaching it and typed keys reaching all.

## Secrets
The core reads a `SecretRef` into a `Secret` when connecting and hands it to the transport in
the route (`route::plan`). `Prompt` goes through the session's `Interaction`. Nothing else
holds a secret, and it is dropped when the route is up, but what the person typed and the core
keeps in memory: a key's passphrase (`UnlockedKeys`) and a password for its hop's other
connections (`TypedPasswords`), both below. No log line, event, audit entry or
error message holds one: each of those places has a test that says so.

`src/entries.rs` (SSH-313, ADR-042): one function each to read an entry the configuration named
(`read`, which moves a value found under an older name: written, read back, then deleted there), to
look at it (`look`, `is_saved`: nothing moved) and to delete it (`forget`, older names included),
over `spelaion-files`' own (ADR-043). With no keychain, `forget` is an error: what was saved may
still be there. An entry that a file may name is never read or deleted with the keychain directly,
or an old password stays behind for another server. The older names come from
`spelaionssh_config::old_entries`; one it does not give is not touched. `tests/keychain_names.rs`
tries to get around it, and its tests of folders inside one another run only on Linux and macOS.

`src/saved_secrets.rs` (SSH-446): editing a server or a network profile leaves no saved password
with another server. `Core::{save_profile, delete_profile, save_server}` do what the
configuration's `password_changes` and `own_password_after` say, in this order: remove what is at a
place that gets another server (or write nothing), write the file, take the password of a hop that
changed its place to the new one (`ProfileSaved::passwords_lost` when it does not go), remove what
nothing reads. What cannot be told, because a file above the server does not load, is refused.
Stopped anywhere, a password is asked again and never sent to another server; keep that order. The
file is looked at again after the keychain, which may have waited for the person, and no lock is
held meanwhile. `is_still_at` is asked before a typed password is remembered
(`KeychainInteraction::only_while`): it reads the files again. `read_theirs` does too, after
reading the passwords of a connection resolved before a question, an approval or what runs before
connecting, and `read_profiles` for the test of a profile alone: one of another server by then is
not used. Everything the person opens reads them through `secrets::SecretsReader`, which calls
these two. An encrypted import has ADR-023's order, its passwords before its file,
so stopping it between the two leaves them with the server on disk: another order needs another
ADR. When a step fails, `write_whole` puts back what each entry held, or empties it, or answers it
(`ImportOutcome::Failed`); `ImportedItem::passwords_left` are those that nothing reads now.
`tests/saved_secrets.rs` tries every way a place gets another server. The keychain read of sessions
and agents is seen from an HTTP proxy of the test's own, so it needs no Docker.

`src/secrets.rs` (SSH-34): `read_secrets` reads the references (the keychain, `env:`) in the
transport's hop order; an empty keychain entry is left to be asked and noted in
`ReadSecrets::remember_in`. `KeychainInteraction` wraps the session's `Interaction`: it offers
to remember a hop's password only where the reference is the keychain (`password_kept`), and
`remember_password` (called by the transport once the server accepted it) goes through
`remember` (`spelaion-files`'), which writes and **reads back**: a keychain that answers success and keeps nothing
is `KeychainError::NotKept`, told to the window as `CoreEvent::SecretNotSaved`. `Keychain` is
a trait: `SystemKeychain`, `spelaion-files`' too, is SpelaionDB's stores (Credential Manager, login keychain, Secret
Service over libdbus) in the brand's service `Spelaion`; tests use one in memory, and
`Core::with_keychain` takes it. No keychain at all is `KeychainError::Unavailable`, whose
message names a key, an agent and `prompt` here (`keychain_said`: the shared one cannot).

`src/agents.rs` (SSH-60, ADR-011): agent access and the audit. `agent_check` reads the
access from the configuration (`Config::agent_access`, the person's `ssh/agents.toml` only):
none is `AgentError::NotVisible`, worded the same as a connection that does not exist; the
call's `Capability` off is `NotGranted`; then `Config::resolve` (trust, review, variables) and
the resolved `agent_access` checked again. `agent_call` appends the entry to the `AuditLog`
after the call and before returning it, refusals included; a log that fails drops the result.
Every entry of a call starts from `Core::audit_entry(started, …)` (SSH-301), made once the call
has ended and right before it is appended, so its duration is known then and nothing is added to
an entry later; its session is the core's own (`new_agent_session`), since a run of
`spelaionssh mcp` has one core. `started` is taken first thing in each `agent_*` function: before
the person is asked, where they approve. `src/audit_export.rs` writes what an `AuditQuery` keeps
as CSV or JSON (`Core::export_agent_audit`): `harmless` puts a `'` where a spreadsheet would
start a formula, after a `;`, a tab or a new line too, since a spreadsheet may split there.
`src/audit_clear.rs` (SSH-317, ADR-038): `Core::agent_audit_clearable` and
`Core::clear_agent_audit`, the person's clearing, for the app alone; `apps/cli/tests/clearing.rs`
fails when the MCP server or the command line names them.
The config lock is held only inside `agent_check`, never across the call.

`src/agent_shells.rs` (SSH-216, ADR-028): agents' shells of their own. `AgentShells` (in
`Shared`, never in `Directory`) counts slots per server (`Reservation`, taken under
`agent_check` before the channel opens and given back if it does not) and keeps the last 64
ended shells' reasons. Each open shell is a task (`drive`) that owns its `SessionChannel` and
the route's `Lease`: output goes into a `vt100::Parser<Answers>` of 120 by 40 with no history,
and `Answers` replies to `CSI 6n`, `CSI 5n` and `CSI c` from the screen (BusyBox `ash` asks
where the cursor is at each prompt and waits). The agent's input reaches the channel only as
`Command::Write` from `type_into`, after `checked`. Echo is judged per line (`before`,
`came_back`): the line's row up to the cursor and every other row unchanged, the line at the
cursor, the cursor right after it, no alternate screen, no tab, no wrap; the wait is
`ShellLimits::quiet` at most. The driver ends on the shell's exit, its channel's or
connection's close (`next()` gives `None`), `Command::Close` or the idle time; it then marks the
slot ended, closes the channel and drops the lease, in that order. `Handle::opened_on` is the server
as it resolved when the shell opened; `agent_shell`, which every input and read passes, compares it
with what the gate gives now (`agents::same_place`: where, by which way and as whom, never a name
or a color) and closes the shell when it is another. `same_place` names every field of
`ResolvedConnection`, so a new one does not compile until it is decided whether it counts; the
team folders' `known_hosts` do not, or opening a folder would close shells. `same_server` is the
stricter one, for a call approved. `tests/approval_recheck.rs` tries it. `tests/agent_shells.rs`
needs the target (its own `Relay` cuts a connection); a test that waits for output must wait for
text the typed line does not hold (`$((6*7))` and its result).

`src/approval/` (SSH-217, ADR-034): the person's approval of an agent's call in the app.
`mod.rs` holds the types, `Core::agent_approval` (one question per `ApprovalTarget::one_at_a_time`,
a server with its containers or a cluster entry, `Approvals::hold`, whose `Held` lets go of the
place when dropped, so it is made only when the place was free; then `ask`, then `audit_approval`, the `AuditAction::ApproveInApp` entry, before the call's own)
and `NotApproved` with its words for the agent (`said`) and the audit (`audited`). `agents.rs`'s
`every_agent` is the one place of what holds for every agent (ADR-039, SSH-318): each gate
(`gate`, and `container_gate` and `pod_gate` of `agents_inside.rs`) starts with it, it refuses
with `AgentError::ReadOnly` before what the call names is looked at, and `admit` says whether
the call is approved first and for how long it waits (`Admitted::approval`). A new call of an
agent goes through a gate that starts with it; `spelaionssh-mcp`'s `tests/approval.rs` fails for
a tool that does not. `agent_approved` is the whole flow for the calls that ask, wherever they
run: the question after the gate and before `agent_audited`; `agent_send_input` snapshots the screen (`Seen`), sends it with the
request, and compares it after the answer and again before typing. Both pass
`Core::agent_check_again` between the approval and the run (ADR-039): it loads the files again
(`Config::load_now`, since another process changes them), runs the call's own gate on them
(`gate` for a server) and compares what it gives with what the person was asked about
(`same_server`: every field but `agent_access`; `same_pods` for a cluster entry); read-only
turned on meanwhile is `ReadOnly`, and anything else is
`AgentError::ChangedSinceAsked`, whose text is fixed because the audit keeps it, and an input's
shell is closed, so a second card never names the changed server for a shell on the old one.
`tests/approval_recheck.rs` tries it for each call, on the server, in a container and in a pod,
on an SSH server of its own; the pods are a cluster entry's with `server =`, so its `kubectl` is
a command that server hears.
Its cards wait the longest a person's file may say while the test changes files (`call_while`):
`trust_folder` holds a lock of the process while it flushes, so on a slow disk a case waits for the
flushes of all the others, and with 20 s its card was gone before it was approved (SSH-401).
`ask.rs` is the MCP side:
no key file is no app; it connects (`connect_within`), proves (`wire::prove_as_mcp`, before any
byte of the call; an endpoint that is held and does not let it in or prove the key in time is
`AppTooSlow`, not `NoApp`), sends one sealed request, and waits, biased toward the `Withdrawal`, then the
deadline, then the answer; `Ok` only if the answer names the request, approves it, and the
withdrawal has not fired meanwhile (`Withdrawal::now`); a withdrawn or timed-out request sends
`Withdraw`. `app.rs` is the app's: `ApprovalEndpoint::open` binds first (a taken name is
`EndpointError::Taken`, and the key file is left alone), then writes the key; each connection
gets 10 s to prove and send its request, a busy place answers `Busy`, a sixth question `TooMany`, and the question ends on
the answer, a `Withdraw` with its id, the connection's end or `LONGEST_OPEN`, 11 minutes, above the longest wait the file may say; dropping the endpoint
ends every connection (`closed`) and removes the key file only if it still holds its key.
`wire.rs`: the key (`Zeroizing`, `***`), the per-connection key from both challenges (so a frame
from another connection or sent back fails its seal), lines of at most 1 MiB, ids of 128 random
bits; `PROTOCOL` goes up when the frames change, and then a client started before the update has
to be started again. `endpoint.rs`: the pipe's name from a hash of the personal folder (`first_pipe_instance`,
`reject_remote_clients`), or `ssh/approval.sock` (0600, a stale one replaced, a live one
`Taken`). `src/approval/tests.rs` drives both ends in one process; `tests/approval.rs` counts
knocks on a port to show an unapproved call never connects; the shell's screen rule is in
`tests/agent_shells.rs` against the target.

`src/proposals.rs` (SSH-275, ADR-035): agents propose connections; only the person adds them.
`agent_propose_connections` refuses while `Config::agents_may_propose` is off and a call of
more than 100 items whole (each audited), checks the items with the config crate, and stores
the proposal with its audit entry in one transaction (`Store::add_proposal`, which also
refuses past 500 waiting). The audit keeps the items as sent (`audited_items`: a `password`
as `***`, 8 KiB per item). The person's side, for the app only: `waiting_proposals`,
`proposal_review` (items checked again; a stored one that no longer passes is `unreadable`,
never written), `accept_proposal` (the review rebuilt now, then `save_import`, then the
answer, the marks and its audit entry in one transaction) and `refuse_proposal`;
`proposal_origin` and `clear_proposal_origin` read and clear the mark. No adapter but the
app may call the answers: the MCP crate has no tool for them and the CLI no command.

`src/left.rs` (SSH-319, ADR-040): the core's side of a new server starting with nothing.
`forget` is the one place that deletes the password saved for a server's path (`folders.rs` uses
it too), under its older names as well (`entries.rs`); `KeychainPasswords` is what the configuration's `SavedPasswords` asks. With no keychain at
all it answers that there was none; one that fails is `MayRemain`. `Core::{create_server,
create_cluster, import_connections, trust_folder, accept_items, access_left, remove_left_access}`
work on the configuration last loaded: the caller loads it before and after. `import_connections`
is also a function, for the command line. `tests/left_at_a_path.rs` tries each way of creating one
with access and a password left first, over a keychain in memory: a test that creates a server, or
accepts a proposal, never uses `Core::new`, whose keychain is the real one.

`src/transfer/` (SSH-74, ADR-023): `sealed.rs` seals and opens the file (bytes only: Argon2id
with the cost in the header, bounded on open before any work; AES-256-GCM with the header as
associated data). `mod.rs` builds the JSON document from `Config::personal_items` and the
keychain on export, and on import plans every item first (`plan`: the file checked as on
disk, refused when it runs a program, reads `env:`/`op://`, names `${env:…}` or a named
secret this machine keeps otherwise), then writes each whole (`write_whole`: secrets read
back, then the file; undone on any failure). Entries are computed from the files, never taken
from the document. A server is planned as it will be used (`spelaionssh_config::used_item`):
with the folder files above it after the import, the document's where they are written
(new, or named in `replace`) and this machine's elsewhere, so a folder file here never gives
a server of the file a named secret, a program or `${env:…}`; a server below a refused or
unwritten folder file is not imported. `PreviewItem` carries the server's host and whether
it forwards the agent. `Core::export_personal`, `preview_import`, `import_personal`.

`src/onboarding.rs` (SSH-85, TEAM-8): `Core::missing_values` is `Config::needs` (the
`${user.*}` variables with no value and every `keychain:<name>` the server and its route name,
behind the same trust gate as `resolve`) less the named secrets the keychain holds; none with
no keychain. `Core::give_values` recomputes them and refuses the whole answer
(`OnboardingError::NotAsked`) when a variable or an entry is not one of them, before writing
anything: no window writes another connection's entry, a server's own, or a value already
kept. Variables go to `user.toml`, secrets through `remember`. `named_secrets`,
`set_named_secret` and `forget_named_secret` take only entries that `Config::named_secrets`
lists (personal files and trusted, unchanged team folders): never a value read out.

`op://` and `cmd:` (SSH-83) run through `spelaion-files`' `Programs` (`SystemPrograms`: `op read
<reference>`, `sh -c` or `cmd /C`, stopped after 30 seconds with all it started), on a blocking
thread with the rest of the reading (`Actor::plan`). A failure (`ProgramFailure`) says how the
program ended, never its standard output (the password) nor the command line
(`tests/references.rs`). What it wrote on its error output is kept apart: `SecretError::for_person`
adds it, only where the message goes to the person's own app; `to_string`, which an agent's refusal
and the audit use, never has it, and neither has `{:?}` (SSH-222).

`src/unlocked.rs` (SSH-134, AUTH-8): `UnlockedKeys`, the keys unlocked until the app closes,
owned by `Prompts` (`Prompts::unlocked_keys`) and shared by every session's interaction. A key
passphrase question offers it (`Question::KeyPassphrase::can_keep`; the window's default) and
`Answer::SecretUntilClosed` takes it; the transport keeps the passphrase only once it unlocked
the key (`remember_passphrase`), finds it for the next connection that names that key file
(`remembered_passphrase`) and forgets it if it no longer unlocks it. "Lock keys" is
`UnlockedKeys::lock_all`; `set_idle_limit` forgets keys unused for a time (the setting that
drives it is `[connection] lock_unused_keys_after` in `ssh/settings.toml`, SSH-160, applied by
the app at start and whenever the settings are saved). This process's memory alone: `spelaionssh mcp` never sees it.

`src/typed.rs` (SSH-186, ADR-025): `TypedPasswords`, one per core (`Routes` owns it,
`Core::typed_passwords`), the passwords typed at a hop's prompt and accepted, by entry, hop,
user and host. The route actor wraps the person's interaction in `ServingTyped` when it connects
for `Asker::Person` on an entry that is not quick (`serves_typed`); the transport asks it before
the person (`typed_password`), tells it what the server accepted (`typed_password_accepted`)
and what it refused (`forget_typed_password`). Each connect takes a `Login`; once the connection
is up a task holds it until `Connection::when_ended` (which holds nothing of the connection),
and dropping it forgets what no other live connection logged in with. "Lock keys" is
`forget_all` (the desktop app calls it with `UnlockedKeys::lock_all`); the keys page reads
`by_server`, names and counts. Its tests: `typed.rs`'s own, the route actor's in `routes.rs`
(the files' port and a second connection asking nothing; an agent, the app's work and a quick
connection asked and keeping nothing; another entry and another hop; a refused password; a lost
connection), and `tests/typed_password.rs` through `Core` and `Prompts` (the item's "done
when", "Lock keys", another entry, and the password in no event, log line or count).

Key passphrases in the keychain (SSH-163, SpelaionDB's ADR-090): `Prompts::with_keychain` (the
desktop app's; `Prompts::new` has none, for the MCP server and the command line) offers
"remember in the keychain" (`Question::KeyPassphrase::can_remember`, answered with
`Answer::SecretToRemember`). `Asking` reads the entry `key:<canonical path>`
(`spelaionssh_config::key_passphrase_entry`) after the unlocked keys and before asking, writes
it only once the passphrase unlocked the key (`secrets::remember`, written and read back), and
deletes it when it no longer does, remembering for each key where its passphrase came from.
`Prompts::passphrase_in_keychain` and `forget_passphrase_in_keychain` are the keys page's.

The key files themselves (SSH-136, SSH-164) are the transport's, re-exported for the app:
`generate_key`, `change_passphrase`, `save_as_openssh`, `public_line`, `KeyFileError`.
Editing a server's file locally (SSH-56, FILE-5, `src/edits.rs`, `Core::edits`): `Edits::open`
downloads a regular file to a folder of its own under the app's temporary folder (owner-only on
Unix) and watches it by polling twice a second; a save that stopped changing is uploaded, its
mode put back. The server's copy is known by size and time of change: one that differs before
an upload is `EditState::Conflict`, and nothing is uploaded until `resolve` (overwrite, or take
the server's copy, which is not uploaded back). While the app writes the local copy the edit is
`Downloading` and `watch` looks at nothing, and what was written is recorded (`local_seen`)
before that state ends: else a slow server had half a file uploaded over its own (SSH-342,
`tests/edits_slow_server.rs`). The server's copy is downloaded beside the local one and written
over it once whole, so a failure keeps the person's text. The server's copy is `stat`ed before
the download, never after. `close`, `close_owner` (an explorer that goes) and `close_all` (the
app that exits) delete the local copies. `tests/edits.rs` saves twice and
sees the conflict against the containers. `edits::open_in_program` (SSH-170) opens a local copy
in the editor of the person's settings (`[files] editor`): found as `tools::find_program` finds
a program, the path as its one argument, no shell; its unit tests run a stand-in script that
writes the arguments it got (a `.cmd` on Windows, `sh` elsewhere).
`Core::install_public_key` (SSH-136): "Install on a server", through a channel of the server's
connection. The command is the fixed `INSTALL_PUBLIC_KEY` and the key line goes on its standard
input (ADR-022); it makes `~/.ssh` and `authorized_keys` owner-only when missing, ends a last
line with no end, adds the key once, and keeps the file's other lines and permissions.
`tests/install_key.rs` checks a new key, installed twice, an existing file, a changed passphrase
and a converted `.ppk`, all logging in; testing/docker's sshd also reads `.ssh/authorized_keys`.
`tests/hybrid_user_key.rs` (SSH-220, ADR-029) generates a post-quantum hybrid key with and
without a passphrase, installs it on testing/docker's `hybrid` server (OpenSSH 10.6, which reads
`.ssh/authorized_keys` too) and logs in with it alone; it clears that account's `~/.ssh` first
and last. It also proves the private files both ways (SSH-295): that server's `ssh-keygen` reads
the generated ones, and the app reads and logs in with ones it made. `ssh-keygen -y` alone is not
proof: it accepts a file whose Ed25519 private half is wrong, so OpenSSH also signs with the key
and checks the signature.

`src/keys.rs` (SSH-135, AUTH-9): the keys page's list, `Core::keys`. Every key file a server
names (each server resolved, so a variable is replaced and a team folder not trusted or changed
names nothing) and the default ones, each with its public part (the transport's `key_file`,
which reads no private key and asks nothing), the servers that name it and whether it is
unlocked (`UnlockedKeys::is_unlocked`, which is not a use). Loading a key into an agent is the
transport's `add_key_file`, asked through the window's interaction like any key passphrase.

`tests/secrets.rs` tries every way out: `Debug`, serde, error messages, a keychain that fails,
forgets or garbles, and every `log` record of a real login (russh logs through `log`).
`the_system_keychain_keeps_reads_and_forgets_an_entry` uses this machine's keychain and skips,
saying so, where there is none (CI's Linux). By hand on Linux, with a desktop session's Secret
Service (GNOME Keyring, KWallet or KeePassXC) running and unlocked: `cargo test -p
spelaionssh-core --test secrets the_system_keychain -- --nocapture` must pass without
`SKIPPED`; and `secret-tool search service Spelaion` must list nothing afterwards.

## Files and transfers: what phase 0 found (ADR-010's evidence)
- SFTP is the `russh-sftp` crate on a channel of the session's connection. Build it with its
  `raw-string` feature: names that are not UTF-8 need it.
- **The explorer and each transfer get their own SFTP channel.** On a channel that is
  downloading, a listing takes 144 ms instead of 6: the server answers in order.
- **Channels are counted** by the server (`MaxSessions`, with shells and commands). ADR-021
  sets what follows:
  - at most two transfers at once per connection, never above the limit learned from a
    refusal;
  - a transfer with no free session stays queued and says why;
  - a second connection of the same route opens only after the person said yes, through
    `Interaction`, and closes with its last channel;
  - what the app does on its own never asks.
- **Uploads need `russh-sftp`'s write settings raised**: with its defaults an upload through
  hops is two to seven times slower. Downloads need nothing.
- **List folders on the raw session, in batches**: `read_dir` returns only when the whole
  listing arrived and drops the server's long name.
- **`symlink` takes its arguments swapped for OpenSSH servers.**
- **Never open what is not a regular file**: opening a FIFO blocked the channel for good. A
  channel whose request timed out is replaced, not reused.
- Owner and group names need the `users-groups-by-id@openssh.com` extension. Deleting a
  folder that is not empty is walking the tree ourselves. Times are whole seconds.
- File contents never pass through the page. A cancelled upload leaves no partial file under
  the final name.
- **Done in `src/files.rs`, without SFTP (SSH-57)**: when the `sftp` subsystem is refused and
  `command -v scp` succeeds, `Files` has no explorer channel and every operation branches to
  a command (`run_on`, one channel each, `quote` making a path one single-quoted word; a name
  that is not UTF-8 cannot be written and is `Missing::NamesNotUtf8`) or to SCP
  (`scp_download`, `scp_stage`, the protocol read with `ScpReader`). `tests/files_without_sftp.rs`
  browses, changes, transfers (also through the queue) against testing/docker's target-nosftp,
  and uses a name made to run a command.
- **The shell is asked before a quoted path or a script is sent (SSH-168, ADR-022).** `quote`
  is safe only in a POSIX shell: `fish` ends a single-quoted word at `\'`, and what follows
  runs; `tcsh` replaces a `!` inside one. `without_sftp` and `Core::install_public_key` first
  run the fixed `SHELL_PROBE` (nothing of the person's in it) and go on only when
  `reads_quotes_as_posix` says the answer is a POSIX shell's; otherwise they refuse, saying
  so. Any new command that carries a quoted path, or is a script, sends the probe first on its
  connection. A command made of fixed words and a checked name (`sudo -u <user>`) needs none.
  testing/docker's `spelaion-fish` and `spelaion-tcsh` are refused in
  `tests/files_without_sftp.rs` and `tests/install_key.rs`.
- **Done in `src/files.rs`, as another user (SSH-59)**: `Opener::how` is the `sftp`
  subsystem or `sudo`; `sudo_channel` finds the program (`test -x` of `SFTP_SERVERS`), runs
  `sudo -n` on every channel, and only on "a password is required" gives the login user's
  password (asked once, then kept for the files' later channels) to `sudo -k -S -p ''`, waiting
  `SUDO_SETTLES` for it to fail ("try again" on its error output) before handing the channel to
  SFTP. A password written where `sudo` does not read it would reach the SFTP program (SSH-225):
  `-n` first, and `-k` so `sudo` reads it whatever it remembers. `tests/files_as_user.rs` reads
  `/root/secret.txt` in testing/docker as `spelaion` (no password), `spelaion-sudo` (its
  password, asked once) and `spelaion-cached` (whose `sudo` remembers across channels),
  and tries a wrong password and names that are not accounts. `settle` reads a channel on
  after its exit status, until it closes or `SUDO_SETTLES` ends (SSH-244): OpenSSH can send
  the exit status before the last of the error output, and `sudo` writes its message in pieces
  (`sudo`, `: `, the text), so stopping there kept only "sudo" under CI's load and refused the
  files. Its unit tests feed the events in that order.
- **Done for `[files]` (SSH-123, FILE-9)**: `Core::files` moves the endpoint to `files.port`
  before planning the route, so the files get a connection of their own in the same route
  actor (`same_route` tells it apart; no "another connection?" question, since none of the
  route's connections serves it), with the secrets read again, the unlocked keys, and the
  password typed for the shell while one of its connections is up (ADR-025, SSH-186).
  `Files::open` reads `files.protocol` (`scp` goes
  to `without_sftp` at once; `sftp` never falls back) and `files.name_encoding`
  (`name_text`/`name_bytes`, with `encoding_rs`; names stay bytes everywhere else, and a name
  typed with a character the encoding lacks is refused). `tests/files_options.rs`: SCP forced
  on the target, SFTP forced on target-nosftp, the shell on the one-session port with the files
  on the normal one and one passphrase question in all, and a Latin-1 name shown right with the
  encoding and downloaded and renamed without it.
- **Done for a path from a terminal (SSH-58, FILE-7)**: `Files::locate`: `real_path`, then
  `stat`, so a link is followed and the path is the server's own absolute form. Without SFTP,
  BusyBox's `readlink -f` fails silently when a folder before the last part is missing, so a
  failed `real_path` asks `lstat` whether the path is there, and a missing one is
  `NoSuchFile`. `tests/locate.rs` (target and target-nosftp): names with spaces, a quote and a
  command that never runs, a relative path, `..`, a link, and two missing paths.
- **Done for the follow-the-terminal snippet (SSH-279)**: `src/files/startup_file.rs`.
  `StartupShell` owns the snippet's text (bash, zsh, sh), its startup file (`.bashrc`,
  `.zshrc`, `.profile`) and the addition between `BEGIN_MARKER` and `END_MARKER`.
  `Files::add_to_startup_file` refuses files that are not the login user's
  (`StartupFileNotLogin`), resolves the home with `real_path(".")`, follows a link to the file
  it leads to, refuses a file without the owner's write bit or owned by another account than the
  home's (`PermissionDenied`: a rename would replace it anyway), downloads it, appends unless a
  line is the first marker (`AlreadyThere`, nothing written), then `upload`s it (staged and
  renamed, as an edit's save) and puts its mode back (`0644` for a new file). Nothing is typed
  and no command of its own is sent: without SFTP it is the file client's own scripts.
  `tests/startup_file.rs` gives each test a login of its own (`SSH_USERS_BY_SHELL`): an
  existing `.bashrc` through SFTP and SCP, a new `.zshrc`, a second Add, a read-only
  `.profile`, files as root refused, and a new bash, zsh and BusyBox ash reporting OSC 7.
- **Done in `src/transfers.rs` (SSH-52)**: the queue, `Core::transfers`. A scheduler starts
  queued jobs in order while their connection runs fewer than two; each running job is a task
  with its own SFTP channel (`Files::queued_transfer_session`, `Asker::App`), a progress
  reporter (twice a second, speed over the last second) and a stop flag for pause and cancel.
  A refusal of the channel puts it back at the head, tried again every 2 s and whenever a
  transfer ends (the route actor does not tell yet when a session closes). `tests/transfers.rs`:
  a tree of 10,000 files up and back, at most two at once, a big file paused and resumed both
  ways and compared byte for byte, a cancelled upload leaving nothing, and key echo in a shell
  of the same connection during the upload (checked against 20 ms with
  `SPELAION_TEST_TIMING=1`; 5 GB with `SPELAION_TEST_BIG_MB=5120`, by hand).
- **Download destinations** (`src/transfers/download.rs`): validate names before adding
  their local path components; a remote name is never a path here. The directory capability
  (cap-std) rejects links in the destination tree, component by component. A new local file
  is staged exclusively (the umask's mode, never a private one) and renamed over its
  destination. A resumed download appends in place only to a regular file with one link
  (checked on the handle opened without following links, `cap_fs_ext`'s `nlink`); one with
  other links gets its prefix copied into a new file instead. SCP and container downloads
  write to the same prepared handle as SFTP. `tests/download_names.rs` holds an SFTP server
  of its own whose listings hold names that are paths.
- **How a finished file takes its name** (`src/transfers/landing.rs`): `Landing` is what
  `WhenExists` comes to for one file once its target was looked at: replace it, take the name
  only while nothing has it, or the first free numbered one. The last two never replace: a
  name taken in between is an error or the next number. The answer is kept across a pause and
  a retry: only the files this job itself left part-way are continued (`Memory`), never a file
  the person had.
- **Comparing and synchronising (FILE-11)**: `src/compare.rs` reads the two trees, `src/sync.rs`
  holds what the person chooses and makes the steps, `src/transfers/sync.rs` runs them as one
  job. `src/held.rs` is this computer's side for all of them and for downloads: folders held by
  handle (cap-std), one component at a time, links refused. `src/file_times.rs` is the one
  place that says when two times are the same (a second apart at most, since SFTP v3, `stat`
  and FAT round) and which are usable (0 is none). Listings come eight at once over SFTP and
  one at a time by commands, where each is a channel; the shell's list ends with a line of its
  own (`LIST_WHOLE`), so one cut short is an error, not a short folder. A `Sync` holds only
  data, so a job in the list keeps no connection (SSH-204). `tests/compare_names.rs` answers as
  a hostile SFTP server (`..`, separators, reserved names, names differing in case, a listing
  that fails half-way); `tests/sync.rs` runs against testing/docker with SFTP and without, and
  changes files after the preview; `tests/container_files.rs` synchronises into a container.
- **Upload staging** (`src/files/upload.rs`, SSH-257): SFTP v3 has no directory-relative
  open and no inode, so the path is kept honest by the staging folder: made with `mkdir`
  (0700) beside the target, its file with `O_EXCL` and empty attributes, then checked with
  `lstat` to be a folder of this account's (the uid `fstat` gives the file just made), mode
  0700, holding a file of this account's. Once that holds, no other account can change what
  the folder holds; nothing is written before. It is always in the target's own folder: never
  the home folder (the rename would cross filesystems, and the file would lose a setgid
  folder's group and the umask), and no ancestor is judged. A path the server resolves to
  `/X:/…` is Windows' OpenSSH, which reports uid 0 and made-up modes (`/` is 0o377): there
  only each entry's kind is checked, the folder's ACLs (inherited from the target's) keeping
  it, and an upload is never resumed. The queue confirms an offset at each 64 MiB checkpoint
  (a flush waits for the pipelined writes) and at a pause; a resume truncates to it and seeks,
  reading nothing back. A failed write is answered while the writes sent after it are still on
  their way: before an upload is reported failed, `TransferSession::write_failed` waits for
  every one of them and closes the file (SSH-273), so no earlier attempt still writes to a
  staging that a resume checks or that a restart left as it is. What is not the upload's own any more is never written, renamed or
  removed. SCP and containers hold their private stage as a working directory, checked by
  inode (`stat -c %a:%d:%i`), while receiving bytes and restart the file on retry.
  `tests/upload_staging.rs` holds an SFTP server of its own that answers as Windows does and
  as another account acting at the worst moment would; testing/docker's target has a setgid
  team folder on a tmpfs of its own (`/srv/team`).
- **A stopped SFTP session says what ended (SSH-198)**: when a channel ends under it,
  `russh-sftp` answers the waiting requests "sender dropped", later ones "session closed", and one
  sent just as it stops "SendError: channel closed" (`UnexpectedBehavior`, also inside the
  `io::Error` of a file's read or write). It has no type for them: `session_stopped` knows the
  three texts, and its test takes them from the crate, so an update that words one otherwise
  fails there. Every SFTP
  channel keeps an `Ended`: its server's name and its connection's
  `Connection::state_changes`, which holds nothing open. `Ended::connection_lost` gives the
  connection `CONNECTION_SETTLES` (2 s) to go down, since the route learns it just after the
  channels end: then `FilesError::ConnectionLost`, else `ChannelClosed`. Only `Down` is lost:
  `Closed` is the app's own doing, as when a connection's last channel is gone (SSH-346). So that
  the app does not close one before its loss is known, `KeepLease::note_end` holds the channel's
  lease until that is settled, and the answer is kept: it is the same however late it is asked.
  The explorer (`Files::failed`, the listing) and each transfer (`TransferSession::sftp_failed`/`io_failed`) go through it; a
  queued transfer's `TransferState::Failed` carries a `TransferFailure` that keeps the two
  apart, so the window says them in its language. Nothing reconnects; resuming continues from
  the partial file. `tests/transfer_lost.rs` kills the upload's own `sftp-server`, or its
  `sshd-session`, from a connection of its own, once the partial file has grown.
- **SFTP that does not start says why (SSH-343)**: only a server that may have no SFTP is used
  through SCP. `Opener::channel` gives `FilesError::NoSftp` for a refusal, and
  `Ended::while_starting` for a request that got no answer: `StartLost` when the connection went
  down, else `StartClosed`. `Files::begin` takes that `StartClosed` as a refusal too, since some
  servers without SFTP close the channel instead of answering (Cisco's IOS XE); a channel that
  dies just then cannot be told from it. Once the server agreed, SCP is tried in one case, a
  server with no program for it (SSH-344): Dropbear, and an OpenSSH whose `Subsystem` names a
  file that is not there, start it through the account's shell, which ends with status 127 (seen
  with ash, bash, zsh and fish; tcsh says 1, as an account with no shell does, and nothing tells
  those from a program that failed). `Starting::explorer_failed` asks for that status
  (`ProgramEnd`), and only for an explorer's first session: a later one, or a transfer's, is of a
  server that had SFTP. Otherwise `Starting::failed` says `StartLost` or `StartClosed`, or that
  what arrived is not SFTP when the stream never ended (`KeepLease::closed`). A transfer says the two as `ConnectionLost` and
  `ChannelClosed`, with its path. `tests/sftp_start.rs` has a server of its own for each case.
- **A finished transfer lets go of its server (SSH-204)**: a job holds its `Arc<Files>` (its
  `Link::Held`), and so its server's connection, only while it has work left: queued, running
  or paused. `Entry::settle` is the one place a job's state changes, and once it is done,
  failed or cancelled it keeps only `Whose` (`Files::whose`: the login user, another account
  through `sudo`, or a container), so the connection closes when nothing else uses it, even
  with the job still listed. `Core::resume_transfer` is how a window resumes: a paused job goes
  on, and a failed one has its files opened again first, as the person's, through the window's
  interaction (a new connection asks what any does), then `Transfers::retry_on`. A retry that
  cannot open them leaves the job failed. `tests/transfer_released.rs`, logging in with a
  password: a done, a failed and a cancelled job hold no connection once the explorer closes,
  and the retry asks for the password again and finishes.
- **Done in `src/files.rs` (SSH-51)**: `Core::open_files` and `Files`, on the route actor's
  connection (`Routes::session`, `Asker::Person`). Every SFTP stream holds its channel's lease
  (`KeepLease`), the explorer's too (SSH-186): a lease dropped before the SFTP session let go of
  its channel found the channel still counted, and the connection never closed. The explorer's channel is a
  `RawSftpSession` (listings in batches, `extended` for owner names); each download or upload
  opens its own channel with an `SftpSession` whose writes are raised to 64 in flight, packets
  left at 32 KiB: raising both (16 MB in flight) made a shell's keys on the same connection
  echo in 31 ms instead of 10 during a 1 GB upload (SSH-52). A server that offers `@openssh.com` extensions gets `symlink`'s arguments
  swapped. `tests/files.rs` covers every operation through both bastions beside a shell,
  10,000 entries in batches and a FIFO; a request that times out (and the channel replaced)
  is not tested against a server.

## Forwards (`src/forwards.rs`, SSH-67)
- `Core::open_forward` resolves the connection, reads its route's secrets, and asks the route
  actor for a hold (`Routes::hold`, `Request::Hold`): the first connection of the route that is
  up, or a new one, kept while held or while it has a session channel (`Pooled::holds`, released
  by the hold's `Lease`).
- Each forward is a task: a `127.0.0.1` listener (local, dynamic) or the transport's
  `forward_remote` (remote), raced against `Connection::ended`. Stopping aborts the task, which
  drops the listener and the hold. `tests/forwards.rs` reaches the target's loopback echo
  through both bastions with each kind, the remote one through the SOCKS proxy.
- **With a session** (`src/session_forwards.rs`, SSH-174): `Shared::changed` sees an SSH session
  of a saved connection become `Connected`, or the last such session of a server removed (a
  container's, a local or a quick session counts for neither). Connected:
  `SessionForwards::connected` gives a turn unless a start is going on or one of the server's
  started forwards is still live, and `Core::start_session_forwards` opens the server's
  `with_session` forwards with `open_forward` and nothing asked (the session's connection is
  up). Last closed: `closed` gives what to stop. A start that ends after its turn was replaced
  or closed stops what it started (`started`), so a forward never outlives its sessions.
  `tests/session_forwards.rs` runs it against the target: started once, kept while a session
  is left, stopped with the last, started again by a new session.

## A server's connections (`src/routes.rs`, ADR-021)
- One task per saved connection (a route actor), made on first use and kept for the run. It
  owns the route's connections and handles one request at a time: two sessions opened
  together share one login, and while the person is asked something (a password, a second
  connection) the route's other requests wait. Its requests are a channel for a session
  (`Routes::session`) and a channel released (`Lease`, dropped after the channel).
- **A connection closes when the last lease goes** (`Pooled::channels` and `Pooled::holds`),
  never by counting the channels the server still has open: a container session whose
  program ended has its channel closed by the server, and asks the engine why on another
  channel while it holds its lease (`container_reason`). Counting open channels closed the
  connection under it whenever another session or command let go first (the logs test's
  failures on CI, "the route is closed"). A lease names its connection by `Pooled::id`, never
  by its number, which a later connection takes again.
- **A server that does not answer an opening** (SSH-335) holds the route's other requests for
  the connection's `connect_timeout` at most, each request having its own: whoever asked gets
  `Timeout`, the shared connection stays for the rest, and nothing connects again. A connection
  opened for that channel alone closes with it. `tests/shared_connection.rs`, against a server of
  its own.
- **Every command the core runs says how long it is waited for** (SSH-341). One whose caller
  limits the whole of it puts that limit around `exec` too (`containers::exec_within`,
  `ask_container`, `agents::run_on_channel`). Any other starts with `exec_answered`, limited by
  `connect_timeout`, and says what it does (`files::Effect`, `containers::HostCommand`). One that
  only reads and is short by nature (the probes, the search for the SFTP program, the containers)
  has its silence limited too. One that changes something is never cut once it started, and when
  its start is not answered it is `MayHaveRun`. A listing or `stat` by commands, `scp`, `cat` and
  the installing of a key have no limit once started: a slow disk cannot be told from a stuck
  server. A session's own command has none at all: the person sees it and closes it. An upload
  by commands that is not answered may leave its private folder (`.spelaion-upload-…`) beside
  the file: removing it is one more command, which a server that does not answer never runs,
  and nothing removes it later (comparing folders leaves it out by its name).
  `tests/commands_silent.rs`, against a server of its own.
- An SFTP subsystem the server does not answer for is `Unavailable`, never `NoSftp`: SCP is for a
  server that says it has none (SSH-337).
- A request whose requester went away (the session closed while connecting) is abandoned:
  the actor watches the reply's `closed()` while it connects or asks.
- A connection is reused only for the same resolution of the connection (endpoint, route,
  network options, knock, the teams' `known_hosts`, `legacy_algorithms`): after the files
  change, a new session gets a connection of its own. `same_route` lists them: a new field that
  changes how the server is reached or trusted goes there (SSH-336: with `legacy_algorithms`
  missing, a connection made with a legacy cipher served requests after it was turned off).
- The limit learned is the connection's (`SessionRefused`'s `open`), kept in memory only.
  Connections that went down are dropped at the next request; their sessions find out from
  the connection (`Lost`).
- The second connection's question names the server, its user and the limit
  (`Connection::another_connection`).
- Each session reads its route's secrets as it opens (the keychain included, SSH-34), or leaves
  that to the route actor when something runs before connecting (SSH-444), and hands
  the route to the route actor with its request, which connects with it only if it must and
  drops it, with its secrets, once the request is answered. The interaction it hands over is
  the session's `KeychainInteraction`, so a password typed for a new connection is
  remembered as for any other.
- Tests: `routes.rs` against the target (two channels, one connection, closed with the last)
  and against the server allowing one session (`SPELAION_TEST_SSH_ONE_SESSION`: the app's
  request refused unasked, a no, a yes on connection 2, connection 2 closed with its channel,
  the next request asking again). `tests/sessions.rs` does it with terminals and counts the
  server's connections with its own `netstat`.

## A server's figures (`src/server_figures.rs`, ADR-041, TERM-13)
- One reader per connection (`reader::run`), shared by the sessions on it. `ServerFigures` is its
  whole lifecycle and only `run` moves it: every 5 s while one of its panes is in view, the disk
  once a minute, paused after 10 minutes with nothing typed or printed, its channel closed 30 s
  after the last pane is hidden. `NoSftp` and `NoProc` are final for the connection;
  `NoFreeSession` and `NoAnswer` are tried again when a pane next comes into view.
- `panes.rs` is who sees what: `Core::window_shows` and `Core::reload` change it, a session's
  actor holds a `Seat` while it is connected (none for a container, a pod, Telnet, a local shell
  or a quick connection) and says `Seat::active` for a key or output. The locks are taken in one
  order, the panes' before the directory's.
- `sftp.rs` opens the three files once and reads them again from 0, at most 4 KB each
  (`MOST_BYTES`), over `RawSftpSession`; `CutShort` ends a stream that takes nothing. `parse.rs`
  turns what came into numbers and nothing else: anything else is `None`.
- **Lent, never held** (`loan.rs`): `Lease::figures()` gives a `FiguresDoor`, whose channel is
  not a lease, so it keeps no connection open. When the server refuses a session, whoever needs
  one takes the figures' back and tries again: the route before ADR-021's question
  (`instead_of_figures`, for the person and the app, never for an agent), and a session's own
  other channels through `OwnConnection` (`Lease::own`). A new use of a lease's connection that
  opens a channel goes through `OwnConnection` too, or the figures could cost it a session.
  While somebody waits for it nothing is lent again, and once it lets go the reader asks again
  only for a pane shown later (`not_available`). Without that, the figures took the session
  again at once and a terminal started in another directory (seen in CI).
- Tests: `reader.rs` with a paused clock and a source of its own, `sftp.rs` with a hostile
  server, `routes.rs` and `tests/server_figures.rs` against the target, the server without SFTP
  and the one that allows one session.

## Keepalive and reconnect (SSH-37)
- The keep-alives are russh's, from the resolved `NetworkOptions`; a server whose files set
  none gets the settings' interval (`Config::with_keepalive_interval`, applied by the app
  when it loads the files). Unanswered `keepalive_count` times, the connection goes down and
  the session is `Lost`.
- `actor::run` loops: each turn is one life (`live`). `wait_for_the_person` returns on
  `Close` or `Reconnect`; a reconnect writes `AGAIN` (and `ESC[?1049l` when the copy of the
  screen is on the alternate one) into the stream and sets `first_state` again. A reconnect
  in any other state is ignored.
- The test cuts the network with a TCP relay that stops passing bytes without closing
  anything (`tests/sessions.rs`, `Relay`), with keep-alives of 1 s × 2: about 3 s to `Lost`,
  portable to every runner, where stopping the container's network needs Docker on the host.

## The session log (`src/session_log.rs`, SSH-50)
- Each life of a session with `ResolvedConnection::log` starts a `LogFile`: its file's name
  holds the local date and time (`jiff`) of the life's start, and a thread of its own
  creates it on the first output and appends to it, flushing when output pauses. The actor
  never waits on the disk. A failure is told once as `CoreEvent::SessionLogFailed`; the
  session goes on. The life's end drops it (flushed); a reconnect starts a new file.
- Only `emit` writes to it: the server's output, raw bytes or the text form (`vte`, the
  parser vt100 uses: printed characters, tabs and line breaks, a backspace taking back a
  character, no control sequence, a sequence cut between reads still whole). Input never
  goes there, nor the core's own output (`emit_utf8`'s reset before a reconnect).
- Tested against the target: a hidden `read -s` prompt answered, the output in the file and
  the answer nowhere in it; a server named `../x` writes `.._x.log` inside the log folder.

## A host's containers (`src/containers.rs`, SSH-93)
- `Core::host_containers` tries `docker`, then `podman`: exit status 127 is "not on this
  account's `PATH`"; another failure whose message says `permission denied` is `NotAllowed`.
  A `docker` that is Podman (the `podman-docker` package) answers the listing in Podman's
  format: `read_listing` says so, and `podman` is asked next (SSH-400), so its containers are
  Podman's in everything that depends on the engine, the size its shells hold as they open too.
  `container_action` checks the name with `container_name` before building `<engine> <verb>
  <name>`. Both run on a channel of the host's connection (`shell_connection_and_route`, which
  is the files' `connection_and_route` without the files' own port).
- Tested against testing/docker's `dockerhost` (`tests/containers.rs`): a real Docker daemon
  (Docker in Docker) for the listing and every action; an account Docker refuses; one with no
  engine; a stand-in Podman that answers with Podman's JSON and records its arguments, so
  the test sees exactly what reached it and that a hostile name never did; and the real
  Podman, rootless, on an account with no `docker` (SSH-177): listing, every action, its own
  error for a missing container, and hostile names refused; and an account whose `docker` is that
  Podman (SSH-400): its listing to the person and to an agent, its logs, a shell resized as it
  opens (`tests/container_sessions.rs`) and a saved container (`tests/saved_containers.rs`).
- Container sessions (SSH-94): `Core::open_container` resolves the host and `in_container` makes
  it the session's (`session.command` the engine's command, the host's session options
  dropped, the name the container's). The directory's `Entry` keeps the `ContainerTarget` so
  `reconnect` applies it again, and the actor keeps it to ask `container_reason` when the
  program ends. Tested through both bastions (`tests/container_sessions.rs`): a shell in `app`
  with a resize and its own exit status; `talker`'s logs followed; `talker` stopped under its
  shell and its logs, both `ContainerEnded`; hostile names opening nothing.
- What the logs test's failures found (2026-12-08): Docker answers `inspect` about a container
  only once `docker stop` is over, which under load came up to 5 s after its program had
  ended (and both sessions' channels with it). A question still unanswered is not "running":
  `container_reason` waits for it `CONTAINER_ANSWER_GRACE` past the settle time. Its channel
  is on the session's connection, which only the session's lease keeps (see "A server's connections"
  above).

- A container's files (SSH-97, CONT-5): `Core::open_container_files` checks the name
  (`files::Inside::new`, `container_name`), takes the host's connection on its route and holds
  it (`Routes::hold`, the `Lease` kept in `Files`), and opens a `Files` with no explorer
  channel whose `Opener` has `inside`: every operation of SSH-57's commands then runs as
  `<engine> exec [-i] NAME sh -c '<fixed script>' sh '<path>'…` (`command_line`, ADR-022): the
  script a constant (`Script`, each one tested to hold no `'`, `\` or `!`), the paths after it
  as the container's `$1`, `$2`, so no shell reads them again. The host's shell is probed
  (`SHELL_PROBE`) first, as for any quoted path. Contents go by `cat` (`cat_download`,
  `cat_stage`, into the upload's private stage), which `scp_download`/`scp_stage`
  call in its place, so the transfer queue and edits work unchanged. The image is asked once,
  at open, which of `PROGRAMS` it lacks (`LACKING`): no `sh` refuses with
  `NoShellInContainer`, no `stat` with `ContainerLacks`, and any other makes the operations
  that need it refuse before anything is sent (`Files::unavailable`, for the window). Docker
  writes "executable file not found" on stdout, not stderr. A rename onto a name that exists
  refuses (`MOVE_KEEPING`, status 17): `mv -n` alone moved the file into a folder of that
  name, which SSH-57's servers did too. Tested through both bastions
  (`tests/container_files.rs`): list, a 3 MiB file and a tree through the queue up and back,
  the container's own `sha256sum` compared; every change; a name made to run a command, with
  nothing created in the container or on its host; `bare`, `lean`, `idle` and hostile names.
  An upload whose command ends before it has read the file (it could not create it, a full
  disk) fails at once with what the command said (SSH-228): `cat_stage` and `scp_stage`
  write with `SessionChannel::send`, and a command that ended early fails the upload even when
  its status is 0, since the file is not whole. Tested with 8 MiB into a folder that does not
  exist, directly and through the queue, and failing with the old write (it waited).
- A pod's files (SSH-105, CONT-5 for pods): `Core::open_pod_files` is the same `Files`, its
  `Inside` a `Place::Pod` (`Inside::pod`, its names checked by `PodTarget::exec_args`, as a
  pod's session's are): the commands become `kubectl exec [-i] --context=… --namespace=… POD
  [--container=…] -- sh -c '<fixed script>' sh '<path>'…`, run by the host's `kubectl` and
  kubeconfig, whose account decides (a reader is refused with kubectl's "forbidden").
  containerd (k3s's, 1.7) stops passing an exec's input once the command's output is closed:
  a `sh -c 'cat > "$1"'` became `cat`, whose output is the file, read an early end, and left
  the file cut at 32 to 450 KiB with a status of 0. `WRITE` is `cat > "$1"; exit $?`, so the
  shell keeps the output open until `cat` ends. Tested through both bastions
  (`tests/kube_host.rs`): list, a 3 MiB file and a tree up and back through the queue, the
  container's `sha256sum` compared; the pod's other container does not see them; the reader is
  refused; ADR-022's hostile names as context, namespace, pod and container open nothing.
  An upload into `/proc` (the pod cannot create the file) fails in time with the reason, as a
  container's does (SSH-228). `WRITE` reads the rest of its input into `/dev/null` when the
  file cannot be written (SSH-243): `kubectl exec -i` 1.31 (WebSocket) can wait for ever for
  the exit status of a command that ended with its input unread, which made this upload hang
  under CI's load (8 MiB from a file into `/proc` in a pod hung every time, killed at 90 s).
  `in_container::tests` checks with this machine's `sh` that the script takes all its input
  when it cannot write.
- A container saved as a connection (SSH-96): `actor::live_ssh`, once the channel is open and
  before the shell starts, calls `containers::find_saved` when the connection has a
  `SavedContainer`: the engine's fixed `list_command` on its own channel (`exec_to_end`, 20 s at
  most), the match made in Rust by name or label (`pick`), then `in_container` and
  `self.container`, so `container_reason` works as for SSH-94's sessions. Tested
  (`tests/saved_containers.rs`) against dockerhost: by name; by label after `app` is renamed
  from a shell on the host (and named back); several matches (`team=ops` is on `app` and
  `talker`), none, and a name that is gone, each failing with the containers named, as
  `FailureKind::SavedContainer` (`SavedContainerProblem`, worded by the window). The
  configuration's side is `spelaionssh-config`'s `tests/saved_container.rs`, review included.

- This machine's files (SSH-54, FILE-3): `local_files::list_local` lists a folder of the
  explorer's local pane (each entry's kind, size and time of change, a link as a
  link) and `local_parent` names the one above; nothing of a file is read. What moves between the
  pane and a server goes through the transfer queue, as any upload or download.

- This machine's Docker (SSH-98): `local_containers` and `local_container_action` run the
  engine found by `tools::find_program_on` from `ContainerEngine::list_arguments` and the verb,
  as a `tokio::process` child with `kill_on_drop`, with `LocalEngines`' variables; `open_local_container` opens a
  `SessionKind::Local` session (`open_local`) with `ContainerTarget::arguments`, the same fixed
  parts as the host's command. Its end is the program's exit (no `ContainerEnded`: nothing asks
  the engine afterwards), and reconnecting runs it again. Tested (`tests/local_containers.rs`)
  with this machine's `docker` pointed at testing/docker's dockerhost over TLS
  (`SPELAION_TEST_DOCKER_TLS`, the client certificate of `keys/dockertls`), never the machine's
  own engine; and with a `PATH` that has no engine.
- The listing gets `LOCAL_LIMIT` (20 s): an engine still running at it is stopped and the
  answer is `ContainerError::NoAnswer`, which the panel shows (SSH-284). Without it the panel
  said "Asking this machine…" for ever: the Windows smoke test failed now and then with
  nothing in 30 s. Docker on an idle runner answers its first listing in 2 to 5 s and then in
  well under one (192 tries on 12 runners, none slow), but in the smoke job its first listing
  took 21 s, the smoke test's own `docker ps` run beside the app's as slow: the engine's
  wait, not the app's. Another run found the engine not running at all at that step: on some
  runners the Docker Engine service ends about 20 s after boot with "Incorrect function"
  (event 7024) and stays stopped. CI's Windows smoke job now logs the service's state and its
  events since boot, starts it if needed and waits for its answer; the smoke test also asks the engine itself before opening
  the panel, and logs how long each took. Actions have no limit:
  `docker stop` waits for the container's own grace time. Tested in the unit tests with a
  stand-in `docker` that answers after 2 s: stopped at a shorter limit (its last line never
  runs), waited for at a longer one.
- Found while testing it: the first keys typed into a container's shell, its prompt already
  shown, were lost. It was not `docker exec` attaching its input late but BusyBox dropping
  the keys that reach it with its cursor answer: over SSH the wait of SSH-184 covers it, and
  behind ConPTY the hold of SSH-214 (see "Typing at a BusyBox prompt" below). The test types
  once, the moment the prompt shows.

## Kubernetes (`src/kube.rs`, SSH-99)
- `Kubectl` holds the program found and the kubeconfig named; each listing builds its
  arguments with `context_arg`, `namespace_arg` and `selector_arg`, which refuse a name before
  anything runs, and reads `kubectl`'s JSON with `serde_json`. `classify` turns `kubectl`'s
  standard error into a state.
- Tested against testing/docker's k3s (`--profile kube`, `tests/kube.rs`), with a kubeconfig
  each test writes: every listing; the reader account's `Forbidden`; a refused token; an
  address nothing answers; hostile names; and the file unchanged after every call. A child
  process started with a poisoned `KUBECONFIG` shows that the named file is the one read.
  Never the person's own kubeconfig: its default holds real clusters.
- `Kubectl::port_forward` (SSH-103) registers a `Forward::Kubernetes` in `Forwards`, owned by
  `ForwardOwner::Cluster`, and runs `kubectl port-forward` in a task `attach`ed to it, so
  stopping the forward drops the child (`kill_on_drop`). `listening_port` reads kubectl's
  "Forwarding from 127.0.0.1:…" line; when the child exits, its standard error is the
  `Failed` message. Tested against the fixtures' `spelaion-forward/echo`: it answers, and the
  forward is down after its pod is deleted.
- `Kubectl::on_host` (SSH-104) runs the same listings through `Core::run_on_host`
  (containers.rs's channel of the host's connection); `bare` is the last check, on every
  argument, before the command is joined. Tested against testing/docker's `kubehost` behind
  both bastions (`tests/kube_host.rs`): its three accounts (administrator, reader, no
  `kubectl`) and ADR-022's hostile names, with SFTP showing that nothing they say ran.
- A pod's session on a host (SSH-104): `Core::open_pod_on_host` is `open_container`'s path with
  `InContainer::Pod` in place of `InContainer::Engine` (`containers.rs`): the same
  `in_container`, `Entry` and actor field, so reconnecting and `container_reason` work alike;
  a pod's "still runs" is `PodTarget::running_command` printing `kube::POD_RUNS`. Both use
  `containers::SHELL_SCRIPT`. Tested through both bastions: a shell in a `web` pod's sidecar
  (the typed line, `exit 3` while the pod runs is `Ended`), the finished job's logs
  (`ContainerEnded`), the reader's exec refused by the cluster, hostile names opening nothing.
- Cluster entries (SSH-102, CONT-11): `Core::resolve_cluster` reads the configuration's
  `ResolvedCluster`; `Kubectl::for_cluster` picks the entry's server's `kubectl` (`on_host`) or
  the person's settings, never anything from the file; `cluster_pods` lists its pods (all, a
  selector's, or a workload found by kind and name, else `KubeError::NoWorkload`). Tested in
  `tests/kube_clusters.rs` (two people, two kubeconfigs naming the same cluster with
  different contexts, one shared entry; a pulled namespace change runs nothing) and
  `tests/kube_host.rs` (an entry through `kubehost`, with a `kubectl` this machine has not).
- A workload's pods together (SSH-100): `Core::open_pods_grouped` checks every target and asks
  `guarded()` of the host's connection before anything opens, then opens each with
  `open_pod_on_host` and `join`s them into one group, closing what it opened when one fails.
  Tested without a server (`tests/groups.rs`: a production host, no pods and a hostile name open
  nothing; ports nothing listens on still make a group) and through both bastions
  (`tests/kube_host.rs`: testing/docker's three-pod `trio` in `spelaion-panes`, one line typed in
  one session reaching the three pods).
- A pod's session through the person's own `kubectl` (SSH-101): `Kubectl::local_program` builds
  the `LocalProgram` (the settings' program, `--kubeconfig=` and `KUBECONFIG`, the checked
  arguments of `PodTarget::local_arguments`), and `Core::open_local_pod` /
  `open_local_pods_grouped` open it with `open_local`, the second checking every target before
  any opens and sharing `grouped` with `open_pods_grouped`. Tested in `tests/kube_local.rs`
  against testing/docker's k3s (`SPELAION_TEST_KUBE`, `SPELAION_TEST_KUBECTL`): trio's three
  pods in one group, one line reaching the three, a hostile name or no pods opening nothing, and
  a pod's followed logs. Its view answers the cursor question as xterm.js does, since ConPTY
  asks before the program starts; on Windows it waits a second before typing, since ConPTY
  answers BusyBox's own question and the core sees no answer to settle after (SSH-207).

## How the actor works
- Typing at a BusyBox prompt (SSH-184, `src/settle.rs`): BusyBox's `ash` asks the terminal
  where the cursor is at every prompt (`ESC[6n`) and drops the keys that reach it in the
  first moments after the answer. Measured with OpenSSH's own client against testing/docker's
  BusyBox 1.37: keys sent up to 10 ms after the answer were lost, 50 ms after it never. So the
  actor's write paths (SSH, Telnet, local) pass a view's input through `settle`: right after a
  cursor position answer, the next input waits until 150 ms have passed since it (100 ms until
  SSH-234: see "A shell that does not run" below). It is not
  Docker's: `docker exec` only showed it because its containers run BusyBox.
  `tests/busybox_prompt.rs` types into three prompts the moment each shows, with a view that
  answers as xterm.js does; without the wait it loses each line's start.
- Behind ConPTY (a local session on Windows, SSH-214): ConPTY answers the program's `ESC[6n`
  itself, so no view's answer ever reaches the core and the wait above never starts. Measured
  through this machine's `docker exec -it` to testing/docker's dockerhost, BusyBox's `ash`
  lost exactly the first 10 bytes typed as its prompt appeared in 16 runs of 16 (it reads 16
  bytes at once and drops the rest of a read that held its 6-byte cursor answer), half of them
  at 30 ms, none from 60 ms on in 46 runs; a program that asks nothing lost nothing, even
  typed at once (the input is not sent before the exec is attached). `kubectl exec -it` did
  the same. portable-pty sets ConPTY's flags itself and the workspace forbids `unsafe`, so the
  question cannot be made to reach the core; the only sign of the moment is the program's
  output, which ConPTY draws right after answering. So on a local session on Windows only,
  `AfterConPtyOutput` holds the first view input after the session starts or after an Enter
  until `CONPTY_PROMPT_HOLD` (150 ms) has passed since the program's last output, when that
  output is more recent. The input is held in the actor, never dropped, repeated or added:
  what comes after it waits behind it, in order; typing (no Enter before it) is never held,
  nor is a terminal's own cursor answer or focus report, nor anything of a server's session
  or on another system. ConPTY asks for focus reports as it starts (`ESC[?1004h`), so a
  terminal that takes the focus sends `ESC[I` before the prompt: counted as the first input,
  it used the hold up and the line typed at the prompt lost its start again (SSH-227);
  `tests/local_containers.rs`'s view reports its focus as xterm.js does. It narrows the moment
  rather than marking it: ConPTY has answered before it draws the output, so the hold starts
  after the answer, as the wait over SSH does. `tests/local.rs` types a line key by key the moment a prompt shows and gets
  it whole and in order; `tests/local_containers.rs` types once into a container's shell the
  moment its prompt shows (it failed 3 runs of 3 with the hold at zero).
- A shell that does not run (SSH-234): both waits start once the shell's question has been
  answered, and neither can know when the shell reads that answer: nothing reaches the
  person's side when it does. A shell that does not run for longer than the wait reads the
  answer and the keys typed after it in one read, and BusyBox drops up to 10 of them. Measured
  on Windows 11 against testing/docker's dockerhost, a line typed the moment the prompt showed:
  - loading the machine (24 and 48 busy threads on 24 logical processors) or Docker's virtual
    machine (48 busy loops in dockerhost): none of 70 lost through this machine's
    `docker exec`, the hold at 150 ms;
  - a container held to its CPU limit, which runs in slices of the limit's period (100 ms for
    Docker's `--cpus` and Kubernetes), while the engine, outside the limit, writes the answer
    and the keys into its terminal: at 2 ms of every 100 ms, `docker exec` over SSH lost 4 of
    15 with the wait at 100 ms, and through ConPTY none of 15 with the hold at 150 ms; so the
    wait after an answer is 150 ms too. At 5 ms of every 100 ms, none of 15 either way;
  - at 5 ms of every second, a period longer than any wait: 1 of 10 lost through ConPTY (the
    shell read the line 840 ms after the core sent it) and 5 of 12 through `docker exec` over
    SSH, where the view itself answers. Waiting for the answer cannot help there.
  Over plain SSH the shell's `sshd` shares its limit, so it cannot deliver keys while the shell
  is stalled: none of 12 lost at 30 ms of every second. testing/docker's `limited` (2 ms of
  every 100 ms) is typed into ten times at the prompt by `tests/local_containers.rs` and, over
  SSH, by `tests/container_sessions.rs`: with either wait at 100 ms, each failed in every run
  measured. `docs/guide/containers.md` tells the person what is left. The limit is a ceiling,
  not a guarantee: on a busy machine (a full workspace run beside other builds) `limited`'s
  shell can go longer than a period without running, which is that limit, so both tests judge
  a lost line with `spelaionssh_testing::FirstKeys`. A loss fails only when the shell reacted to
  the line within the wait of its question, which only keys sent too early explain (with the
  wait at 100 ms, losses reacted 105 to 116 ms after the question). A later reaction is said on
  the terminal and passes. More than half the rounds that late fails: the machine was too
  busy to test anything (SSH-252).
- **A container's shell resized as it opens is told its size once more** (`src/first_size.rs`,
  SSH-347). `docker exec -it` reads its terminal's size, sends it, and only then watches for
  changes: one in between is lost for good. The host's pseudo-terminal has the new size and the
  container keeps the old one until the next change. The page opens every session at a fixed
  size and says its pane's a moment later, so a container opened from a connected host fell in
  it (38 of 40, resized 5 to 80 ms after it was asked for). The same size again does nothing (no
  change, no signal), so the core sends one row less and, 400 ms later, the size the session has
  by then. It does so 500 ms after the program's first text, or 5 s after its start when it shows
  none or something was typed before it (the host's terminal echoes that, and it is not the
  program's), once per opening, and only if the size changed since the pty was asked for. The step
  goes to the channel or the local pseudo-terminal alone, never to `Actor::size`, the copy of
  the screen or a view, and nothing waits for it. The file has the measurements behind each time.
  - Which clients lose it, measured on Windows 11 against testing/docker: `docker` 27.5.1 on a
    host over SSH; this machine's `docker` 29 behind ConPTY (8 of 8, resized 100 ms after it was
    asked for); and `kubectl` 1.31 on a host, seldom (2 of 136). A server's own shell never did
    (0 of 104), so it is left out, and so are followed logs, which have no size.
  - `kubectl` on this machine, on Windows, lost none of 192. At the rate it has on a host that could
    still be chance, and on Linux and macOS it is the same client behind the same kind of
    terminal: it is told again too.
  - **Podman is told once, when its shell runs, and nothing before** (SSH-396). `podman exec`
    passes sizes on from a loop that ends at its first error, and a size is an error from its
    first look at the terminal until its shell is started. That shell then takes no size at all:
    not the repeat, nor the person's next change of the pane. Seldom at ease (0 of 81, one shell
    at a time), more when the container is busy (9 of 405, eight at once; `podman` 5.3.2, rootless,
    and the same code is in its `main` in December 2026). After its first text none was lost (0 of
    840). So the core holds a size that changes meanwhile (`EarlySize::Held`), the one a pane says
    before the server answers included, and the shell shows its opening size until then.
    - Its first text took up to 13 s on a busy host, so nothing is sent by the clock before 30 s.
      Text after something typed counts when the echo of what was typed does not account for it.
      With 5 s, as for the others, the real test failed 11 of 24 times on a `dockerhost` held to
      0.4 CPUs, eight at once.
    - Not covered: a warning of Podman's own as it starts is text too. The size then goes 500 ms
      after it, which is lost if the shell takes longer than that to start.
    - This machine's Podman is held too. On Linux it is the same program. On Windows and macOS it
      is the remote client, whose loop goes on after an error: read in its code, not tried.
  - `tests/container_first_size.rs` has an SSH server of its own that keeps every size it is
    sent; `tests/container_sessions.rs` and `tests/local_containers.rs` resize the real engine's
    as it opens. All of them fail without it, the real Podman's only now and then.
- **A container's shell is ended when its session is closed** (`src/container_shell.rs`, SSH-349).
  When the client of `docker exec -it`, `podman exec -it` or `kubectl exec -it` goes, what it
  started goes on in the container, holding a pseudo-terminal of the host. The shell is told from
  the others by a mark in its environment: a number of the core's and the shell's own process id,
  which stays through `exec`. What it starts inherits the mark but has another id, so a `tmux`
  server or a `setsid` program is never taken for it.
  - HUP, not KILL: the shell does with its jobs what it does when a terminal closes, and the
    kernel hangs up the program in front. BusyBox's `sh` leaves a job started with `&` running;
    `bash` ends it. Both do so over SSH too.
  - The end script uses only what `sh` has built in: testing/docker's `app` has no `grep`, `tr` nor
    `ps`. It reads an environment line by line, since a variable may hold several.
  - Measured on Windows 11 against testing/docker: a shell ends 0.1 to 0.4 s after its session is
    closed, and five at once in 0.1 to 0.15 s.
  - None found is no answer. Closed as it opens, the engine has the shell's command and may start it
    after the script has looked: one shell was left in CI, and one of 30 here. So the script is run
    again until it ends one or 5 s are up. With `runc` made to wait 0.7 s before it starts a process
    with a terminal, 53 of 60 were left before that and none of 180 after, nor of 120 with 3 s, nor
    of 960 with the host held to 0.4 and 0.2 of a CPU, five closed at once.
  - What remains: a host so loaded that it does not run the script once in those 5 s. Thirty closed
    at once with this machine's `docker` and the host at 0.2 of a CPU left 9 of 240.
  - `docker`, `podman` and `kubectl logs --follow` run on the host and end with their channel, so
    logs are left out.
  - `tests/container_shell_ends.rs` has every real engine, rootless Podman included, and looks for
    the processes in the container by another way than the session; `tests/container_shell_closed.rs`
    has an SSH server of its own that keeps every command, for what is sent and when nothing is.
- One task per session; `Core` methods only send it a command on an unbounded channel, so
  none of them waits. Commands go first (`biased`): a flood does not delay input, a resize
  or an acknowledgement.
- Held back, the actor does not poll the channel at all; an acknowledgement wakes it and the
  next turn reads again.
- What a view gets before its live stream is built in one place (`views.rs`, `Rebuild`):
  the replay of the recent output, then the copy of the screen (`ViewSink::screen`), which
  has no offset.
- An SSH read gathers what the server has already sent, up to a batch, before it goes to the
  views (`gather` in `actor.rs`, SSH-161): one batch per packet (~2.2 KB) cost the app a
  channel message and an acknowledgement each, and a flood ran at 3.7 MB/s. It never waits for
  more, and never passes a batch, so a view stays at most a high-water mark and a batch behind.
- ADR-020's speaking view is kept in `Views` (`may_speak`).
- ADR-019's notice: right after an SSH connection is up, the actor reads
  `Connection::algorithms()` and announces `CoreEvent::LegacyAlgorithms` when
  `Algorithms::legacy()` names any; the directory keeps them in the session's summary. It
  comes before the terminal is asked for, so a session that then fails still said it.
- AUTH-10's key exchanges: at the same moment the actor reads `Connection::hop_algorithms()`
  and `Connection::hop_keys()` and announces `CoreEvent::KeyExchanges` with one
  `HopKeyExchange { hop, name, post_quantum, host_key, login }` per hop (hops from 1), for
  every session over SSH, post-quantum or not; the directory keeps them in
  `SessionSummary::key_exchanges`. `host_key` is a `HostKeyPart` (a key, a certificate, or
  `ClassicalAuthorityTrusted`) and `login` a `LoginPart` (a key, a certificate, a password,
  keyboard-interactive), each carrying the transport's verdict (ADR-029);
  `HopKeyExchange::post_quantum_throughout` is the one rule for "post-quantum throughout"
  (every part of every hop, a login with no key counting neither way), which the desktop's
  adapter sends beside the hops. Whether a name or key is post-quantum is the transport's to
  say; the core adds no list of its own. It is information: nothing is refused.
  `tests/sessions.rs` checks an old server (not post-quantum) and a current one;
  `tests/padlock.rs` the hybrid server's key and certificate, a password, three hops and the
  throughout rule.
- A proven host key (ADR-029, SSH-219): right after the key exchanges the actor follows
  `Connection::proven_host_keys()` (`OfferingHostKeys`, a task that ends with this life of the
  session and takes its offers with it). The directory's entry keeps the `ProvenHostKey`s and
  announces their `HostKeyOffer`s; `Core::add_host_key` finds one by session and hop, adds it
  and withdraws it from every session that has it. Sessions that share a connection share its
  offers. One that joins a connection an agent opened is offered nothing until the server is
  connected to again: that connection asked for no proof. `tests/host_key_offers.rs`.
- A channel that closes with no exit status waits up to a second for its connection to say
  it went down, to tell `Lost` from `Ended`. `kill -9 $PPID` in the test shell is how a lost
  connection is made against the container.

## The copy of the screen (`src/screen.rs`)
- It is the `vt100` crate (0.16). It keeps the normal screen and the alternate one but writes
  out only the one in use; the normal screen behind a full-screen program is written from a
  clone of the screen switched back to it with `ESC[?47l` (which leaves the cursor alone), and
  then `ESC[?1049h` and the alternate one are drawn on top. `alacritty_terminal` keeps both
  screens too, but has no writer: its grid would have to be turned into escape sequences by
  hand.
- The output may stop in the middle of an escape sequence or a UTF-8 character when a view
  attaches. The copy then cannot hold its effect yet, and the view's terminal must be left
  in the same place: a small scanner (`Unfinished`) knows where that sequence started, and
  its start is sent after the drawing, from the recent output; the live stream finishes it.
  The drawing starts with CAN, which ends any sequence the replay stopped inside of.
- What `vt100` does not keep, and a rebuilt view therefore lacks until the program sets it
  again: the scroll region (DECSTBM), tab stops, the character set (`ESC ( 0`, line drawing
  in a non-UTF-8 locale: letters instead of lines), the title, and the attributes saved with
  the cursor. On a resize `vt100` cuts lines where xterm.js reflows them.
- **Rows lost in a resize go as a terminal loses them** (`ScreenCopy::resize`): those below
  the cursor first, then those at the top, the cursor staying on its line. `vt100` alone keeps
  the top rows, drops the cursor's and puts the cursor on the line above; busybox's answer to
  the resize (back to the start of the line, its prompt, the rest of the screen cleared) then
  wrote over that line in the copy, and every view rebuilt later lacked it: a pane one row
  shorter, with the prompt on its last row, lost the command's output above it (seen when a
  grid spread into tabs and gathered back, SSH-138). The scroll is done on a parser of its
  own over a copy of the screen, so that a sequence the output stopped inside of stays as it
  was; the normal screen behind a full-screen program is scrolled by its own cursor.
- Its cost, measured with `spikes/terminal`'s 100 MB flood (the ignored test
  `the_copy_keeps_up_with_a_100_mb_flood`, release build, Ryzen 9 5900X): 97 MB/s plain and
  82 MB/s with colors, about three times what the window draws (29 MB/s); at most 1.1 ms for
  a 32 KiB chunk, which is how long a command waits behind it. Drawing the copy takes under
  0.1 ms and about 3 KB.

## Tests
`tests/sessions.rs` runs against `testing/docker`'s target. A test's view in memory must take
what it was sent from both views in turn when it acknowledges as it takes: a view whose
batches wait unread acknowledges nothing, and holds the session back. Searching the whole
output for a word after every batch of a flood is quadratic: search only what is new.

A unit test that writes a program and starts it writes it with `stand_in::write_program`
(`src/stand_in.rs`). With `std::fs::write` Linux now and then refuses to start it ("Text file
busy"): a process another test starts at that moment holds the file open for writing.

The views are a trait: tests implement `ViewSink` in memory. Against the containers of
`testing/docker`: a shell, a resize, a second view that gets the buffer first, every
transition of the lifecycle, a flood with a slow view; `tests/groups.rs` a group of 50
sessions with the order checked in each.

A rebuilt view is checked by drawing what it got on a `vt100` of its own and comparing it,
cell by cell, with one that watched from the start, at the same offset of the stream: both
got the same live bytes, so any offset after the rebuilt view's `live_from` works and nothing
has to wait for the program to be quiet. A shell and vim fit in the buffer and come out
right from the replay alone; only htop after more than the buffer needs the copy, and its
test checks that the replay alone gets it wrong. htop left alone writes about 10 KB a second:
the test makes it redraw with Ctrl-L, one at a time (each waits for the screen clear its
redraw starts with), or the keys pile up in front of the `q` that ends it. Typing to a
program that is quitting reaches the program: wait for `ESC[?1049l` first.

The speaking view against vim (SSH-144): views that answer the program's queries as xterm.js
does (`Answering` in `tests/sessions.rs`: cursor position, status, device attributes,
DECRQM, DECRQSS, OSC 10 and 11, and focus reports once the program asks for them), each
answering through its own input as it draws, and acknowledging what came before the copy of
the screen only once the copy is drawn, as the page's feed does. vim started with its
defaults asks the terminal several things as it starts (its version, the cursor's position, the colors,
the cursor's style, and XTGETTCAP, which xterm.js does not answer); a view rebuilt from the
replay answers them all again. With the rule, vim's buffer holds exactly what the speaking
views typed. Letting every view speak, or a view speak before it has drawn its copy, makes
vim take the replayed answers as keys and the test fail: it was tried both ways.

The legacy algorithms' notice (SSH-151) is tested against bastion2's 2210, which speaks only
legacy algorithms, and its port 22, which offers better, both with the switch on. The
configuration cannot send a server through a bastion yet, so the test opens its own local
port that leads there through bastion1 (`through_bastion1`, the transport's `Route::stream`).
bastion2 is a jump server and refuses a terminal: the sessions end `Failed` at `Opening`,
after the notice.
