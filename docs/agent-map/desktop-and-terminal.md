# Desktop and terminal

`apps/desktop`: the Tauri app and the React page (ADR-002, ADR-005). Views over the core: it
translates calls and events, and decides nothing.

## State
The app's shell is in place (SSH-18): the window, the activity bar with one view
(Connections), the side panel and an empty tab strip, both themes following the system's and
English and Spanish following the system's language or the settings' choice (SSH-78). Commands are typed and answer when they
panic (SSH-19), and CI fails when `src/bindings.ts` is stale. The connections (SSH-21, SSH-35): a
tree of the personal folder's servers (the directories of `servers/` as folders, each server's
environment type as a badge with its name), a filter over names, hosts, folders, tags and
descriptions with `tag:`, `env:`, `user:`, `host:`, `name:` and `folder:` terms, a context menu,
moves by dragging onto a folder or with "Move to…", and the option to follow the active tab;
added, edited, duplicated, moved and deleted through `spelaionssh-config`; the editor of a Telnet connection says that Telnet is not encrypted (TERM-9).
The server editor (SSH-36) has sections, as WinSSHTerm's connection panel: General,
Authentication (the methods in order, the certificate, the password as a reference), Route (the
network profile by name, the connect timeout, port knocking), Terminal and Session (command,
environment variables, agent and X11 forwarding, keepalive). A value a folder gives is shown as
its placeholder, with the file it comes from (`connection_inherited`); a section the server's
own file says nothing in says so at the top of its tab. The sections are tabs under the
dialog's header (SSH-269): `sectionsFor` gives a protocol's tabs, `sectionOf` the tab a save
problem's field is in (the editor shows it and focuses the field), and `Dialog`'s `tabbed`
keeps the dialog's height while its panel scrolls. The smoke step "the connection editor's
sections are tabs" drives them with the arrows; any smoke step that fills a field outside
General clicks its tab first. The fields later items bring (start
directory, login commands, files, forwards: SSH-120, SSH-121, SSH-123, SSH-73,
SSH-67) are not there, and what the editor does not show is
kept as the file says it. The network profiles (SSH-36): a list and an editor (`ProfilesDialog`),
from the side panel's header or a server's Route section, writing SpelaionDB's file through the
core (`Core::{save_profile, delete_profile}`: its SSM and Kubernetes tables kept, its saved
passwords with it; what the keychain may still have is said in the list). "Run a program first" is
its `[before]` (SSH-405). "Test connection" in either editor saves
first, then shows each part of the route in order (`test_connection`, `test_profile`; the
window's own test is cancelled with `cancel_test` or by closing the editor). Opening one opens a
session in the core and a terminal in a tab (SSH-20): xterm.js, a view of the session over two
Tauri channels, WebGL while on screen and the DOM renderer otherwise or by the settings, its
state as text under it. Its questions while it connects (SSH-22): an unknown server's key with
its fingerprint, a key's passphrase (saying when the one before was wrong), a password, a
proxy's password, a keyboard-interactive question and ADR-021's second connection, each a
dialog in the window that opened it; a changed or revoked key is a blocking error in the tab,
naming the file and line of the stored key, with nothing that accepts it; its "Open known
hosts…" opens Settings' Known hosts searching for that host (SSH-132: `known_hosts.rs`,
`components/KnownHostsPage.tsx`, `src/knownHosts.ts`): the app's accepted keys and trusted
host certificate authorities, each removed after a question that shows the line, an authority
added; revoked keys; the person's own file and each team folder's, read-only. The commands take
no path, only a line and its text, so the page cannot name another file. The MCP agents page's
Security (SSH-64, SSH-299, `agents.rs`, `components/McpSecurity.tsx`, `src/agents.ts`) turns each capability on
per server, apart in its containers, and per cluster entry (SSH-232: `AgentTargetItem`)
through the core; a guarded server or cluster asks twice, and `confirmed_twice` only says the
page asked: the core refuses a guarded server without it (`docs/agent-map/mcp-and-cli.md`). The settings (SSH-48): a floating dialog with categories, as in SpelaionDB (SSH-154), saved by the
configuration in `ssh/settings.toml`; saving broadcasts `SettingsChanged` to every window, which
applies the theme and the side panel's side, and sets every window's zoom to the interface
size. The terminal's, mouse's, tabs' and connections' settings are stored for SSH-20, SSH-23,
SSH-24 and SSH-37 to read; applying them to open sessions and other windows is SSH-149's (a
terminal already takes a new font, size, cursor, scrollback and renderer at once). The X server (SSH-133, `x_server.rs`): saving the settings hands the core its `[x_server]` and display; `at_start` starts it when they say "with the app"; the app runs with `build` + `run` so that `RunEvent::Exit` calls `at_exit`, which stops what the app started. Settings' Connections shows its state with Start and Stop (`XServerControl`), and the arguments are one line split by `settings::argumentsOf`, never a shell. The tabs
(SSH-23): reordered by dragging or Shift+arrows, renamed, duplicated, closed with the question
the settings choose; the session's state written in the tab and in the status line under the
terminal; the two options (a clean exit closes its pane, and the tab with its last pane, on by
default since SSH-263; a server's title names it, made a short plain label); the window's
title from the settings' pattern, set by `set_window_title` from the server's own configuration. The tab's menu reconnects a disconnected or failed session
(SSH-37: `reconnect_session`, `canReconnect`), its questions in that window. The files are
loaded with the settings' keepalive (`load_config` in `sessions.rs`). The smoke test is
there (SSH-26, below).
The keychain around a password (SSH-155): a password question with `canRemember` (its
reference is the keychain and its entry is empty) offers "Remember it in the system keychain",
unchecked, and answers `secretToRemember` when it is ticked; the core saves it once the server
accepted it. `SessionEvent::SecretNotSaved` is a notice over that session's terminal, with the
core's message, until the person dismisses it; the session goes on.
Quick connect (SSH-38, CONN-5): a field over the tree takes `user@host:port`, `ssh://` or
`telnet://`; Enter opens a tab (`open_quick_session`, which the configuration parses) or says
under the field why it is not one. The tab says it is not saved, with "Save connection…": the
connection editor, filled with what was typed; once saved, the tab is that connection's and the
tree selects it. Duplicating a quick tab opens the same target again.
The workspace (SSH-46, WORK-6): each window's page sends its layout (`savedOf` in
`src/workspace.ts`, `scripts/workspace.test.mjs`) 400 ms after its tabs last changed, and
`src-tauri/src/workspace.rs` keeps the open windows' layouts and saves them all, in order, on
one writer thread, through `spelaionssh_core::workspace`. A window the person closes while
others stay leaves the workspace (`window_closing`, called before its tabs close); the last
one closing keeps it and marks the run as ended; on exit the app waits up to 3 s for the last
save. At start the main window's page asks `restore_workspace`: the first saved window comes
back there and the others open, each taking its own. A restored pane is a `Tab` whose session
is `{ kind: "waiting" }`, with a Connect button; it connects by itself only when the core says
so (`RestoredWindowItem.connect`). A quick connection is not saved, and a pane whose connection
is gone is left out. A tab never comes back on another server that took its old path (SSH-339,
SSH-340): `WorkspaceState::moving` makes each move one at a time, from its change of the files to
its `ConnectionsMoved`, numbers it and applies it to the layouts it still holds; the answer to
`restore_workspace` has the layout, the connections it names and the last move both have
(`moves`), all of one moment. The page asks once it hears `ConnectionsMoved`, and applies only the
later ones (`restoreWindow` and `WindowMoves` in `src/workspace.ts`). Every command that moves
servers goes through `folders::moving`. The smoke test closes the app, opens it again, and kills it with the
setting on: both times the tabs wait and the core has no session.
Split panes (SSH-40, WORK-2): every pane is a `Tab` with its session; a split tab is a group
(`src/panes.ts`, tested in `scripts/panes.test.mjs`): its leader is the tab the strip lists
(`stripTabs` shows it as its focused pane, so a tab's id is its leader's: what the tab's menu
or a command does to one pane, not to the whole tab, takes `focusedOf` first, SSH-389), the
group holds the layout, the focused pane and whether it fills the tab. Panes that are not
leaders come after every leader in `Tabs.tabs`, so `moved`, `cycled` and `closed` work on the
strip; closing a leader passes the tab to the next pane. `components/Panes.tsx` draws the
layout with draggable dividers, and a tab that is not split the same way; a terminal refits on
its own (`ResizeObserver`).
**A pane that stays is never
drawn anew** (SSH-290): mounted again, its terminal's view detaches and another attaches, and
what is typed until that one has drawn its rebuilt screen is dropped (ADR-020). So the panes are
one flat list keyed by pane id, in reading order (`placed`), never nested as the layout is, and
the tab's panel is keyed by `panelOf` (`Tabs.panels`), which a new leader takes from the pane
that closed. `scripts/panes.test.mjs` checks both keys; the smoke test marks each terminal
(`markViews`) and finds it again after every split and close (`viewsKept`), and types a line the
moment a pane beside closes. Only gathering tabs into a grid, spreading it and moving to another
window attach views again. A pane that stops being the focused one gives up the keys at once
(`setVisible`), even while the new pane still connects. The panes' keys (`PANE_KEYS` in `shortcuts.ts`) are let through
by a focused terminal's key handler instead of being sent, and the window acts on them.
Each pane's status line (SSH-264) starts with its tab's `name` (the connection's, a container's
or pod's, a local shell's program; never the person's name for the tab nor the server's title),
cut first with an ellipsis and whole in its `title`; the state and the padlock are after it, at
the line's end, in `.session-state`, which the smoke test reads. Before the name, in
`.session-who`, goes the environment type's badge (SSH-268, `.session-badge`), cut after the
name down to `--status-badge-min`.
A server's CPU, memory and disk (ADR-041) go between the name and the state
(`components/ServerFigures.tsx`, `src/serverFigures.ts`, `scripts/serverFigures.test.mjs`), from
`SessionEvent::ServerFigures` or the listing. What is announced is `.session-said`
(`role="status"`, `display: contents`), and they are outside it. They take only the room the
name and the state leave: `.session-figures` is one line tall and wraps, so a figure that does
not fit goes whole. `src-tauri/src/server_figures.rs` has the tree's menu's command and
`InView`: the page says which sessions it shows (`sessions_in_view`, from `tell.ts`'s
`sessionsInView` whether or not the window has the focus; none while the page is hidden) and the
window's events say when it is minimised, which WebView2 does not tell its page.
The connection log (SSH-156): the tab's menu's "Connection log" opens a panel over the status
line (its text stays as it was: the smoke test reads it), with
the core's lines (`session_log`, then `SessionEvent::LogLine` as they come) and "Save to a
file", which writes exactly those lines to the personal folder's `ssh/logs/` and says where
(`save_session_log`). Nothing is written unless the person asks.
The legacy algorithms switch (SSH-159, ADR-019): the server editor's Route section has it (a
folder's value shown as inherited), and says what it costs wherever it is on; a quick
connection has a tick under the field for that session alone (`open_quick_session`'s
`legacyAlgorithms`, never read from what was typed), off again once a session opens, and its
own `quick:legacy:` key, so it never shares a connection with one without.
Scrollback search, links and color schemes (SSH-49): Ctrl+Shift+F (⌘F) or the terminal's menu
opens a search bar over the terminal (`@xterm/addon-search`; Enter, Shift+Enter, Escape), in one
box with it (`.terminal-column`): `.tab-split` around them is a row, with the files or the
containers beside the terminal, and a bar put straight into it is a column of that row (SSH-407).
A link opens on Ctrl+click (`@xterm/addon-web-links`) through `open_link`, which opens only http
and https URLs with a host (`links.rs`, the `open` crate's `that_detached`, the URL one
argument: the page cannot open anything itself). Color schemes: `schemes.rs` lists, saves
and deletes them, and `connection_scheme` gives the one a connection's files name; App keeps
the list and each tab's choice (`src/schemes.ts`'s `chooseScheme`), and a terminal takes its
scheme at once (`TerminalController::setScheme`), so a scheme edited in Settings' Color schemes
shows in the open sessions that use it as it is edited. A name the person lacks says so in the
tab. The server editor's Terminal section and Settings' Terminal (the default) choose one.
Highlighted words (SSH-306, TERM-14): `src/highlight.ts` matches and `src/highlighter.ts` draws.
A pattern never goes to JavaScript's `RegExp`, which nothing can stop once it runs: it is
compiled to a small program whose ways are followed at once (Pike's machine), at most
`MAX_STEPS` a line and rule, and tested against `RegExp` on random patterns. The marks are
xterm.js decorations (the one proposed API used, so `allowProposedApi` is on), which change the
colors of cells and nothing of the buffer: what is copied, searched and in the core is
untouched. `Highlighter` looks at the rows in view and a few beyond, when output is parsed and
at most once a frame, for `FRAME_MS`, and then rests for `RESTS` times what that took: marks cost
xterm.js more than finding them, and a flood with a look in every frame was five times slower
(`measurements/windows-highlight.md`). It leaves cells with
colors of the program's own and the alternate screen alone, since decorations know no buffer,
and keeps one marker a row: each marker costs something on every line the scrollback drops. App
keeps the ids each tab's files name (`connection_highlight`) as it does the schemes, and
Settings' Highlighting (`HighlightPage.tsx`) and the editor's Terminal section
(`HighlightField.tsx`, not for a team folder's) choose them.
Being told when a session finishes (SSH-307, TERM-15): a watch the person starts on one session,
answered once, and as a setting (`[notices] connection_lost`) a connection lost out of view.
- **Knowing it ended** is `FinishWatch` (`src/finish.ts`, `scripts/finish.test.mjs`), one per
  `TerminalController`. OSC 133 is read by the page's xterm.js, as OSC 7 is. Only the mark's
  letter is read: some shells put the command line after it, which must go nowhere. Once a `C` or
  a `D` is seen, silence means nothing; before that, `QUIET_MS` without output, out of view, is
  "quiet", never "finished". The replay of a view being rebuilt says where the shell is and ends
  nothing (`Feed.replaying`). Marks are the server's text: they can end a watch the person
  started, falsely at worst, and nothing else. Keep it so: a server that raises a notice nobody
  asked for is a decision of its own.
- **What is told** is `src/tell.ts` (`scripts/tell.test.mjs`): a `Tell` per session, `watching`
  or `told`, never text of the session. "In view" is `sessionsInView`: the window has the focus,
  no page covers the tabs, and the pane is shown. A clean exit out of view keeps its pane, or
  there would be no tab to say it on. The watch moves with its tab (`MovedTab.tell_when_done`).
- **The system notification** is `src-tauri/src/notifications.rs`, the one place that raises one,
  over `notify-rust` (not Tauri's plugin: its packages for Linux are unmaintained, ADR-039).
  `tell()` in `App.tsx`, which every notice goes through, calls `notify_session` with the session
  and which of the three things happened. The command does nothing unless `[notices] system` is
  on, and takes the name from the core: the page can give no text.
  - *Another use of it* adds a variant to `Notice`, its words to `Texts` and to both
    `locales/*/notifications.json`, and calls `raise`, as an agent's call waiting does
    (`approvals.rs`, ADR-039). The module
    has no setting and no default: the caller checks its own (a session's is off by default,
    ADR-039's on), and that the person is not looking; `raise` returns at once and fails to
    standard error only. The title is a name, or a sentence with names in it (cut and
    kept from breaking the line or turning its direction by `one_line`); the body may hold one too (Linux reads the body as
    markup, and `unmarked` takes that away), but never a command, a path or output.
  - *The language* is what the page shows, told by `applyLanguage` (`set_interface_language`): the
    app does not know the system's languages by itself.
  - *Each system has its trap.* Linux: some services take a notification away when the
    connection that sent it closes, so the last handles are kept. macOS: letting the handle go is
    what sends it, so none is kept. Windows: nothing shows from a build that was never
    installed, whose id Windows does not know.
  - Nothing is raised with `SPELAION_E2E_OFFSCREEN` (SSH-326), so no test shows that one appears.
    To try the Linux side, run it in `dbus-run-session` with a stand-in for
    `org.freedesktop.Notifications`: nothing reaches the desktop.
The file explorer (SSH-53, FILE-2, ADR-010): a panel beside the terminal, shown from the tab's
menu ("Show files"; hidden again from the same menu or the × at the end of the panel's bar,
SSH-277, which gives the terminal the focus back), or a tab of its own with no terminal, from
a server's menu in the tree ("Open files"; `TabSession` `noTerminal`). Either opens its own SFTP channel through the core
(`files_open`, on the route's connection, or a new one for a tab with no session), and closes it
when it goes. The page holds only listings and paths: a file's contents never pass through it.
Only the rows in view are drawn (`rowWindow`, rows `--row-h` tall), so a folder of 50,000
entries is as quick as one of fifty; every action has a key (arrows, Page Up/Down, Home/End,
Enter, Backspace, F2, Delete, F5, Ctrl+Shift+N, Ctrl+., the menu key). A delete is always asked,
naming what goes. Type-ahead (SSH-298, FILE-2) is `useTypeAhead` (`components/typeAhead.ts`),
called first by both lists' key handlers (`FileExplorer`'s and `LocalPane`'s), over
`src/typeAhead.ts` (`scripts/typeAhead.test.mjs`): a character with no Ctrl, Cmd or Alt (AltGr
is a character) selects through the list's own `select`, so the row scrolls into view and
`aria-activedescendant` announces it; a key in a text field is never taken, a space starting a
prefix is left alone, and what was typed starts again when the rows change. A new file list
calls it too. The smoke test types with `driver.pressCharacter`: `typeInto` inserts text,
which raises no key events in a list. A server without SFTP says so in the explorer's status line (SSH-57).
It opens in the server's start directory (SSH-120: `ExplorerItem::home` is
`Files::start_folder`), or in the home folder, saying in the status line which directory it
could not open (`startNotOpened`) until the person goes elsewhere. A shell that did not start
there says why as one of its session notices (`noticeText`).
A terminal and its explorer (SSH-58, FILE-7): `components/TerminalWithFiles.tsx` keeps, for the
tab, the directory its shell last reported, whether the explorer follows it, and a path asked
for from the terminal's menu; states of the page only, kept while the explorer is hidden.
- **The shell's directory** is OSC 7 (`file://host/path`), read by xterm.js in the page
  (`terminal.parser.registerOscHandler(7, …)` in `terminal.ts`), not by the core: ADR-020 keeps
  the core's parser for the screen's copy and nothing else. `reportedDirectory` in
  `src/terminalPath.ts` decodes `%XX` as UTF-8 and leaves a report that is not an absolute
  path, is not UTF-8 or holds a control character. The host is not checked. A view rebuilt
  from the core's buffer reads the reports it replays, so it ends on the latest one.
- **Following** is a checkbox in the explorer's bar (an icon button in a narrow one, an item of its … menu in a narrower one). Each report moves the explorer while it
  is on. Before the shell has reported, the explorer shows a snippet to add to its startup
  file for bash, zsh and sh, checked in bash 5, zsh 5 and BusyBox ash. Its text is the core's
  (`StartupShell::snippet`, through `follow_snippet`): the page never holds a copy. Nothing is
  ever typed into the shell for it.
- **Add to my startup file** (SSH-279), beside Copy, only for a server's own files (not a
  container's): `AddToStartupDialog` shows the shell (switchable), the file and the core's exact
  addition, then `files_add_to_startup_file` asks the core (`Files::add_to_startup_file`),
  which decides and writes everything; the page shows "Added to…" or "already has it" inline
  under the snippet, and an error inside the dialog. Files opened as another account are
  refused by the core.
- **"Open in files" and "Download"** are in the terminal's menu when the server has files
  (`hasFiles`); they show the explorer if it is hidden. The selection is a path when it is one
  line (`textAsPath`), and is resolved by `resolvedPath`:
  - `~` is the home folder;
  - a relative path is taken from the reported directory, else from where the explorer opened
    (where the shell started).

  It is then found through the file client only (`files_locate`, `Files::locate`), never typed
  or run. A folder opens; a file opens its folder, selected; "Download" queues a file or a folder
  as the explorer's own does. A missing path says "Could not find the path: …".
- **The path bar** goes to a path pasted over the whole field at once. A typed path goes the
  same way, so a file's path opens its folder.

The smoke test follows a `cd` with the sh snippet in testing/docker's target, opens a name it
printed and downloads it. Where it checks that nothing is typed into a shell, it runs a `cat`
reading the shell's input meanwhile (`stty -icanon`, so a line with no Enter counts too) and
counts its bytes; it never compares the screen before and after, which a login still drawing
its banner and prompt changes with nothing typed (SSH-288).
Files dropped on a terminal (SSH-150, FILE-10): `components/TerminalDrop.tsx`, inside
`TerminalWithFiles`, listens to Tauri's drop (`onDragDropEvent`). A drop is the terminal's when
the element under it is a `.terminal-host` inside its tab split; the explorer's own listener
takes only drops on its section, so the two never both act. `src/terminalDrop.ts` holds the
logic that needs no window:
- `dropPlan` decides the drop from the files and the reported directory: no files (Telnet, a
  local shell, this machine's container) says so and does nothing; a reported directory is
  where the files go, shown over the terminal while they are over it; without one it asks.
- The drop opens a files channel of its own for the session's server, container or pod
  (`files_open` / `files_open_container` / `files_open_pod`, through `FileExplorer`'s `openFiles`,
  on the session's connection as ADR-021 reuses it), closed once the
  uploads are queued, cancelled or failed: the queue holds what it needs. Then it uses
  `upload_place` and `transfer_upload`, as the explorer does, with the same "already there"
  question (`ExistsDialog`).
- "Upload where?" starts from the explorer's folder when it is open (`BesideTerminal.onFolder`),
  else from the home folder. It takes an absolute path or one under `~` (`typedFolder`) and
  shows `FollowSnippet`, so the next drop asks nothing.
- A guarded server asks first, naming the directory and its type (in the "where" question,
  as a warning).
- A notice at the foot of the tab names the directory and has "Show transfers".

Nothing is typed into the shell. A drop goes to that session only, in an input group too:
uploading to every member is not built. The smoke test drives it with Tauri's own
`tauri://drag-*` events, emitted from the page:
- before the snippet, the drop asks where;
- after a `cd`, three files and a folder arrive there, while a `cat` reading the terminal gets
  0 bytes;
- a local shell says it has no files.

A real drag from Explorer, Finder or a Linux file manager is not driven by the smoke test.
The transfers panel (SSH-55, FILE-4): a view of the side panel, "Transfers" in the activity bar
with the count of jobs that still have work. It lists the core's queue (`transfers_list`) and
keeps it from `TransferChanged`, which every window receives; `followQueue` in
`src/transfers.ts` lists it once the window listens, and its `QueueKeeper` makes sure a listing
that answers late never brings back an older state.
Pause, resume, retry (`Core::resume_transfer`: a failed job holds no connection, so its
server's files are opened again, asking in that window what a new connection asks; SSH-204),
cancel, and "Clear finished", which tells every window (`TransfersCleared`). The explorer's "Download" queues a file or a folder to
the system's Downloads folder under its remote name: Rust picks the local path
(`transfers::local_name` refuses a name that would be a path or a device here), and asks first,
once, when something is there already (replace, newer only, rename, continue, skip). The queue's commands are
async: the core starts its transfers as tasks of the runtime.
With two windows (SSH-172) the smoke test makes a sparse 1 GiB file on its server, downloads it
from the first window's explorer and pauses it at once, sees it paused in a second window,
cancels it there, sees it cancelled in the first, and clears it from the second, which empties
both lists. The download goes to the Downloads folder (on Linux the smoke test's own), and the
file is removed after.
A list draws only the rows near its view, and other runs leave files in a shared server's home
folder: a smoke step finds a file of the server's list with `serverFileRow`, which scrolls to it.
Comparing the explorer's two folders (FILE-11): `components/CompareDialog.tsx`, opened from the
explorer's bar while the local pane shows, over `src-tauri/src/sync.rs`, which holds the core's
comparison by a number until the dialog or its explorer closes (closing it stops the reading).
The rows never cross whole: the dialog asks for those near the view (`compare_rows`), and every
change of the choice is the core's answer (`ReviewItem`). `sync_start` names the revision shown,
and the guarded question is the core's refusal (`mustConfirm`), never the page's guess. The job
is one line of the transfers panel; what it skipped or failed is asked for when shown
(`transfer_sync_problems`). `src/compare.ts` holds the texts.
A host's containers (SSH-95, CONT-1 to CONT-4): `components/ContainersPanel.tsx` beside a
pane's session (`.pane-content`, the tab's menu or Ctrl+Shift+K), over `src-tauri/src/
containers.rs`, whose commands only carry the person's choice to the core, which checks every
name and builds every command (ADR-022). A container's session is a `Tab` whose `container`
says which one, so a split or a duplicate opens the same container again on the host's
connection; a change asks first, twice on a guarded environment (`src/containers.ts`,
`scripts/containers.test.mjs`). What is typed before a container's shell prints its prompt is
lost, so the smoke step waits for the prompt before typing.
When the panel opens its filter takes the focus (the list is not there until the listing
arrives); when a listing arrives the list takes the focus only from the panel or from nowhere.
Taking it from a new shell's terminal, as it once did, sent the rest of what was being typed
there to the list (SSH-260). Opening a container's shell beside keeps the panel as it was, its
containers listed (SSH-290); the smoke step checks that, and that the shell has the focus.
A container's tab moves to another window with its container (`MovedTab.container`), and is
left out of the saved workspace like a quick connection: restored, it would be the host's.
A container's files (SSH-97, CONT-5): the panel's "Files" opens a pane or tab with no terminal
(`containerFilesTab`), and the files panel beside a container's shell shows the container's,
not the host's; `FileExplorer` with a `container` calls `files_open_container`. What the
image has no program for (`ExplorerItem.unavailable`) is turned off in the menu, its keys and
the new-folder button, and a note above the list names the programs. An image with no shell,
or no `stat`, fails to open saying so (`CommandError::ContainerNoShell`, `ContainerLacks`).
A pod's files (SSH-105): "Files" in a host's Kubernetes tree's menu opens a pod's default
container's files (or a container row's own) in a pane or tab with no terminal (`podFilesTab`, which splits into the
pod's shell), and the files panel beside a pod's shell or logs shows its container's.
`FileExplorer` takes `inside` (`FilesInside`: a container or a pod, `filesInside(tab)`) and
calls `files_open_container` or `files_open_pod`.
The files panel's sizes (SSH-266): a `Splitter` between the terminal and the panel
(`TerminalWithFiles`, `.files-splitter`) and one between the two lists (`FileExplorer`,
`.files-sides-splitter`), both dragged, moved by the arrows when focused and put back by a double
click. The logic is `src/filesPanel.ts` (`scripts/filesPanel.test.mjs`): the panel's width clamped
between its minimum (one list, or two and their splitter) and the terminal's, each keeping a share
of the room when there is not enough for both minimums; the lists half each by default. The
minimums and the default are tokens (`--terminal-min-w`, `--files-list-min-w`, `--files-panel-w`)
the components read with `getComputedStyle`. What the person chose is the window's
(`filesSizes`, read by every tab's panel), saved with its layout (`savedOf`'s `FilesSizes`, the
store's migration 6) and restored at start; the width chosen is kept as it was when the window
shrinks, so it comes back when it grows. A list too narrow for its columns gets `data-columns`
(`components/fittingColumns.ts`, from `--files-name-min-w` and the columns' tokens) and hides them
from the right.

Both path bars are `FilesBar` (`components/filesBar.tsx`), given their controls as a list, so a
control is the same in the bar and in its menu. `barForm` (`src/filesPanel.ts`) chooses the form,
each only where the one before does not fit: tick boxes with texts, icon buttons (SSH-380), or as
many of them as fit and a "…" button whose menu has the others (SSH-385; `STAYING` is who stays
longest, `--files-path-min-w` what the path keeps). The texts' widths are measured, so a new control
or language needs no number. The focus stays on a control that changes, passes to "…" when it goes to
the menu and comes back with it. A smoke step that uses a control accepts its forms (`data-narrow` is
on the bar in the last two): CI's window is narrower.

The panel under the terminal does not exist, so there is no horizontal one. The
smoke step drags the panel's splitter, moves it with an arrow, resets it, and checks both lists
over their minimum with this computer's shown.
The local pane and drag and drop (SSH-54, FILE-3): the explorer's "This computer's files"
button shows `components/LocalPane.tsx` on its left (its share of the panel the person's, SSH-266), listed by the core (`local_files`, over
`local_home`, `local_list`, `local_join` and `local_up`); nothing of a file is read in the page.
A drag is the pointer's own (`src/fileDrag.ts`, `scripts/fileDrag.test.mjs`): a row pressed and
moved past a few pixels, and let go on the other side's list or on a folder row there
(`data-drop`, `data-folder`, `data-name`). A local entry dropped on the server's side is uploaded
(`upload_place`, then `transfer_upload` into that folder), a server's entry dropped on the local
pane is downloaded there (`download_place` and `transfer_download` with its `folder`); what is
there already is asked once for the whole drop. Files from the system's file manager arrive by
Tauri's own drop (`onDragDropEvent`, its position in physical pixels): the webview's drag and
drop stays Tauri's, so HTML5 drag and drop is not used anywhere in the app. Dragging out to the
file manager is not done.
Uploading without dragging (SSH-357, FILE-3): a row of the local pane has a menu whose one item
uploads it into the folder the server's side shows (`dropped`, as a drag does), and the server's
menu and Ctrl+U choose files or a folder in the system's dialog, opened from Rust
(`browse_to_upload`), whose paths go through the same `upload`. The smoke test drives the local
pane's menu; it never opens the system's dialog. When an upload the explorer queued ends, the
server's folder is listed again (what the status line says stays); when a download ends, the local
pane's.
The panel is also the palette's "containers" command, with Ctrl+Shift+K as its fixed keys.
This machine's containers (SSH-183, CONT-13): the same panel (`ContainersOf` `{ kind: "local" }`)
as a view of the side panel, "This machine's containers" in the activity bar and the palette's
`local_containers`, over `local_engine`, `local_containers`, `local_container_action` and
`open_local_container_session`, which use `LocalEngines::default()` (the person's own `PATH` and
environment). Both are there only when `local_engine` (the engine found on the `PATH`, nothing
run) names one; the page asks once when the window starts. A change asks once (this machine has
no environment type). A shell or the logs open in a tab of their own, a `Tab` with the key
`THIS_MACHINE` (`local:containers`, which no configuration id can be) and `container.on` set to
`"local"`, so a split, a duplicate or a moved tab opens it again on this machine. The smoke step
opens testing/docker's target (`SMOKE_LOCAL_CONTAINER`, `SMOKE_COMPOSE_PROJECT`) where the runner
has an engine, and checks that neither the activity bar nor the palette offers it where none is.
A host's Kubernetes (SSH-100, CONT-8): `components/PodsPanel.tsx` beside a pane's session, from
the tab's menu ("Kubernetes") or the palette's `pods`, over `src-tauri/src/kube.rs`
(`host_kube_contexts`, `host_kube_namespaces`, `host_kube_workloads`, `host_kube_pods`,
`open_pod_session`, `open_workload`), all through the host's own `kubectl` (`Kubectl::on_host`);
the page passes a workload's selector back, never a command. The panel is one tree (SSH-262,
`src/podTree.ts`, `scripts/podTree.test.mjs`): contexts → namespaces → pods → a pod's containers
when it has more than one. `treeRequests` says which listing an expansion needs (a context's
namespaces; a namespace's pods with `host_kube_pods`, every pod of it, and its workloads with
`host_kube_workloads`, asked together), `treeRows` the rows with a note where a level is asked,
failed (`kubectl`'s error in place) or empty, and the filter. A pod's workload is the core's
(`Pod::owner`, from the controller reference: a replica set's deployment is its name less the
`pod-template-hash` label), and "Open all pods of {workload}" finds the workload's selector among
the namespace's (`workloadOf`). A double click or Enter opens a pod's shell in its default
container, or a container row's; the menu (`podActions`, `components/Menu.tsx`) holds Shell,
View logs, Forward a port… (the person's `kubectl` only), Files (a host's only) and, on a pod of a
workload, Open all pods of it. "Open in" stays at the bottom of a host's panel. A pod's session is a `Tab` whose
`pod` says which one (`src/pods.ts`), so a split, a duplicate or a moved tab
(`MovedTab.pod`) opens it again, and it is left out of the saved workspace. "Open all" is
`open_workload`: the core's `open_pods_grouped` over the workload's running pods, which the page
lays out as one tab of tiled panes (`workloadOpened`); on a guarded server the panel asks first
and passes `agreed`. Input groups (ADR-009): the page reads `input_groups` at start and again
at each `groupChanged` event (the latest answer wins), and `groupMark` puts the marker, with
the group's size and how many are not connected, in every member's pane header; a paste of
several lines in a member names the group's size. Only what SSH-100 needs of groups is here:
joining, leaving and the group's own controls are SSH-43's. The smoke step needs testing/docker's
`--profile kube` (`SMOKE_KUBE`, kubehost); without it the step says it was skipped.
The person's own clusters (SSH-101, CONT-7): the same `PodsPanel`, given `of: { kind: "local" }`
(`PodsOf` in `src/pods.ts`), as the side panel's view "Kubernetes", offered (activity bar and
palette's `kubernetes_panel`) only where `local_kubectl` finds the settings' program, asked again
when the settings change. Every `kube.rs` command takes `key: null` for the person's `kubectl`
(`Kubectl::from_settings` over `settings::current()`), which opens pods with the core's
`open_local_pod` / `open_local_pods_grouped`; their tabs carry `THIS_MACHINE_KUBE`
(`local:kubernetes`, which no configuration id can be), so `podKey` reopens them through the
same `kubectl` on a split, a duplicate or a move. A pod's port is forwarded only there
(`forward_pod_port`, `Kubectl::port_forward` into the core's `Forwards`, shown in Forwards): a
host's `kubectl` would listen on the host. The filter (in `treeRows`) keeps a row whose text and
its parents' hold every word, and the rows above it, a row kept only for what is under it shown
open; each pod's text is lowered once, and `.pods-row` has `content-visibility: auto`: a
2,000-pod filter is tested in `scripts/podTree.test.mjs` to take under 8 ms. The smoke step
writes its own kubeconfig for testing/docker's k3s (`SMOKE_K3S`) and names `SMOKE_KUBECTL` in the
settings, and drives the tree from the keyboard (the arrows, Enter, Shift+F10 for the menu);
without a `kubectl` or the cluster it says it was skipped. The host's step double-clicks a pod
and uses its menu's Files and Open all pods of trio.
Not here: a pod's files (SSH-97).
The MCP agents page (SSH-299, SSH-261, MCP-5): the app's one full page, laid out as SpelaionDB's
MCP page (`components/McpPage.tsx` with `FullPage.tsx`'s header, banners and panels and the
`Segmented` sections). The activity bar's "MCP agents" (`SidePanel` `agents`, always right above
Settings) and the palette's `agents_panel` (Ctrl+Shift+Y) open it: `App.tsx` draws it instead of
a side panel and sets `hidden` on `<main>`, so the sessions stay mounted and their terminals are
told they are not visible (`refit` does nothing without a size); a change of the tab in front or
of the number of tabs leaves it for the connections, and so does its button again (`pressed`,
`toggled`). The section is kept in `App.tsx`; with proposals waiting the button opens Activity.
Settings has no MCP agents category. Configuration (`McpConfiguration.tsx`, SSH-300):
`mcp_clients` lists each client's file, state and texts to copy, `mcp_client_change` gives the
change to show, and `set_up_mcp_client` writes it by its fingerprint. Security: `McpSecurity.tsx` (below). Activity:
`McpActivity.tsx`, the waiting approvals (`useWaitingApprovals` and `ApprovalBody` of
`Approvals.tsx`, the cards' own answer), the waiting proposals, and the app's one audit list.
The header's state is the latest audit entry (`agent_audit` with `limit: 1`): the last call;
with none, how many clients are set up. Then `agent_audit`'s calls, newest first, as a table. Every filter and the text search go to the core in `AuditFilterItem`
(`search` is a `LIKE` with its wildcards escaped in the store); "Load more" asks for what is
`olderThan` the last row shown, the store's sequence, a cursor that stays right while
`spelaionssh mcp` appends. The page asks for one more than a page (`AUDIT_PAGE` + 1) to know
whether there is more (`src/agentActivity.ts`, `scripts/agentActivity.test.mjs`), and only the
latest question's answer is shown. It reads when it opens and on Refresh: no polling, no file
watcher, no event. The smoke step appends 450 calls to the person's `ssh/state.db` with
`node:sqlite` while the app runs, as the MCP process would, and pages, searches (`%` literal)
and filters. `RecordedCalls` shows `Events` or `AgentSessions` (SSH-301, `agent_audit_sessions`),
and a session opened is `Events` with its id in the filter. The count is the page's `total`, of
every call the filters keep. `ExportEvents` asks for the file and calls `export_agent_audit` with
the same filter; the core ignores its page. `ClearActivity` (SSH-317, ADR-038) is "Clear log…",
off while `agent_audit_clearable` finds nothing, whatever the filters keep: it is asked again when
the dialog opens, and `clear_agent_audit` gets its `upTo`. Then everything is read again with no
filter and no session open, and the header too (`onCleared`), which asks with `callsOnly`: the
record of a clearing is a row, with its own text from `cleared`, but no call. `guide-shots.mjs` pictures the page's three sections.
Agents' proposals of connections (SSH-276, ADR-035 §6): `src-tauri/src/proposals.rs` holds the
core's `Proposals` (opened once, at setup) and its commands, `waiting_proposals`,
`proposal_review`, `accept_proposal`, `refuse_proposal`, `proposal_marks` and
`clear_proposal_mark`; `agents::set_propose_connections` is the switch in the MCP agents page's
Security (`McpSecurity.tsx`, saved at once through the core). A thread compares the waiting proposals'
ids every 2 s and emits `ProposalsChanged` when they change, since `spelaionssh mcp` is another
program; it opens nothing. `App.tsx` keeps the waiting list for the activity bar's count and
`McpActivity.tsx`'s list above the calls; `ProposalReview.tsx` is the review, built like the
importers' preview. Every decision is the core's review: which connections are flagged and
ticked, the ids, the destination's rules (a bad one is the typed `proposalDestination` reason,
shown under the field), what is written. `src/proposals.ts` words the flags, the summary at the
top, what a connection reaches and what adding did (`scripts/proposals.test.mjs`), each
`NotAdded` in both languages as `importFrom.ts` words the import's report. The tree reads
`proposal_marks` for its small mark (`Sidebar.tsx`), and the editor shows the line and Clear
the mark (`ConnectionDialog.tsx`). The smoke step turns the switch on, proposes two batches
through the built `spelaionssh mcp` (`smoke/agent.mjs`; `smoke/build.mjs` builds the CLI too,
`SMOKE_CLI` to name another), reviews one (a duplicate of `changed`, a password inherited from
the destination's `_folder.toml`), adds the ticked and refuses the other.
Approval in the app (SSH-217, ADR-034): `src-tauri/src/approvals.rs` opens the core's
`ApprovalEndpoint` at start (`ApprovalsState::start`, inside the app's runtime, which keeps its
tasks) and closes it at `RunEvent::Exit`; `approval_endpoint` says whether this app answers
(`taken` when another program holds the address: the agents page says so), `waiting_approvals`
lists the questions and `answer_approval` passes the person's answer (`false` when the
question already ended). Each notice emits `ApprovalsChanged`, and a new question asks every
window not in front for attention (`request_user_attention`, informational), never the focus.
With no window in front and `approval_notice` on in the person's `agents.toml`, read again then,
it also raises `Notice::Approval` (ADR-039, SSH-318), which holds the client's name, the server's
or the cluster entry's, and the kind of call: `waiting` builds it, and nothing else of the call
has a way in.
`src/approvals.ts` follows them, through the generated commands and events
(`scripts/approvals.test.mjs`).
`components/Approvals.tsx`, beside `Prompts` in `App.tsx`, draws one card per question at the
bottom right, above every layer (`--z-toast`) and every dialog, with exactly what would run or be sent and, for
input, the shell's screen as the server sent it, and the time left, counted down from the
question's `leftMs` on the page's own clock; it is not a dialog, takes no focus, and its three
answers (`ApprovalButtons`, the Activity's too) are plain buttons, so no key typed elsewhere
answers it. A modal dialog makes everything outside it inert, so the cards are a portal into one
live region, always mounted, which `src/approvalsPlace.ts` moves into the dialog in front
(SSH-351, `scripts/approvalsPlace.test.mjs`): `Dialog` says when it opens and closes, the latter
in a layout effect, before React removes the dialog with the region in it. `showModal()` is
called only by `Dialog`, or the cards would stay behind. The cards cover nothing of a dialog
(SSH-375): `makeRoom` marks the one in front `data-makes-room` when they would, with their height
in `--approvals-h`, and it is centered in what is left above them until no card is left; in a
dialog the cards take half the window at most, and a card alone shortens its command, never its
buttons. The smoke test's `coversNothing` checks each button and the Tab order at 600 × 400
(`driver.viewport`, CDP only: on Linux, only at the window's own size). A dialog never gives the focus back to a
card (`focusToGiveBack`): an Enter still held would answer it. The third, `refuse_and_make_agents_read_only`, refuses in the core first and then
writes the file; when that fails the card says so. The agents
page's server place has the box "Approve each in the app" (`SERVER_SWITCHES`, `Switch` in
`agents.ts`); `turnsOn` counts turning it off, so a guarded server asks twice for that, in words of
its own: `guardedQuestion` gives both dialogs' texts for each case (SSH-353), and says so when
agents may do nothing there, where the list would be empty. It takes the rules that hold for every
agent: with every write asked about, or every agent read-only, it says that too (SSH-375). What holds for every agent is `McpEveryAgent.tsx`, at the
top of the Security: `loosened` in `agents.ts` finds where turning one off loosens something, as
the core's `first_loosened`, for the question that says what comes back and the second one for
guarded places; `AgentRulesChanged` makes every open page read them again. The smoke step turns it on for a server, approves one
command sent through the built `spelaionssh mcp` (`startAgent` in `smoke/agent.mjs`) and
refuses another, then answers two with dialogs open (`approveOverDialogs`). `spelaionssh mcp`
asks nothing, so the server's login must be kept: the
follow login's key where testing/docker gives it, else (CI's Windows runner, its own OpenSSH
with cmd) the smoke's user with its password given once in the app as the named secret
`keychain:smoke-approve`, removed at the end. Its commands are the shell table's `approved`
and `refused`.
Cluster entries in the tree (SSH-199, CONT-11): `ConnectionTree::clusters` lists each layer's
entries with a state the configuration answers (`ClusterStateItem`: ready, untrusted, to review,
missing values, invalid with its typed `InvalidClusterItem` (SSH-250, worded by
`invalidClusterText` in `src/invalid.ts`), gone, unreachable; a file that does not load is
`Broken`), read as generated;
`tree.ts` puts them after each layer's servers as `cluster` rows. Opening one is `open_cluster`
(through `reloaded`, so a pulled change is seen): `teamFolderChanged` shows `ReviewChanges` and
retries on accept, a `missingVariables` reason asks with `MissingValues` (`of: { kind: "cluster" }`,
`give_cluster_values`), and a resolved entry becomes `PodsOf { kind: "cluster", tab, opened }`:
`clusterHost` (`src/clusters.ts`) makes the tab its pods open from, the server's or
`THIS_MACHINE_KUBE`, with the entry's guarded type; `PodsPanel`'s tree starts open at its
context and namespace (`newTree`), keeping them even when unlisted so `kubectl` says what is
wrong, and selects its workload's first pod (`startPod`). Leaving the view goes back to the person's own clusters. `ClusterDialog` edits
`ClusterFields`, which has no field for a `kubectl`, a kubeconfig or a credential, and saves
with `add_cluster` (where, by `savePlaces`) or `edit_cluster`. The smoke step opens a team
folder's entry at its namespace, then pulls a namespace change and expects the review first.
Copy and paste (SSH-24): each system's keys, the terminal's menu, the mouse's buttons and
select-to-copy as the settings say, and a paste of several lines that waits for the person,
saying so on a guarded environment. A session on legacy algorithms names them in an amber
banner over its terminal while its tab is open (SSH-151, ADR-019), from
`SessionEvent::LegacyAlgorithms` or the session's listing for a window that comes later.
Beside a session's status a padlock says what it agreed (AUTH-10, the owner's design of
2026-12-08), from `SessionEvent::KeyExchanges`, the legacy algorithms and the listing: closed
and green when every hop's key exchange is post-quantum, closed and amber with an exclamation
mark when one is not (`lockedWarning`, drawn in `Icons.tsx` over Lucide's lock, so the two
closed padlocks differ in shape too), open and red when the session uses a legacy algorithm; its `title` says what the
colour means, then a line per hop with its key exchange, host key and the person's login, each
post-quantum or not as the core said it (`KeyExchangeItem.hostKey`, `.login`, SSH-221), and,
when the core's `postQuantumThroughout` says so, that the session is post-quantum throughout.
The colour stays the key exchanges' alone (ADR-029). It is the icon alone, as the owner asked: no text beside it; its name is
its `aria-label`. It takes no room from the terminal: a banner per pane was
tried first and failed the smoke test's pane sizes on the Windows runner, whose OpenSSH
agrees a classical exchange. Nothing dismisses or configures it. A legacy algorithm keeps
its own banner too (ADR-019: never silent). Every tab's tooltip says
each hop's exchange too. `src/keyExchange.ts` (`scripts/keyExchange.test.mjs`) picks the
tone and the words. No text may call a connection safe against quantum computers: host keys
and user keys are classical, and the indicator's detail says so.
A post-quantum host key the server proved (ADR-029, SSH-219) is offered over the terminal, in
the quiet banner of a quick connection (`components/HostKeyOffers.tsx`, `src/hostKeyOffers.ts`,
`scripts/hostKeyOffers.test.mjs`), from `SessionEvent::HostKeyOffers` or the listing: its host
and fingerprint, that the host is then asked for it alone and that SpelaionDB older than 0.21.0
will refuse it, and "Add the key" (`add_host_key`, by session and hop); for a team's host,
"Copy the line" and the team's file. It stays until added or dismissed in that window, and an
error of adding it is said in it. The smoke test's step uses testing/docker's hybrid listener
with both keys (`SMOKE_HYBRID_BOTH`).
The servers at hand (SSH-137, CONN-9): `src-tauri/src/at_hand.rs` carries the core's
`AtHand` (`at_hand`, `pin_connection`, `unpin_connection`, `AtHandChanged`) and records a session
the person opened (`open_session`), a move and a deletion. In the page, `useAtHand`
(`components/AtHand.tsx`) reads the listing and the list again on `ConnectionsChanged` and
`AtHandChanged`; `src/atHand.ts` (`scripts/atHand.test.mjs`) leaves out a key that names no
server that loads, lays out the Servers menu (`serversMenu`, and `menuItemsOf` for the page's
`Menu`) and says what opening one asks first. The side panel shows them above the tree
(`AtHandList`, hidden while the filter has words), the palette before anything is typed, and the
title bar's Servers menu; the "Servers menu" command opens it from the keyboard. All three open
through App's `openAtHand`:
a team folder's server with changes to review shows `ReviewChanges` first and opens once
something was accepted; any other opens as from the tree. Whether there are changes is asked of
the core when the server is opened (`team_folder_review`, `openingOf`), never read from the
window's tree, which may still say a change just accepted is there (SSH-242): a change on disk
reaches it only at the files' watcher's next look (every 2 s). Not built: the taskbar's jump list and
the dock's menu, which need `unsafe` code or a dependency nobody has reviewed: ADR-032 has
them wait for a signed package identity on Windows and a Tauri API on macOS, and brings the
setting that keeps recent servers out of those places with them.

The window's own title bar (SSH-235, `components/TitleBar.tsx`): `build_window`
(`src-tauri/src/windows.rs`) builds every window with no system decorations on Windows and
Linux, and on macOS with the overlay title bar style and its title hidden, so the traffic lights
stay native over the bar's left end. There is no native menu anywhere. The bar is the first row
of `.app`'s grid; it holds Servers (a page `Menu`: `Menu` has separators and submenus for it)
and the search (opens the palette), then minimise, maximise or restore (read from
`isMaximized` on every resize) and close (App's `closeWindow`, which asks first as the system's
close does, then `close_window`). New connection is the side panel's only (SSH-271): the smoke
test checks the bar has none. Its empty parts carry `data-tauri-drag-region`: Tauri moves the window from them and maximises on a
double click. The capability grants only `core:window:allow-minimize`,
`allow-toggle-maximize` and `allow-start-dragging` over `core:default`. It is a toolbar with one
tab stop and the first region of `regions.ts`. The smoke test checks no decorations and no menu
bar (Windows: `GetMenu`; Linux: the window's inside as tall as the page), maximise and restore
(Windows only: xvfb has no window manager), the search and the Servers menu. Windows 11's snap
layouts flyout on the maximise button is not there (ADR-037).

Input groups chosen in the window (SSH-43, WORK-4, ADR-009): the core holds the groups and
repeats what is typed; the page never fans out keys. `join_group(session, group, agreed)` and
`leave_group` (`sessions.rs`) beside `input_groups` (`kube.rs`), which every window reads again
at each `groupChanged`, and once its listener has registered (`followGroups`, SSH-285): a group
made while a window opened, before it listened, is announced to nobody there. Members are chosen from a tab's menu ("New input group with this tab"
puts all its panes in a new group; "Add to input group N" joins a group of any window), the
palette (`group_tab`, `leave_group`), and a folder's menu in the tree ("Put its open sessions in
an input group": the connected sessions of its connections, at any depth, in every window;
`src/inputGroups.ts`). A server that asks first comes back as `GroupMustAsk`: the window
gathers them and asks once, naming each and the group's size, and joins them with `agreed` only
on yes; the core decides who must ask. Every member's pane header says its group's number and
size (`groupMark`) with the one action to leave it, and its tab says the group.

The command bar (SSH-44, `components/CommandBar.tsx`, `src/commandBar.ts`): the palette's
"Show or hide the command bar" opens it under the workspace. It lists every session that takes
input (`list_sessions`, read again whenever a session's state changes; a container's logs left
out; two of the same name numbered), each with a box to tick, then the line. `send_line`
(`src-tauri/src/command_bar.rs`) answers a `LineOutcome`; `mustAsk` opens the question naming
the production servers, and only its yes sends with `agreed`. ↑ ↓ walk `command_history`
(put back in the field, never sent on their own); Escape closes it. Nothing of a session's
output passes through it.

Snippets (SSH-73, `src/snippets.ts`, `components/SnippetDialog.tsx`,
`components/SnippetsPage.tsx`, `src-tauri/src/snippets.rs`): App loads `list_snippets` at the
start, again on `connectionsChanged` (a pull, trusting a folder, accepting its review) and when
Settings' Snippets changes them. `SnippetLibrary::team` holds the trusted team folders'
snippets (ADR-031): read only in Settings, offered in the palette as "Send team snippet: …"
(an `Offered` of kind `team`), never bound to keys, pinned or given to the runner.
`preview_snippet` and `send_snippet` take a `SnippetSourceItem`: `own` carries the person's
line, `team` only the folder and id, so the page never hands the core a team's line;
`SnippetRefusal::Team` says why one may not be used now. The palette lists the snippets whose names match
once something is typed; choosing one opens `SnippetDialog` (the session in front, its input
group from `input_group_of`, or ticked sessions, with `preview_snippet`'s line for each before
Send). A snippet's button (`.snippet-bar`, above the workspace) or keys send it to the session
in front at once; anything but a plain send (a production server, a value it lacks, nothing in
front) opens the dialog instead. A value the core refused (SSH-238, SSH-245) is the
refusal `refused`, worded by `refusedSnippetText`: the preview says it and Send stays off. `boundSnippets` gives keys only to snippets no command, pane or
earlier snippet has, and `setSnippetKeysInForce` lets them through a focused terminal. The
editor's "Login commands" is a text of one command per line (`loginCommandsOf`).

Several servers at once (SSH-138, WORK-10): `src/openMany.ts`. A folder's menu in the tree, and
the button beside the filter for what it shows, open every server that opens in a terminal (not
one whose file does not load, nor one that opens in its own tool) as tabs, as a grid in one tab,
or as a grid in one input group. More than `[opening] ask_above` (default 10) asks first with
their list. Every tab or pane is there at once, its session `opening`; sessions start
`OPEN_AT_ONCE` (4) at a time through the same `open_session` as one server; it answers at once
and connects after, so each turn lasts until the session's state leaves `connecting`
(`whenSettled`). A failure or a question holds only its pane, and the questions are the usual queue. In a group, each session
joins once it is connected (one join after another, the first making the group; one whose host
cannot be reached stays out); a server that asks
first is asked only after every session of the batch has opened, one question per server, in
turn (`Grouping.next`), so its question never shows over a connection's. Nothing is retried. A
grid's tab menu gathers every tab of the window into it and spreads it into tabs (palette:
`gather_tabs`, `spread_panes`): only where the views show changes, the sessions stay and each
terminal attaches again. The same menu adds the focused pane's row or column (`rowOf`,
`columnOf`: the panes level with its middle) to the tab's input group, or a new one, and takes
it out.

Several servers chosen in the tree (SSH-230): `src/chosen.ts`. The side panel keeps the row in
focus as its `Selection`, and beside it a `Chosen`: the servers' `keyText`s and the anchor a
range starts from. `chose` is the one place a click or key changes it (`only`, `toggle`,
`range`, `move`); a folder is never chosen. While any is chosen the rows show selected as
chosen (`showsSelected`), the tree is `aria-multiselectable`, and a menu opened on one of them,
when they are more than one of those shown (`menuOfChosen`), is the three "Open all…" items of
`openManyItems` for `chosenServers`, in the tree's order. Enter, F2, Delete, dragging and every
other menu act on the row in focus. The modifier is Ctrl, ⌘ on macOS (where Ctrl+click is the
right button), except Ctrl+Space. Nothing chosen is saved.

The command runner (SSH-139, `src/runner.ts`, `components/RunnerDialog.tsx`,
`src-tauri/src/runner.rs`): opened from the palette (`run_commands`) or a folder's menu in the
tree, which ticks that folder's SSH servers. It plans with `plan_run`, shows each server's line
with the guarded ones apart (a refused value is the plan's refusal `refused`, SSH-245, said
before any review), and starts with `start_run` (`servers`); a `mustConfirmGuarded`
answer opens the second question, and only its yes starts with `serversAndGuarded`. The table
reads `run_state` once its `RunChanged` listener has registered and again on each one for its
run, and drops an answer older than the one shown (`followChanges` in `src/follow.ts`,
`scripts/follow.test.mjs`): a command that ended before the listener was there left its row
"Running" for good. A row's output (`run_output`) is read once its command ended. Run again, Stop, Save (`save_run`, a path typed) and Close
(`forget_run`: nothing is kept). Its output is a result, not a session's: it is the one
command output a page holds in state. Why a row never ran is `NotReachedItem` (SSH-246),
worded by `notReachedSaid` with the session's `failureText`; a plan's `invalid` and `unknown`
refusals carry a `SnippetProblemItem` and a `CommandError` (`snippetLineSaid`, `errorDetail`),
and `scripts/runner.test.mjs` words every kind in both languages. The smoke test runs `echo runner-${server.port}` on
"Smoke password" from the palette and reads its row and output.

Local shells (SSH-108): `open_local_shell` (the settings' shell, reloading the configuration
first) and `local_shells` (the shells found, for Settings' list). A tab of the settings' shell
has the key `LOCAL_SHELL_KEY` (`local:`, which no file's id can be); `isLocalShellTab` makes
duplicate and split start a new shell instead of `open_session`, and `savedOf` leaves it out of
the restored workspace (nothing is run again on its own). A saved local shell is a personal
server with `protocol = "local"` and opens with `open_session`. The editor offers "Local shell"
only for the personal folder and hides host, route, session, files and forwards for it.

## Where things are
- `src-tauri/`: the Tauri crate (`spelaionssh-desktop`). `lib.rs` builds the app and its
  tauri-specta builder; `tauri.conf.json` holds the window and the Content Security Policy
  (`csp` for the built app, `devCsp` sent by Vite's server in development, see
  `vite.config.ts`). Its tests do not run on Windows (`test = false`): a Tauri test executable
  lacks the app manifest there.
- A failed session's line (SSH-178): `sessionState.ts`'s `failureText` words each
  `FailureKindItem` from its values, in English and Spanish; `sayText` says a `StateText`
  whose list values (the ways of logging in tried) are translated item by item. Only what a
  server or the system said (`detail`) stays in its own words. `terminal.test.mjs` words every
  kind in both languages.
- `src-tauri/src/error.rs`: `CommandError`, what every command answers when it fails, a
  generated tagged union (`kind`) the page switches on; its texts are the page's translations.
  `errorDetail` (`connections.ts`) gives a `StateText` said with `sayText`, so a typed reason
  inside an error (`Refused`'s `RefusalItem`, `DoesNotLoad`'s `FileProblemItem`) is worded in
  the interface's language with its values unchanged (SSH-153); `refusals.test.mjs` reads each
  one whole in both languages. A `detail` not typed yet is shown as given.
- `src-tauri/src/reasons.rs` (SSH-206): `ReasonItem`, why something was not saved, deleted,
  opened, tested, trusted, exported or loaded, mapped exhaustively from each library's error
  (`Reasoned` keeps the reasons that have a `CommandError` variant of their own as that
  variant). `src/reasons.ts`'s `reasonSaid` and `settingProblemSaid` word them;
  `reasons.test.mjs` reads every kind in both languages. A `detail` is what the system, a
  server or another program said; no `ReasonItem` carries this program's English (SSH-236).
- The typed parts of a failure or a file's problem (SSH-236): `src-tauri/src/failures.rs`
  mirrors the core's hop, route, connection, password and before-connect problems
  (`HopFailureItem`, `ConnectFailureItem`, `SecretFailureItem`, …) and `src/failureParts.ts`
  words them; `src-tauri/src/invalid.rs` mirrors the configuration's validation problems
  (`InvalidConnectionItem`, `ServerProblemItem`, `ProfileProblemItem`, …) and `src/invalid.ts`
  words them. Each is an exhaustive switch whose key is `<prefix>.<kind>`, so
  `reasons.test.mjs` checks every kind of every such union has its text in both languages; a
  new variant needs its key in `session.failure.*` or `errors.invalid.*`. A field or a file's
  key is written as the file writes it (`port`, `session.login_commands`), in both languages.
- `src-tauri/src/refusals.rs`: `layer_error`, the configuration's `LayerError` as the page
  reads it. A team folder's state and a connection that is gone are `CommandError` variants of
  their own; every other refusal is a `RefusalItem` with its values, never its English text.
- `src-tauri/src/panics.rs` and `macros/` (`spelaionssh-desktop-macros`): `#[command]`, the
  only way to declare a command. An async command's body runs inside a guard and a sync one
  inside the invoke handler's, so a panic answers `CommandError::Internal` instead of leaving
  the page waiting or ending the app. `npm run check` fails on `#[tauri::command]` or
  `#[specta::specta]` written in `src-tauri/src` (`scripts/check-commands.mjs`).
- `src-tauri/src/connections.rs`: the connections' commands and the types the page reads
  (`ConnectionItem`, `ConnectionFields`, `ConnectionKeyItem`), each a translation of the
  configuration's own; the configuration reads and writes every file and chooses a new
  server's id (`Config::new_personal_id`). The open team folders are loaded beside the
  personal one (SSH-84, `load_all`, which `sessions.rs` uses too): `list_connections` gives
  each as a `TeamFolderItem` with its `TeamTrustItem` (untrusted, or trusted with how many
  items wait for review); `open_team_folder`, `close_team_folder`, `trust_team_folder`,
  `team_folder_review` and `accept_team_changes` pass the person's choice and the items they
  were shown to the configuration, which decides. `watch` compares the configuration's
  `files_fingerprint` every two seconds on a thread of its own and emits
  `ConnectionsChanged` to every window when it differs, or when a file that a read of the tree
  could not open can be read (`UnreadFiles`, SSH-374). A command that changes the open team
  folders or their trust (`open_team_folder`, `close_team_folder`, `set_team_folder_read_only`,
  `trust_team_folder`, `accept_team_changes`) emits it itself once it succeeds: the main
  window's own copy of the tree (`useAtHand`, which names the folder a cluster's review shows)
  would otherwise miss a folder opened a moment ago, for up to the watcher's two seconds. A
  team folder's connection opens only
  (no edit, move, duplicate or delete: `NotPersonal`); `open_session` and
  `reconnect_session` turn the core's `Untrusted` and `NeedsReview` into
  `CommandError::TeamFolderUntrusted` and `TeamFolderChanged`, so the tab says where to act.
- Saving where the person chooses (SSH-88): `add_connection(fields, team)`,
  `edit_connection` and `duplicate_connection` (same layer) work in any layer, a new one through the
  core's `create_server` and an edit through its `save_server`; `delete_connection` and `move_connection(key, folder, team)`
  through the core's `delete_server` and `move_server` (SSH-314), which take along or remove what
  names the server by its path. They answer what did not follow, which the side panel says
  (`sayNotFollowed`, as for a folder); a refusal is `server_change_error`'s. `layer_error` (`refusals.rs`) turns a
  read-only or unreachable folder into `CommandError::TeamFolderReadOnly` /
  `TeamFolderUnreachable`, and any other refusal into `CommandError::Refused`.
  `set_team_folder_read_only` is the group menu's "Open read-only". The editor's "Save in"
  lists `savePlaces` (personal, then team folders `canWrite` allows); "Move to…" lists
  `moveTargetsAcross`; a read-only folder's server opens in the editor as `view`, every field
  in a disabled `fieldset`. Dragging moves only within the personal folder.
- What an earlier server left at a path (SSH-319, ADR-040): the core removes it before anything new
  is there, and each command that creates answers it as `ClearedItem`s (`src-tauri/src/left.rs`).
  `src/left.ts` words them (`scripts/left.test.mjs`): `clearedHere` for the one just made, which the
  side panel says in its notice, and `clearedAtPaths` for several, in an import's or a proposal's
  result, after trusting a folder and in "Review changes", which says beforehand that accepting an
  item removes the access at its path (`ReviewItemView::removes_agent_access`). A new command that
  creates a server answers it too. Security lists `AgentServersItem::left` in two panels, only when
  they have rows, each removed after one question (`remove_left_access`).
- The tree's folders (SSH-304): `src-tauri/src/folders.rs` passes what the page asks to the
  configuration (`folder_contents`, `folder_fields`, `create_folder`, `edit_folder`) and the core
  (`rename_folder`, `move_folder`, `duplicate_folder`, `delete_folder`), and emits
  `ConnectionsMoved` to every window, which App turns into the open tabs' new keys
  (`withMovedServers`, `scripts/tabs.test.mjs`). In the page: `components/FolderName.tsx` (make
  and rename), `DeleteFolder.tsx`, `MoveFolder` in `MoveConnection.tsx`, and the connection
  editor's `folder` mode for the defaults, whose fields are `fieldsOf(form, "folder")`. Dragging a
  folder and a layer's own top `_folder.toml` are not there.
- What a change made or moved is shown in the tree by `showChanged` (`Sidebar.tsx`, SSH-372),
  never by a `setSelection` after `reload`: the change's own `connectionsChanged` can have the tree
  read before the command answers, and the focus a dialog gives back would take the first row. The
  smoke step forces those orders by holding the core's answers in the page.
- `src-tauri/src/transfer.rs` and `components/MoveConnections.tsx` (SSH-74): export and import
  of personal servers, in Settings → Connections; the file by its path (no file dialog yet),
  the passphrase as `SecretText`, read from its field when sent and the field emptied after.
  `src/transfer.ts` (`scripts/transfer.test.mjs`) gives each item's and outcome's text. The
  preview lists each server's host and warns when it forwards the agent (both from the core).
- The split panes' layout (SSH-173, SSH-290): `.panes` holds every `.pane` and `.pane-divider`,
  each absolutely placed by its inline style (`placed` and `cssLength` in `src/panes.ts`: a share
  of the tab and a number of gaps; a pane gives up the gap after it); a zoomed `.pane` covers
  the tab. `.pane-divider` (a `Splitter` since SSH-266: the 6px gap, `--space-sm`,
  transparent, `--accent` on hover).
  They shipped with SSH-40 without styles, so a terminal filled half its tab. The smoke test
  measures a terminal against its tab, and each pane of a split to the right and down against
  its half.
- The compact workspace (SSH-195, SpelaionDB's ADR-099, ADR-100, ADR-106): `.pane-body` is the
  panel of every pane, split or not (`--radius-panel`, `overflow: hidden`), raised
  (`--line-strong`, `--shadow-panel`) unless it holds a server's files in a tab of their own
  (`data-files`); the focused pane of a split turns its border `--accent`. `.workspace` has the
  6px around the panels, `.tab-strip` is a panel with `.tab-strip-empty` when no tab is open,
  and a tab is a chip. Selection is `--accent-soft` inset from the region's edges, with the
  row's `--muted` details turned `--fg` (`scripts/contrast.test.mjs` checks both themes).
  `Segmented` (`components/Segmented.tsx`) is the one segmented control; `Choice` in Settings
  draws one with `segmented`. The icon stroke is `--icon-stroke` on `.icon`, because a number
  for `strokeWidth` in a component fails `check-ui-tokens.mjs`. Found while measuring: xterm.js's
  viewport is black in its stylesheet and shows under the last row whenever the pane's height
  is not a whole number of rows, so it is transparent and `terminal.ts` paints the host with the
  terminal's own background (a scheme's or a tint's too). The host has the terminal's margin and is
  `content-box`: the fit add-on takes its computed height and width for the room of the rows, and
  with the page's `border-box` those hold the margin, so at some heights the last row was cut
  (SSH-410; the smoke's `rowsWhole` tries each pixel of a row). At the default 1280×800 window and
  13px font a terminal beside the connections is 121 columns (123 before the panels).
- The connections as one compact tree (SSH-196, SpelaionDB's ADR-099 point 7, ADR-106 point 1):
  `App` keeps, beside each session's state, the connection the core says it was opened on
  (`SessionItem::connection`, from `list_sessions` and the `opened` event, told to every window),
  and `connectedKeys` in `sessionState.ts` turns both into the set the tree marks; never a tab's
  own idea of its session. `sessionDot` is the one rule for the dot, in the tree and the tab.
  The dot is drawn without text (`.status-dot`), so a row's `textContent` still starts with its
  name, which the smoke test reads; the words are the icon's `aria-label` and the row's
  `title`. Quick connect's field mounts only while shown: the palette's `quick` request shows it
  and then focuses it (`quickFocus`). `filter_connections` (Ctrl+Shift+E) focuses the filter.
  `badgeClass` in `environment.ts` is the one place a badge's classes are made: Production
  (`BuiltInTypeItem` `prod`) is solid there, in the tree, the tab and the pane's status line.
- Dialogs on one frame, and the welcome screen (SSH-197, SpelaionDB's ADR-100 points 3 and 4,
  ADR-102): `Dialog` draws every modal's frame (header, optional `description`, scrolling body,
  close button). A dialog adds nothing for it: its `.dialog-actions`, kept as the body's last
  element, become the sticky footer bar. The close button is the dialog's last element so the
  first focus does not move; it calls `onCancel`, as Escape does. Escape cancels only
  the dialog in front: React hands its `cancel` to every `Dialog` around it as well, so each one
  ignores what is not its own (SSH-367), and the same with its keys (`onKeyDown`, SSH-375). Settings (`closeLabel`) keeps its panel header. `WelcomeScreen` is the workspace with no tab: its buttons run
  `runCommand` with palette ids, so their labels and keys come from `palette.commands.*` and
  the keymap, never from texts of their own.
- The keyboard and accessibility pass (SSH-79): `Dialog` keeps what had the focus when it
  opened and gives it back once it is gone (`restoreFocus`), only when the focus was lost:
  React removes the `<dialog>` before the effect's cleanup runs, so the browser cannot. The
  smoke test's `page.accessible(screen)` (`smoke/a11y.mjs`) fails on a reachable control with
  no name or a text under WCAG's contrast; a new screen of the smoke test can call it. It reads
  names from the DOM (`aria-labelledby`, `aria-label`, a label, the text, `title`), not the
  browser's accessibility tree, so that WebDriver on Linux runs it too.
- The user guide's pictures (`docs/guide/images/`, SSH-80) and the website's
  (`docs/website/ssh/`) are made by `smoke/guide-shots.mjs`, in both themes, over CDP like the
  smoke test (Windows only). A change that moves what a picture shows makes them again; a page
  of the guide that names a control the app renames changes with it.
- One tab stop per group (SSH-210): the activity bar is a `role="toolbar"` and Settings'
  categories a vertical `role="tablist"` whose tabs control one `role="tabpanel"`, each with a
  roving tabindex. `src/roving.ts` (`scripts/roving.test.mjs`) says where ↑ ↓ Home End move and
  which control holds the tab stop; choosing a category with the arrows chooses it at once.
  The smoke test presses the keys as a person does (`driver.pressKey`, CDP's key events and
  WebDriver's keys) and checks that Tab leaves each group in one step.
- The regions (SSH-209): `next_region` and `previous_region` (Ctrl+F6, Ctrl+Shift+F6; the
  owner chose them over F6, which a terminal's programs use) run `moveRegion` in
  `src/regions.ts`. The regions are found in the page each time, in order: `.activity-bar`,
  `aside.sidebar`, the tab strip or `.welcome`, then within the focused pane (a tab that is not
  split marks none with `data-focused`: its `.tab-panel`) `.xterm`, `.files`
  and `.containers-panel` (the pods panel is one too). A `focusin` listener keeps what last had
  the focus in each (a `WeakMap` of App's), and a region gets it back there, else at its entry:
  a terminal's input, else its first control in the tab order. The agents' calls waiting for
  approval (`.approvals`) are the last region while there is one. While a dialog is open the
  regions are those calls and the dialog, and there are none when no call waits (SSH-351):
  `scripts/regions.test.mjs`, on the small page of `scripts/fakePage.mjs`. A new region of the window adds its selector there, and to the smoke test's
  `regionKeys`.
- A session's environment type (SSH-131, CONN-3): `Tab::environment` (name and tone, from the
  listing's `EnvironmentItem::Type`), a badge in the tab strip and in the pane's status line
  before its name (SSH-268); `.pane-header` shows it only for a pane with no status line (not
  an open session), and otherwise holds only the input group's marker, so a pane in no group
  has no header. The name is an `EnvironmentNameItem` (ADR-027, SSH-187): every place that shows
  one (the tree's badge, the tab, the status line, the paste question, the agents page, the keys
  page's install question, and the tree's and agents page's filters) words it with
  `environmentName` (`src/environment.ts`): a built-in type from `environmentTypes.*`, a
  written one as written. The page never reads `env` nor compares names; the pure modules take
  a `typeName` function, and the tree is built again when the language changes. `[terminal] environment_border` (on) puts `data-environment-border` on
  `.pane-body`, an outline of `--tone-*`; `environment_tint` (off) makes `TerminalController::
  setTint` mix the tone into the theme's background (`src/environment.ts`, `tinted`), kept on a
  theme change. Both apply to the open sessions at once. `scripts/environment.test.mjs` checks
  the tint's contrast from `styles.css`'s tokens; the smoke test checks the names, the border
  and the tint on open sessions. `.pane-body` is a flex column so the header and the terminal
  share the pane.
- Settings applied live (SSH-149): `SettingsChanged` reaches every window, and each open
  `TerminalController::applySettings` takes the font, size, scrollback, cursor, renderer, mouse,
  the scrollbar (`data-scrollbar` on its host hides xterm.js's own), the bell (a flash of
  `--shadow-bell`, a short tone made with Web Audio, or nothing) and scrolling on output
  (`end` scrolls to the bottom after each write). The tabs' options, the window title and the
  close question are read from `settingsRef` when used. A new session reads the settings'
  terminal type and keepalive through `load_config` (`Config::with_terminal_type`), which
  `open_session` reloads. The smoke test changes the theme, font size and scrollbar with a
  second window open and checks both windows and the open terminal.
- Several windows (SSH-41, WORK-3, ADR-004): `src-tauri/src/windows.rs` and `src/windows.ts`.
  Every window is the same page, built from the main window's description (`build_window`,
  label `window-N`). Moving a tab is the target window attaching views to its sessions (the
  screen rebuilt from the core's copy, ADR-020) and the source dropping its own with
  `closed`, never `close_session`: no reconnect. The tabs on their way (`MovedTab`) wait in
  `Windows` under the target's label until its page takes them (`take_arriving_tabs`, on start
  and on `TabsArriving`), so a window still loading loses none. Only an open session moves;
  a split tab moves its panes, which arrive as tabs (its layout is not carried). A window asked
  to close tells its page (`WindowCloseRequested`, once the page listens and said `page_closes_window`):
  the page closes its tabs, asking first as the settings say, then calls `close_window`; a page
  that never started never holds its window open. Nor does one that has died (SSH-414): the page
  answers each request at once with `close_request_heard`, before the person answers anything, and
  a window whose page says nothing for 5 s (`PAGE_HEARS_WITHIN`) is closed without it. It is asked
  this way because only the page's silence is the same everywhere: wry tells of a page's end on
  macOS alone, and WebView2's own event needs `unsafe`. A tab moved to a window that goes before
  its page takes it goes on to another open window (`pass_on`).
  So do the tabs that a dead page showed (SSH-417): each page tells its own whenever they change
  (`window_shows`, the newest alone and one call at a time), and `window_tabs.rs` keeps what each
  window has. A session its page opened and never showed ends with the window, and so does one
  that finishes opening after it, so **a command that opens a session for a page answers with
  `windows::opened`**. The dead page's views are detached (`attach_view` notes them): the core finds
  a view gone only if its channel says so, which a dead page's does not, and at 1 MiB undrawn the
  session stops for every window. A split's layout is not carried, as when its tab is moved.
  **An event sent with `emit_to` still reaches every `listen` with no target**: the page listens to
  what is only its window's with `events.x(getCurrentWebviewWindow())`. Closing one window from the
  system closed them all until it did. Questions already go to the window that
  asked (`prompts::interaction`). The smoke test moves a running program (`top` on sh,
  `ping -t` on cmd) to a new window and back, checks a mark set in the shell is still there,
  and that a question opens in the window that asked (its drivers' `switchTo` and
  `evaluateIn`).
- `src/teams.ts`, `components/OpenTeamFolder.tsx`, `components/ReviewChanges.tsx`
  (`scripts/teams.test.mjs`): a group's need (trust, review or nothing), the folder typed by
  its path (no file dialog yet: SSH-88), and the review, field by field, accepted per item or
  whole; a refusal because the files changed again reads the review again. A change that
  turns `legacy_algorithms` on carries an amber "Weakens the connection" mark (SSH-158): its
  `FieldChangeItem::weakens_connection` is the configuration's
  `weakens_connection`, never a list in the page, and is not read back when
  accepting. In `src/tree.ts`
  each open team folder is a `Team` whose root folder is its group row, after the personal
  rows; folders are told apart across layers by `folderKey`.
- `src/keymap.ts` (SSH-47, WORK-7, `scripts/keymap.test.mjs`): every command (`COMMANDS`, the
  palette's), its default keys, the person's own from the settings' `shortcuts` (`bindings`,
  checked as the configuration checks them), collisions (`conflictOf`, `RESERVED`), the keys a
  terminal keeps (`isShellKey`) and the keys in force for the terminal and the tooltips
  (`setKeysInForce`, `isAppKeyInTerminal`, `shownKeys`). App runs every command in one
  `runCommand`; `components/CommandPalette.tsx` lists them and `components/ShortcutsPage.tsx`
  changes their keys. `toggle_full_screen` (in `sessions.rs`) is the window's full screen.
  `new_window` and `move_to_new_window` (SSH-179) are commands, Ctrl+Shift+N and Ctrl+Shift+M
  by default, no longer pane keys: a focused explorer still takes Ctrl+Shift+N for a new folder
  (it prevents the default, which App's listener respects).
  App's listener leaves every key alone while a `dialog[open]` is in the page, but for the regions'
  (SSH-379): what a dialog does with a key is the dialog's own `onKeyDown`.
- `src-tauri/src/import_from.rs` (SSH-167, SSH-70, CONN-7): "Import from OpenSSH…", "…PuTTY…"
  and "…WinSSHTerm…", in the menu of the side panel's New connection arrow and the
  palette. `import_preview(source, path)` reads the file (each source's default place when
  none is typed; PuTTY on Windows has none: `ReasonItem::PuttyNeedsExport`) through the
  configuration and writes nothing; `import_write` reads it again and writes through
  `save_import` under a folder named after the source. A file that is not the source's is
  `ReasonItem::NotImportable` with an `ImportProblemItem` (a registry line's
  `RegistryLineItem`, XML's or the system's words kept as they were said), worded by
  `importProblemText`. The report's lines are `NoteReasonItem`s (SSH-248), worded by
  `noteReasonText`; a file not written carries its `CommandError`, worded by `errorDetail`.
  `components/ImportFrom.tsx` is the one dialog, given its
  `source`; `src/importFrom.ts` is its logic and each source's texts
  (`scripts/importFrom.test.mjs`). The smoke imports only the config crate's made-up fixtures,
  always by path: an empty path on the owner's machine would read their real files.
- `src-tauri/src/edits.rs` (SSH-56): "Edit" in the explorer (F4): `edit_open` opens the core's
  local copy in the editor of Settings → Files (`[files] editor`, SSH-170, through the core's
  `edits::open_in_editor`). With empty settings the core chooses a known text editor. The path
  is one argument. `edit_resolve` answers a conflict, `edit_close` stops; `EditChanged` goes to every
  window. Closing an explorer closes its edits (`files_close`), and the app's exit all of them.
  The explorer lists its edits over its columns, says each upload, and asks about a conflict.
- `src-tauri/src/forwards.rs` (SSH-68, FWD-2): "Start forwards" in a server's menu in the tree
  starts its files' checked `[[forwards]]` (`forwards_start`, through `Core::open_forward`, its
  questions in this window); the Forwards view of the side panel lists the core's forwards with
  their state (where each listens, or why it failed, in the core's words), Stop and "Clear
  stopped and failed"; `ForwardChanged` and `ForwardsCleared` go to every window, kept with the
  transfers' `followQueue`. The editor's Forwards section edits a server's own list.
  `src/forwards.ts` is the logic that needs no window (`scripts/forwards.test.mjs`).
- `src-tauri/src/tools.rs` (SSH-128, CONN-8, ADR-018): external tools. `tool_start` carries the
  person's choice (a server's menu in the tree, the palette, or opening a server whose tool says
  `open = true`) to `Core::start_tool`, its route's questions in this window; `tool_stop`,
  `tools_list`, `tools_clear_finished`, and `ToolChanged` / `ToolsCleared` to every window.
  `list_connections` gives each server its tools (`ServerToolItem`, from its merged files) with
  `tool_availability` looked up once per tool (`ToolLookup`): one not set up, or whose program
  is not on this computer, is listed disabled with what is missing, never hidden. `tools_page`
  and `save_tools` are Settings' Tools (`components/ToolsPage.tsx`), through the configuration's
  `read_own_tools` / `save_own_tools`, which check the list and write only the personal folder.
  The server editor's Tools section edits `[[tools]]` by name (port, a page's scheme and path
  when the tool's arguments say `{scheme}` or `{path}`, which one opens). The tree marks a server
  that opens in a tool with its tool's name and opens it with Enter; the palette lists the
  servers' tools once something is typed (`paletteEntries`), and starts one through the
  connections' panel (`SidebarRequest` `tool`), which says why when the core refuses. The
  Forwards view lists the started tools above the forwards, with Stop, and a forward that carries
  one says for which. `src/tools.ts` is the logic that needs no window
  (`scripts/tools.test.mjs`). The smoke test writes a stand-in tool in Settings' Tools (this
  Node, running a script that records its arguments) and opens a server in it with Enter.
- `src-tauri/src/transfers.rs` (SSH-55): the queue's commands and its two events.
  `src/transfers.ts` is the panel's logic that needs no window (`scripts/transfers.test.mjs`);
  `components/TransfersPanel.tsx` the panel and `useTransfers`.
- `src-tauri/src/files.rs` (SSH-53): the explorer's commands, by a handle the page holds
  (`files_open`, `files_list`, `files_locate` (SSH-58), `files_make_folder`, `files_rename` (never replacing),
  `files_delete`, `files_set_permissions`, `files_close`). A name that is not UTF-8 is listed
  with `readable: false` and nothing is done to it. `src/explorer.ts` is the logic that needs no
  window (`scripts/explorer.test.mjs`), `src/terminalPath.ts` that of a terminal's paths
  (`scripts/terminalPath.test.mjs`); `components/FileExplorer.tsx` the panel.
- `src-tauri/src/profiles.rs` (SSH-36): the network profiles' commands and the connection
  test's (`ProfileFields`, `CheckStepItem`). A test runs as the window's one test, abortable
  (`futures_util::future::abortable`): cancelling drops it, which closes what it opened. Its
  questions go through the window's `Prompts`, as a session's do.
- `src/profiles.ts` (`scripts/profiles.test.mjs`): the profile editor's form and what it
  saves; `src/connections.ts` the server editor's (`fieldsOf`, `sectionsSaid`, `sectionsFor`,
  `sectionOf`, `checkStepText`).
  `components/Fields.tsx` holds the editors' fields, sections and ordered list of methods;
  `components/CheckResults.tsx` a test's state and its result.
- `src-tauri/src/keys.rs` and `src/components/KeysPage.tsx` (SSH-135): the keys and agents
  page, a category of Settings. `keys_page` gives paths, public fingerprints and the agents'
  keys (a test serializes it and finds no private key material); `lock_key` locks one key;
  `load_key_into_agent` loads one of the listed keys, after the page asked, naming the agent.
  `src/keysPage.ts` is its logic that needs no window (`scripts/keys.test.mjs`).
  Making and changing keys (SSH-164, SSH-265, AUTH-9), in `components/KeyActions.tsx`:
  `key_generator_defaults` (the core's defaults and bounds), `generate_key_file` (a `NewKeyItem`:
  type and size, comment, formats, KDF settings; where the person says, `~/.ssh/<stem>` or the
  first free `_n` from `suggested_key_path`, whose stem follows the type; its folder made
  owner-only on Unix), `load_key_file`, `change_key_comment`, `save_key_as_ppk`,
  `save_public_key_as`, `key_public_line` ("Copy public key"), `change_key_passphrase` (not
  offered in the list for a `.ppk`; a loaded `.ppk` stays one), `save_key_as_openssh`, each
  refusing to write over a file. Only descriptions cross (`KeyDescriptionItem`: type and size,
  fingerprints, randomart, public line, comment), never a private key. `browse_key_file` opens
  the system's file dialog from Rust (`tauri-plugin-dialog`); the page has no permission of the
  plugin. A key made or converted is added to the page's list, and its path can be kept as one
  of the person's variables (`set_variable`). The list shows each key's type and size
  (`keyFile.keyType`). The generator's choices, defaults, proposed names and checks are
  `src/keysPage.ts`, tested in `scripts/keys.test.mjs`; the smoke test makes an ECDSA P-384 key
  with a passphrase and loads it back, and a post-quantum hybrid key (SSH-220).
  The hybrid key (ADR-029, `KeyKindItem::Mldsa44Ed25519`) is offered beside Ed25519, never the
  default; its help says where it works. Its type has no `.ppk` (`offersPpk`, `formatsFor`), a
  loaded one is not saved as PuTTY's (`loadedActions`), and a key whose file reads as hybrid
  (`KeyFileItem::Read::hybrid`, `KeyDescriptionItem::hybrid`) is never offered to Pageant
  (`loadableInto`) and says why, with KeePassXC (`HYBRID_AGENTS`). Passphrases cross as `SecretText` and an empty one is none. Their fields
  are not controlled: read when the dialog is submitted and emptied (`takeField`), never in
  React state, whether the dialog is confirmed or cancelled; `scripts/keys.test.mjs` fails if
  any password field of the page has a `value` (SSH-223).
  `install_key_on_server` adds the key's public line to a server's `authorized_keys`
  (`Core::install_public_key`): the page asks first, naming the server and the account, and a
  second time for a guarded environment type (`installQuestions`); it is a command of the
  window only, never an agent's.
- `src-tauri/src/onboarding.rs` (SSH-85): `missing_values`, `give_values` (secrets as
  `SecretText`), and the settings' `user_values`, `set_variable`, `forget_variable`,
  `set_named_secret`, `forget_named_secret`; the core decides what is asked and what is saved.
  `components/MissingValues.tsx` asks before `openConnection` opens a tab (a refusal the core
  gives, such as an untrusted folder, opens the tab, which says why);
  `components/UserValues.tsx` is Settings → Variables and secrets. Secret fields are read when
  saved, emptied, and never enter React state (`src/values.ts`, `scripts/values.test.mjs`).
- `src-tauri/src/settings.rs`: the settings' commands (`get_settings`, `save_settings`,
  `settings_limits`, `system_fonts`, the last listing the system's fixed-width fonts with
  `fontdb`) and the `SettingsChanged` event; `src/settings.ts`, `src/theme.ts` and
  `components/SettingsDialog.tsx` the page's side (`components/Dialog.tsx` with `closeLabel` is
  the panel dialog it uses).
- `src-tauri/src/sessions.rs` (SSH-20): the app's `Core`, made at start over the personal
  folder, its events passed on to every window as `SessionEvent`, the session commands, and
  `ChannelSink`, the `ViewSink` over two channels: raw bytes for the output (each message the
  batch's offset, 8 bytes little-endian, then its bytes; the copy of the screen comes once on
  the same channel with the offset 2^64 − 1, which no batch has) and typed states. `attach_view` and
  `terminal_input` are `#[command(raw)]` (a channel of raw bytes, a raw request body, which
  tauri-specta cannot type); their wrappers are `src/terminalIpc.ts`. `open_session` reloads
  the files first (`Core::reload`), so a connection just added opens. A window reads
  `list_sessions` only once its `SessionEvent` listener has registered (`followSessions` in
  `src/openSessions.ts`, SSH-289); a part of a session an event changed while that reply was on
  its way keeps the event's value, since the reply and the events travel apart.
- `src/follow.ts` (`scripts/follow.test.mjs`): whatever a page reads from the core and keeps by
  an event is read once that event's listener has registered, never only before. Registering is
  itself a question to the core, and a change made in between is announced to nobody there: an
  approval card would never show (SSH-334). `followChanges` is for what is announced only as
  "changed" (the approvals, the proposals, the servers at hand, the other windows);
  `onceListening` for a read asked for elsewhere too, or whose every answer counts (the tree, what
  agents may do, the tabs moved to a window); `followQueue` in `src/transfers.ts` for the
  transfers, forwards and tools; `followPrompts` in `src/prompts.ts` for the questions. Reads that overlap can answer in
  another order: `inOrder` drops the older answer, for `followChanges`, for the tree and its
  marks (`Sidebar.tsx`) and for what agents may do (`McpSecurity.tsx`). A transfer's end can come before the reply with its number:
  `OwnTransfers` in `src/transfers.ts` remembers it for the file explorer (SSH-339).
- `src-tauri/src/prompts.rs` (SSH-22): the window's side of the core's `Prompts`.
  `WindowAsker` emits `PromptEvent` to the window that opened the session and to no other
  (`emit_to` its label); `answer_prompt` and `pending_prompts` take the window from the call,
  so only that window answers; a window destroyed cancels its questions (`lib.rs`,
  `on_window_event`). A typed secret arrives as `SecretText`, a `Secret` as soon as the request
  is read: it prints as `***` and cannot be serialized. Which answer fits which question is the
  core's to check, never this module's.
- `src/prompts.ts` and `components/PromptDialog.tsx`: the queue of this window's questions,
  one dialog at a time, and what each says (`scripts/prompts.test.mjs`). The page listens with
  `events.promptEvent(getCurrentWebviewWindow())`: a global `listen` hears events emitted to
  every window. A secret is read from its field when the person answers, the field emptied, and
  it never enters React state. `src/sessionState.ts`'s `refusedKey` is the changed-key error.
- `src/terminal.ts` (`TerminalController`) and `components/TerminalView.tsx`: one terminal,
  mounted while its tab is open. `src/terminalFeed.ts` is what phase 0 measured, as tested code
  (`scripts/terminal.test.mjs`): batches parsed, handed to xterm.js 32 KiB per task, and only
  what it has drawn acknowledged, one acknowledgement in flight at a time. `src/sessionState.ts`
  is a state's text.
- `src/paste.ts`: copy and paste without a window, tested (`scripts/paste.test.mjs`): which keys
  copy on each system, when a paste asks first, and what the question shows. Every paste goes
  through `TerminalController.paste`, which asks for several lines; the page's paste listener
  sits in the capture phase, ahead of xterm.js's own. The main window is built in `lib.rs`
  (`"create": false` in `tauri.conf.json`) with `enable_clipboard_access`, so reading the
  clipboard for the menu's Paste and the mouse does not make WebView2 ask for permission. A
  terminal's listeners on its element hang on one `AbortController`, aborted when it is
  disposed: React's development double mount otherwise left a second listener that swallowed
  every paste.
- `src/tabs.ts`: the tabs' logic, tested (`scripts/tabs.test.mjs`): labels, a server's title made
  safe (`remoteLabel`: no control characters, 60 characters at most), the window's title,
  moves, and when closing asks first.
- `src/tree.ts`: the tree's logic, tested with `node --test` (`scripts/tree.test.mjs`): the
  folders the ids name, the filter's terms, the rows on screen. Each server's text is lowercased
  once when the tree is built, so filtering 2,000 servers stays within a frame (PERF-7, a test
  measures it). Dragging uses pointer events, not HTML drag and drop, so Tauri's own file drop
  stays available for SSH-54.
- `src/connections.ts`: the page's side of it, tested with `node --test`
  (`scripts/connections.test.mjs`): the list's order, the dialog's form and what it saves, the
  open tabs, and which text a `CommandError` gets.
- `src/components/`: `Dialog` (the native `<dialog>`), `Menu` (a context menu), the connection
  dialog and its delete confirmation, the side panel and the tab strip.
- `src-tauri/src/measure.rs` and `scripts/measure.mjs` (SSH-152, SSH-181): the measurement
  build of PERF-4, PERF-5 and PERF-6, `--features measure`, never in a release the app ships
  (nothing builds the app with it but the script and the release workflow's `measure` job,
  which only measures it). With it, `terminal_input` stamps when each input arrives
  and `measure_keys` presses real keys (enigo) into the window and answers how long each took
  to arrive; `measure_focus` is told by the page when it gains or loses the focus, and no key
  is pressed while it does not have it (the spike's foreground check needed `unsafe`, which
  the workspace forbids). The script builds it in release mode, starts it over a personal
  folder of its own with its servers on testing/docker's target, and drives it with the
  smoke test's drivers (`smoke/drivers.mjs`: CDP on Windows, tauri-driver on Linux). For PERF-4,
  in three starts of the app of their own, it sizes the window to 120 columns where the driver
  can, fills 40 sessions and reads the app's memory after every fifth. Then, in a last start, it
  types, floods and probes the page's animation frames. It writes
  `measurements/<label>.{json,md}`; with `--out`, the figures `budgets.mjs report` reads. CI
  does not build the feature; the release workflow runs the script on its Linux runner, and
  twice more with `--highlight off` and `on`: `budgets.mjs` shows those two under its table and
  never reads them as the budgets' own figures.
  PERF-4 is the slope over those readings, in the mean of the starts, and not the last less the
  first (SSH-393). On the runner a settled reading does not move, but where it settles does, by
  some 15 MB from start to start, in the web process's own anonymous memory. Making the page
  collect its garbage first does not change that. Sessions 2 to 5 also bring about 10 MB each that
  no later one does, and the first start of the app on a machine takes some 35 to 60 MB more than
  the next ones. One start varies by 0.3 MB a session (standard
  deviation) over 40 sessions, 0.45 over 30, and 1.8 over 10. The script closes its sessions
  before the window, which asks first when one is connected.
- `src/bindings.ts`: generated by tauri-specta (`npm run bindings`, and on every start of a
  development build), never edited. CI's Linux "Rust" job regenerates it and fails when the
  committed file differs.
- `src/styles.css`: the tokens of both themes in its first two blocks, then the shell's rules.
- `src/locales/{en,es}/`: every text, one file per namespace.
- `scripts/`: the build's checks (translations, texts in components, tokens) and the tests
  `node --test` runs, the page's logic included (Node strips the TypeScript types itself).

## Rules
- A Tauri command is an adapter: it calls the core and returns. No rule about host keys,
  trust, secrets or agents lives in a command or in the page.
- Types that cross from Rust are generated, never written by hand, and the build fails when
  the generated file is stale.
- A session's output never goes into React state. It goes from the core to the terminal over
  a Tauri channel, as raw bytes: never JSON text, never base64.
- A prompt belongs to the window that asked: the `Interaction` it gives the core is its own.
- The interface follows SpelaionDB's `docs/ui-guidelines.md`, adapted here with the shell: its
  tokens in both themes, one blue accent, state written as text and never shown by color
  alone. The brand's lamp amber is the terminal's cursor and nothing else.
- Every text has a key in English and Spanish.
- A Content Security Policy as strict as SpelaionDB's: Tauri's IPC origin, and inline styles
  for xterm.js. Changing it is a security change that waits for the other owner (ADR-045).
- The build fails on a text missing in a language, a text written in a component, or a color
  or size outside the token blocks (`docs/ui-guidelines.md`, "Checks in the build").

## What phase 0 found (ADR-005's and ADR-002's evidence)
- **The limit is xterm.js, not the path from Rust.** The channel carries 60 to 100 MB/s.
  Messages under 1,024 bytes cross as a JavaScript array, not a raw buffer: it is not a
  problem, and not something to rely on either way.
- **Backpressure as decided holds**: 256 KiB batches and a 1 MiB high-water mark kept at most
  1.25 MiB sent and not drawn. The view acknowledges what it has drawn, not what it received.
- **Hand xterm.js its input in slices of about 32 KiB, one per task**, so the page answers
  between them.
- **A webview keeps 16 WebGL contexts.** Only terminals on screen hold one; the rest give it
  up, and the fallback to the DOM renderer must always work.
- **WebGL being available does not mean it is fast.** In WSL, drawn in software, colored
  output stalled the page for up to 0.45 s and the DOM renderer was three times faster. On a
  Linux laptop with a real GPU WebGL was two to two and a half times faster than the DOM
  renderer. The page cannot tell by asking (WebKitGTK names every renderer "Apple GPU"), so
  WebGL is the default and the renderer is also a setting.
- **One window, one transport.** While one session floods, a key typed into another session
  of the same window takes 6 to 14 ms at p95. It comes from the IPC every session of a
  window shares, not from the emulator, and it is not solved (SSH-112).
- **Memory grows with scrollback lines times columns**: xterm.js keeps every row at full
  width.
- Measured on Windows, in WSL and on one real Linux laptop (Wayland, integrated GPU), and
  on a macOS GitHub runner (`spikes/terminal/results/macos-runner.*`): WKWebView works as
  decided, but a runner has no real GPU, display or keyboard and no trustworthy timing, so
  its figures are not a Mac's. NVIDIA on Linux, an X11 session and native Wayland key
  presses are not measured.

## What the app measured (SSH-152)
- On Windows (the phase 0 machine), release build: PERF-5 met (3.01 / 4.45 / 17.72 ms), a
  key during another session's flood 10.38 ms at p95, and frame gaps with 100 MB on screen
  up to 103.6 ms: PERF-6's 100 ms missed once, by 3.6 ms. `measurements/windows.md` has the run.
- **The flood was slow in the app**: 3.6–3.8 MB/s from the container over SSH, where the
  spike drew ~29 MB/s. SSH-161: the session sent one batch per SSH packet (~2.2 KB), each a
  channel message and an acknowledgement. Gathered into batches it is 23.3–24.6 MB/s, and the
  longest frame gap 18.2 ms (`measurements/windows-batched.md`): PERF-6 met.
- **With highlighting rules on** (SSH-306) a flood of a log is 13 to 15 MB/s against 20 to 23
  with them off, the longest frame gap 24.5 ms (`measurements/windows-highlight.md`).
- Measured with tabs only: the flooding session was behind while keys were timed.

## What phase 0 found about windows (ADR-004's evidence)
- **Each window is one more webview renderer process.** On Windows an extra window added
  27 MB of private working set (23 to 31) and 55 MB of commit, and was usable 210 ms after
  it was asked for; the first window, 85 MB with no session. Closing four extra windows gave
  back all but about 13 MB. In WSL, drawing in software, a window cost 165 MB and the first
  406 MB (proportional set size): one `WebKitWebProcess` per window. On a macOS runner a
  window added 85 MB of resident memory (an upper bound), one `com.apple.WebKit.WebContent`
  each (`spikes/windows/results/macos-runner.*`). A real Linux machine is not measured yet
  (SSH-141).
- **Every input from a terminal goes to the core, marked with its view.** xterm.js sends
  the answers to a program's queries (`ESC[6n` cursor reports, device attributes, OSC 10/11
  colors, DECRQM) and focus reports through `onData`, like keys. The page forwards them
  all and decides nothing; the core keeps only the speaking view's input and nothing a view
  sends while it draws a rebuilt screen (ADR-020, SSH-144). So the page calls `focus` when a
  terminal takes the focus.
- **A view that attaches gets its rebuilt screen in two parts** (ADR-020): the batches that
  replay the recent output, then `ViewSink::screen`, the core's copy drawn on top, raw bytes
  with no offset (on the channel, the offset 2^64 − 1). The page writes the copy after the
  replay, and acknowledges where the live stream starts only once the copy is drawn.
- **`attach_view`'s answer, with the view's number, can come after that drawing** (SSH-391): a small
  channel message is handed to the page directly, an answer goes by `fetch`, and nothing orders
  them. `Feed` counts nothing as acknowledged until `attached` tells it the view, and then
  acknowledges what is drawn: taken as sent before that, a shell that writes nothing more leaves its
  terminal deaf to the keys for good. What is typed before the answer is dropped, never kept.
- A window that loses focus sends `ESC[O` when the program asked for focus reports (vim
  does): with several windows on one session, only the owner's counts.
- The terminals in the experiment had a fixed size (120x40): moving to a window of another
  size, which means a resize, was not measured.

## Tests
The Tauri crate's own tests (`cargo test -p spelaionssh-desktop --lib`, Tauri's mock runtime)
run in CI on Linux only: on Windows its test executable does not start. The page's logic that
can be tested without a window is tested with `node --test`. What needs
the window is the smoke test, driving the built app (WebView2 over CDP on Windows, WebDriver
on Linux). On macOS nothing is tried by hand: say so in the pull request.

### The smoke test (SSH-26)
`smoke/run.mjs` (`npm run smoke`, after `npm run smoke:build`): it starts the
built app with a personal folder and a WebView2 profile of its own, adds a connection through
the dialog, cancels and then accepts the unknown host key, cancels and then answers the
password, types a command and reads its output on a row of its own, closes the tab, cancels a
key's passphrase, gives a wrong one and then the right one, and sees a changed key refused with
its file and line and nothing to accept it. Then (SSH-84) it opens a team folder by its path,
sees it untrusted and its connection refused, trusts it, changes the connection's host in the
file while the app runs (turning `legacy_algorithms` on too), waits for the group to say it
has a change to review, sees the connection refused, reviews the change (the switch marked as
weakening the connection) and accepts it, and connects. After each answer it checks
that the secret is in no field and nowhere in the page. With the remote session open
(SSH-108) it runs the palette's "Local shell beside the pane" and "New local shell", types into
the system's own shell (again every 3 s until it answers, since ConPTY may lose what arrives
before the prompt) and reads its output, then closes each. An input group across two windows
(SSH-43): a duplicate of the session moves to a new window, the first window's tab starts a
group and the new window's joins it from its tab menu, both show the marker in their pane and
tab, a line typed in the new window is answered in both terminals, and each leaves with its
marker's button. The core lists a duplicate's session before its tab holds it (`open_session`
replies after recording the server as recent), and a tab with no session yet does not move:
the step waits for the pane in front to say "Connected" before Ctrl+Shift+M. Screenshots and a log go to `smoke/out` (CI keeps them).
- Its steps are one list (`steps()` in `run.mjs`), each `{ name, needs, run }`; `smoke/steps.mjs`
  reads `--list`, `--from`, `--only` and `--skip` (SSH-194, ported from SpelaionDB's
  `e2e/steps.mjs`, but over a list, so no source is rewritten). With no flag every step runs
  (CI). A step that starts from what an earlier one leaves (the "Smoke password" connection, its
  trusted key, its open session, the trusted team folder, the newcomer's keychain answer in
  `newcomer`) names that step in `needs`, by its whole name: a chosen step brings its needs,
  which run with all their checks. Every step passed alone on Windows when this was written;
  a new step is run with `--only` before it is called done. Window labels count up
  (`window-1`…): a step uses the label `open_window` returns, never a number it assumes.
- The page can draw an element again, as another one, between two calls: a step finds an element
  and acts on it in one (`Page.act`, `openMenu`), and `mark` is only for what the driver types in.
  A dialog can close before the list behind it is read again: after a move a step waits for the
  row at its new path (`movedInTree`), or it acts on the old one (SSH-348).
- A pane's `.terminal-host` is in the page a moment before xterm.js puts its element in it: a step
  that then uses what is inside a new terminal (its number, its focus) waits for `terminalsThere`,
  not for the number of hosts (SSH-392).
- `scripts/full-smoke.ps1` (SSH-194, after SpelaionDB's): the whole Windows smoke with one
  command that builds, starts the testing/docker services whose host ports `run.mjs` names,
  runs it with every argument it does not know, and always removes only the containers,
  networks and artifacts that run created (a run lock, and a killed run's cleanup finished by
  the next). The build and the smoke get a temporary folder of their own
  (`target/full-smoke/tmp-<time>` as `TEMP` and `TMP`), removed whole: other sessions make
  `spelaion-smoke-*` folders in `%TEMP%` at the same time, so the script never looks there (the
  first version, after SpelaionDB's, removed the ones that appeared during its run, and so one
  of another session's). WebView2's debugging port is inside the build (`smoke/build.mjs`) and
  `run.mjs` drives whatever answers there: with every worktree on the default 9555, one
  session's smoke drove another's app. The script builds with a free port picked from the
  worktree's path (or `SMOKE_CDP_PORT`), records it in `build.json` and runs with it, and
  `drivers.mjs` refuses to start the app while something already answers on its port. Pure
  ASCII, so Windows PowerShell 5.1 reads it. It runs in pwsh 7 too, whose `ConvertFrom-Json`
  turns text that looks like a date into a `DateTime` (5.1 leaves it a string): `build.json`
  records the exe's write time as UTC ticks, a number, and `-NoBuild` refuses an exe written
  again since, as it refuses another commit or working tree.
- **A run and a build leave nothing in `%TEMP%`** (SSH-411): `run.mjs` makes one folder there, with
  everything inside, and removes it by its name when it ends, failed or not (`removeFolder`,
  `smoke/folders.mjs`); `build.mjs` writes its configuration in `target`. WebView2's processes hold
  their profile a while after the app ends, and Node 24's `maxRetries` does not wait for them on
  Windows: `rmSync` fails at once with EPERM, and `rm` can go on for minutes. `guide-shots.mjs`,
  `scripts/budgets.mjs` and `scripts/measure.mjs` do the same (SSH-415). A run that is killed
  leaves its folder; no run removes it, since it cannot tell it from one in use.
- `smoke/build.mjs`: the debug build with the page inside; on Windows its window's
  `additionalBrowserArgs` opens WebView2's debugging port. GitHub's Windows runners ignore
  `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` and WebView2's per-app policy (seen in CI: neither
  reached the browser's command line), so the port must come from the app's own configuration,
  and only this build has it.
- `smoke/drivers.mjs`: CDP (Windows; the environment variable too, for a workstation) or WebDriver (Linux, `tauri-driver`, started by the script with the test's environment,
  which the app inherits); `smoke/page.mjs`: finding things as a person does (a button by its
  text, a field by its label) and waiting for what the app shows.
- **Over WebDriver, the end of a session does not close the app's window** (SSH-402): it closes the
  page, the app goes on, and WebKitWebDriver kills it just after it answers. Told to end before
  that, tauri-driver kills WebKitWebDriver at once and the app stays open, its window with no page
  in it. So `quit` waits for the app's process to end before it ends tauri-driver, and `ended` looks
  at the process, never at the windows WebDriver lists. To see the app end on its own, close its
  window (`close_window`), not the session.
- **A dead page and the system's Close** (SSH-414): `driver.killPage(label)` silences the page of
  the window opened last and leaves its window: `Page.crash` over CDP, `SIGKILL` to its
  `WebKitWebProcess` on Linux. There WebKitGTK ends the whole WebDriver session when any page's
  process dies ("invalid session id" in every window), so with other windows open the process is
  only stopped (`SIGSTOP`), and the one that dies is the last window's. `driver.askToClose(title)` asks a window to close as the system does, found
  by its title and not through its page (`smoke/system-close.mjs`: `WM_CLOSE`, or
  `WM_DELETE_WINDOW` with `python3` and libX11). Nothing drives a window whose page has died: CDP
  still lists it, and it never answers.
- **The tests never take the focus or show a window on the computer they run on** (SSH-326):
  its owner uses it meanwhile, and what they type would fail a step. `smoke/offscreen.mjs` says
  how the app is started, and whatever starts it for a test takes its environment from there
  (`scripts/offscreen.test.mjs` fails otherwise). On Windows it sets `SPELAION_E2E_OFFSCREEN`:
  `build_window` (`src-tauri/src/windows.rs`, where every window is built) makes the window hidden
  and not focusable, moves it left of every monitor and never shows it, and `approvals.rs` asks for
  no attention. WebView2 draws such a window at the display's rate, its page `visible`, and
  pictures it: the smoke build's switches (`smoke/build.mjs`) keep Chromium from treating it as
  hidden. The window driven is told it has the focus (`Emulation.setFocusEmulationEnabled`), and
  the app gets a console that is not shown (`windowsHide`), which the programs it starts inherit.
  On Linux `xvfb-run` does it, and `run.mjs` refuses to start without one.
  `SMOKE_SHOW_WINDOW=1` shows the windows, to watch a run by hand or through `full-smoke.ps1`.
  - Never make a step depend on the window being on the screen or in front, and never find it by
    a process's `MainWindowHandle`, which only a window that is shown has.
  - Why it is never shown, when SpelaionDB's are shown off the screen: the title bar's step
    maximises the window, and Windows maximises a shown window onto the nearest monitor, wherever
    it was, and activates it. tao does not call Windows' maximise on a window that is not shown,
    so the step goes through the page, Tauri and tao with nothing on the screen. Making the
    window layered with no attributes does not hide it: WebView2's page still shows.
  - It is kept narrower than every monitor's work area (`too_wide_by`). Windows takes a hidden
    window at least as wide and as tall as one for a full screen window when it is maximised, and
    gives it the maximised place for good: on the runner's 1024 × 768 screen the restored window
    was 52 pixels shorter, and a later step's file was below the rows the file list draws.
  - `scripts/measure.mjs` (real keys, the window in front) and `scripts/budgets.mjs launch` (the
    window as people see it) cannot do this: on Windows they refuse without `--take-focus` and
    `--show-window`, which the release workflow passes.
- The debugging port may list the app's page and the connection to drive it fail, though both are
  well (SSH-419). The list comes over a connection that was open already, and the page needs a new
  one: when another program on the computer has just opened and closed thousands (Windows has 16,384
  ports for it, and keeps each two minutes), Windows refuses it. So `cdp` tries again while the app
  starts, and Node saying nothing of why, `openPage` asks with a plain connection and names the
  reason. With no driver to give, `cdp` ends the app: one left open held the run's folder. The
  browser of the app before was not the cause: starting the next 0 to 0.7 s after the last one
  ended, some 100 times, never found it.
- A window's page may still be listed by the debugging port as the window closes: it takes a call
  and closes its connection with no answer. `cdpCalls` fails the calls of a closed connection at
  once; waiting out their 20 s held the steps that close a window.
- CDP's keys and text (`Input.insertText`, `Input.dispatchKeyEvent`) are answered once the page
  has handled them. Right after a tab moved back and its window closed, WebView2 on a Windows
  runner sometimes holds `Input.insertText` (SSH-287), though the window is visible, focused and
  drawing frames and the page answers everything else; the text goes through when a screenshot
  is taken. Key events there were never held. `inputAnswered` takes one screenshot for keys
  unanswered after 3 s and logs it. Never send keys again to get past a hang: they would be
  typed twice. A window that covers the first one does not hide its page: WebView2 keeps it
  `visible`, even minimized.
- The settings it writes force English and the DOM renderer: the test reads texts and the
  terminal's rows.
- `WEBVIEW2_USER_DATA_FOLDER` gives it a profile of its own: a profile in use by another copy of
  the app with other switches makes WebView2 refuse to start ("the resource is in use"). Do not
  change `LOCALAPPDATA` (Tauri does not read it for the profile) or `USERPROFILE` (WebView2 then
  opens no debugging port). The person's `~/.ssh/known_hosts` is therefore read, as the app
  reads it.
- In CI (`smoke` in `ci.yml`): Linux against testing/docker's target under `xvfb-run`; Windows
  against the runner's own OpenSSH server with a local user made for the run (Windows runners
  do not run Linux containers), whose shell is `cmd.exe` (`SMOKE_COMMAND`). Its key with a
  passphrase is unknown to that server, so the passphrase is asked and then the password.

### The installers (SSH-75)
`.github/workflows/release.yml` builds them for a tag on `main` and attaches them to its
release; a pull request that changes the workflow, `tauri.conf.json` or the release scripts
rehearses it without publishing. `docs/releasing.md` says how a release is made, what each
installer is and what people see while they are not signed by the operating system.
- `tauri.conf.json`'s `bundle` is what the installers are: NSIS per user in English and Spanish
  (`languages`), macOS 12 as the minimum (PLAT-1), the deb's and rpm's dependency on D-Bus for
  the keychain. The workflow chooses the formats (`--bundles`), not the file: a local
  `npm run tauri build` makes every format the system can.
- `scripts/release.mjs` (tested by `scripts/release.test.mjs`): the versions agree with the tag,
  the notes of a new release, each installer against PERF-2 (the AppImage reported, not held
  to it: it carries WebKitGTK).
- `scripts/budgets.mjs` (tested by `scripts/budgets.test.mjs`, SSH-77): the table of PERF-1 to
  PERF-8 in the release notes. `launch` times the built app's start to its page's
  `page_ready` (`src-tauri/src/startup.rs`, which writes `READY_LINE` on stderr only with
  `SPELAION_REPORT_STARTUP` set) and reads the memory of the app and every process below it;
  `tree` times the filter; `report` reads PERF-8 from the core's `tests/groups.rs`, which
  writes its spreads to `SPELAION_PERF8_OUT` instead of holding the budget itself (SSH-182),
  and fails on any miss that is not in
  `scripts/budgets-known-misses.json` (misses the owner knows about, each with its item). What
  it cannot measure keeps the figure measured by hand in `BY_HAND`: update it when a new
  measurement is taken.
- `scripts/start-in-container.sh`: installs one Linux installer in a fresh container and
  starts the app under a virtual display. WebKitGTK's sandbox is off there only.
- Found on the way: the NSIS installer is 4.9 MB, and installs into
  `%LOCALAPPDATA%\SpelaionSSH\spelaionssh-desktop.exe`, with `uninstall.exe` beside it. The
  release build's window is titled "SpelaionSSH", which the Windows check reads.

### Updates (SSH-76)
The app updates itself from the project's GitHub releases; `docs/releasing.md`, "Updates" and
"Signing updates", says what it does and how the key is set.
- `src-tauri/src/update.rs` (a security file: `.github/CODEOWNERS` covers `*update*`):
  `check_for_update`, `work_under_way`, `install_update`, and `UpdateProgress`. Tauri's
  updater plugin downloads and verifies (signature and signed version) before anything closes;
  `install_update` is given what the person was told would be cut, each by its kind and number
  (`WorkItem`, the core's `Work`: the same session connected again is another), and refuses with
  `MoreUnderWay` when something else is under way, before the download or after it (SSH-421,
  SSH-423, SSH-424: `fetch`, tested with a real core); then nothing closes and the page asks again,
  saying that something started meanwhile. What a session it was told of brings later, its own
  forwards or its X server, is no news (SSH-429: `agreed`). What was downloaded is kept for that
  answer, and verified again both before anything closes and by the plugin as it installs. Else it
  installs and restarts. A failure is `UpdateRefused` (the signature), `UpdateStalled` (nothing more
  arrived) or `UpdateFailed`; the check's, `UpdateCheckFailed`.
- The restart is `request_restart` and a wait with no end, never `restart`, which sleeps on the
  thread that calls it. With one processor that thread is the runtime's only one, and the exit waits
  for the containers' shells with a limit that nothing would then keep: the app hung with the new
  version in place (SSH-429, seen on Linux with one processor and one container session).
- From that last look to the end nothing more starts (`Core::hold_new_work`): the plugin installs
  a deb or an rpm through `pkexec`, which waits for the administrator's password for as long as it
  takes, and every window goes on working meanwhile. A session opened then fails with
  `FailureKind::UpdateInstalling`, and can be connected again if the update is not installed.
- Nothing is closed first: if the update is not installed, all that was under way goes on, with the
  tabs already disconnected and their output (SSH-424). Installed, the app ends as when it quits.
  On Windows the installer ends it without `RunEvent::Exit`, so the updater's `on_before_exit`
  (`quit_for_the_installer`) does the same, `as_it_ends` in `lib.rs`, once the installer is ready to
  start; if it then does not start, `UpdateFailed` says with `closed` what is gone already. A test
  runs that function; that the updater calls it, starts the installer and ends the app is seen only in
  a real update.
- The plugin's `install` blocks its thread for as long as the password takes: it runs in
  `spawn_blocking`. Without `pkexec` it tries `zenity` or `kdialog`, and then `sudo` in the terminal
  the app was started from, which no window can show: the dialog says to look there.
- `UpdateProgress` says when it downloads and when it starts to install, so the dialog does not say
  that it downloads while the password is awaited. A download with nothing arriving for a minute
  (`STALLED`) is given up, as its dialog cannot be closed; the plugin has a limit for the whole
  download only, which a slow line would meet.
- An update not installed is offered again (`Updates::give_back`), with its bytes if they arrived; a
  refused one is not, only another check offers it. A check that finds the same version with the
  same signature keeps the bytes. They stay in memory, a few MB, after **Not now** too: they are
  what saves a second download.
- One window at a time: another that asks while the update is downloaded or installed is answered
  `UpdateUnderWay`.
- What agents have under way is asked about on Windows only (SSH-428): their server is another
  process, which the Windows installer closes, as it closes every program of that name, and which on
  Linux and macOS goes on (`Updates::agents`, `None` there). It is one `WorkItem::Agents`, with no
  number: the core's `AgentsWork` is a lock, which says that there is some and neither which nor how
  many, so one that takes the place of another is not asked about again. `hold` lets no call start
  before it looks, and never waits for what goes on, as a shell of an agent may stay open for hours.
  The plugin ends the app as it starts the installer, and that hold with it, before the installer
  closes the servers: `quit_for_the_installer` leaves a mark that refuses calls for two minutes at
  most, which goes when the installer did not start and as the app starts (`installer_starts`,
  `installer_is_over`). The tests of `update.rs` run an agent's command in a second process, with the
  look turned on by hand; that Windows alone has it, and that the app takes the mark away as it
  starts, are the smoke test's (`agentsWorkIsAskedAbout`).
- The question says that nothing connects or starts again afterwards. An X server that the settings
  start with the app does, and then it says so (`underWayXServer`, `xServerComesBack`).
- One copy at a time (SSH-416): every copy, able to update itself or not, holds a shared lock on
  `ssh/running.lock` in the personal folder (`running.rs` in the core, a security file).
  `install_update` needs it for itself alone, asked before the download and kept from the last look
  to the end; with another copy open it answers `UpdateNotAlone`, and the update
  can still be installed later. A copy that finds the lock taken, as it starts or as it shares it
  again, tries until it has it: uncounted, the next update would close it without asking.
- While it installs, `Windows::hold` keeps every window open (`windows.rs`). On Windows the
  plugin hides the windows before it starts the installer, and does not show them again if that
  fails: `install` does, those that were in sight.
- The plugin is registered only when the build's configuration has `plugins.updater`, which only
  `tauri.update.conf.json` gives (merged by the release workflow): `npm
  run tauri build` and the smoke build have no updater (`UpdateCheckItem::NotConfigured`). The
  page has no permission on the plugin's own commands.
- Pre-releases: the settings' `[updates] prereleases` makes the check read the project's list of
  releases and pass the newest manifest to the plugin (`newest_manifest`, tested); otherwise the
  plugin reads the stable manifest of `tauri.update.conf.json`.
- The signature check is tested in `update.rs`'s own tests, with no build (SSH-259): the
  plugin set up from `tauri.update.conf.json` in `tauri::test`'s mock app, trusting the
  throwaway key of `scripts/fixtures/update-probe.*`; `Update::verify` (what `download` and
  `install` call) must accept the probe and refuse it changed, signed by another key
  (`update-probe.other-key.sig`), or announced as another version, each as `UpdateRefused`.
  They run only on Linux (`cargo test -p spelaionssh-desktop --lib`, CI's Rust job). No run
  installs an update any more: the release's end-to-end update test and its `update-test`
  build were dropped (`docs/releasing.md`, "What is tested, and what is not").
- The page: `src/updates.ts` (tested by `scripts/updates.test.mjs`), `components/Updates.tsx`
  (the notice over the tabs, the update dialog, the Updates category of Settings). The main
  window checks once at start when the settings say so.
- Found on the way: Tauri's bundler refuses `createUpdaterArtifacts` without `plugins.updater`
  in the configuration, and `generate_context!` then needs `serde_json` as a dependency. The
  CLI (2.13) signs the version into the signature's trusted comment, which
  `requireSignedVersion` checks.
