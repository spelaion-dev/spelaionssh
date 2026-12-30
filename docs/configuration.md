# Configuration files

Where SpelaionSSH keeps what it knows, and what each file looks like. The decision and its
reasons are in `adr/0017-configuration-schema.md`, on top of `adr/0008` and `adr/0014`.

The app reads and writes these files, and they are complete enough to write by hand. How to use
them from the window is in the user guide ([`guide/`](guide/README.md)).

## The two places

**A team folder** is the `.spelaion/` directory of a git repository. A team keeps its servers
there and everyone opens it in the app. It is the same folder SpelaionDB uses.

**The personal folder** is yours alone, outside any repository:

| System | Path |
|---|---|
| Windows | `%APPDATA%\spelaion` |
| macOS | `~/Library/Application Support/spelaion` |
| Linux | `~/.config/spelaion` |

`SPELAION_USER_DIR` puts it somewhere else. It is also SpelaionDB's personal folder.

## A team folder

A guide to setting up a team's first repository, with a template to copy, is
[team-repository.md](team-repository.md).

```
infra/                          a git repository
└── .spelaion/
    ├── servers/                SpelaionSSH's servers
    │   ├── _folder.toml        defaults for every server below
    │   ├── prod/
    │   │   ├── _folder.toml
    │   │   ├── web-1.toml
    │   │   └── web-2.toml
    │   └── network/
    │       ├── _folder.toml
    │       └── core-switch.toml
    ├── tunnels/                network profiles: bastions and proxies (shared with SpelaionDB)
    │   └── bastion-eu.toml
    ├── clusters/               Kubernetes entries: a context, a namespace, which pods
    │   └── payments.toml
    ├── snippets/               the team's saved lines, reviewed as servers are (ADR-031)
    │   └── restart-app.toml
    ├── known_hosts             the team's reviewed server keys (shared)
    ├── connection-types.toml   the team's environment types (shared)
    └── connections/            SpelaionDB's database connections; SpelaionSSH does not read them
```

Nothing in it is secret. A password is a reference, a key is a path outside the repository,
and what differs per person is a variable.

### `servers/_folder.toml`

Defaults for everything under `servers/`. Each person's user name is a variable; the password
is one named secret that every server shares, typed once per person.

```toml
#:schema https://spelaion.dev/schema/ssh/folder.schema.json
schema_version = 1
name = "Infrastructure"

user = "${user.name}"
auth = ["agent", "password"]
password = { secret = "keychain:directory" }

[terminal]
type = "xterm-256color"
```

### `servers/prod/_folder.toml`

Everything in `prod/` is production and goes through the bastions.

```toml
#:schema https://spelaion.dev/schema/ssh/folder.schema.json
schema_version = 1
name = "Production"

env = "prod"
tunnel = "bastion-eu"
```

### `servers/prod/web-1.toml`

What is left to say about one server is little: the rest is inherited.

```toml
#:schema https://spelaion.dev/schema/ssh/server.schema.json
schema_version = 1
name = "Web 1"
tags = ["web"]

host = "web-1.prod.internal"
```

Resolved for someone whose `user.name` is `ana`, it is: SSH to `ana@web-1.prod.internal:22`,
through the `bastion-eu` profile, trying the agent and then the `directory` password, in an
`xterm-256color` terminal, as a production server.

### `servers/prod/web-2.toml`

A server may override anything, and add its own.

```toml
#:schema https://spelaion.dev/schema/ssh/server.schema.json
schema_version = 1
name = "Web 2 (deploy account)"

host = "web-2.prod.internal"
port = 2222
user = "deploy"
auth = ["key"]
identity_file = "${user.deploy_key}"

[session]
command = "sudo -iu app"
env = { LANG = "C.UTF-8" }
```

### `servers/network/core-switch.toml`

A Telnet device, reached through the same bastions, with its own character encoding.

```toml
#:schema https://spelaion.dev/schema/ssh/server.schema.json
schema_version = 1
name = "Core switch"

protocol = "telnet"
host = "10.20.0.1"
tunnel = "bastion-eu"

[terminal]
encoding = "iso-8859-1"
```

SpelaionSSH stores no Telnet password and types none: the device asks and the person answers.
A server that must not use the profile a folder above gives says `tunnel = ""`.

### `tunnels/bastion-eu.toml`

A network profile: an optional proxy, then the hops in order. This is SpelaionDB's file,
unchanged; a profile written for a database serves a shell.

```toml
schema_version = 1
connect_timeout = 20

[proxy]
type = "socks5"
host = "proxy.corp.example"
port = 1080

[[hops]]
host = "bastion1.example.com"
user = "${user.name}"
auth = ["agent"]

[[hops]]
host = "bastion2.internal"
user = "${user.name}"
auth = ["agent", "keyboard-interactive"]
```

A server's `tunnel` names a profile by its path under `tunnels/` without `.toml`
(`eu/bastion` for `tunnels/eu/bastion.toml`):

- A team's server looks in its own folder's `tunnels/`, then in your personal one. A personal
  server looks in your personal one, else in the one open team folder that has it; if several
  have it, the server is refused rather than one picked. A team folder's profile is used only
  once you trust the folder.
- The proxy's `type` is `socks5`, `socks4` or `http` (`CONNECT`), each with an optional `user`.
  The proxy resolves the name of the host it is asked for. `socks4` (SOCKS4a for a name) sends
  `user` as its user id and has no password: a profile that gives it a `password` does not
  load, here or in SpelaionDB. It cannot reach an IPv6 address.
- The profile's `keepalive_interval`, `keepalive_count` and `connect_timeout` apply to the
  whole route; a server's own apply only when it has no profile. `connect_timeout` is how many
  seconds each hop may take to connect and, once connected, the server to open one more session,
  a terminal, a shell, SFTP or a remote forward, to start a command of the app's own (not a
  session's), or to reach a Telnet device. A local forward
  waits for as long as the server tries to reach its target, as OpenSSH's does.
- A profile that goes through AWS SSM (`[ssm]`) or Kubernetes (`[kubernetes]`) serves
  SpelaionDB only: a server that names one is refused, saying which.
- A profile with `[before]` runs a program before its route opens (below).
- Variables are replaced in the profile's hosts, users and key paths, and `${user.…}` in its
  `[before]` (below); never in a hop's `command`. A relative path hangs from the folder the
  profile is in (your personal folder, or the repository).
- The app edits a profile keeping every line it does not change, and adds no field to it.
  It does not delete one that a server names: it says which servers do.

#### A program before the route

A profile can run a program to its end before its route opens (`[before]`, ADR-046), a VPN's for
example. It may be all the profile has. SpelaionDB runs the same table.

```toml
[before]
program = "tailscale"      # on the PATH, an absolute path or one under your home folder (~/…)
args = ["up", "--operator=${user.me}"]
timeout = 30               # seconds it may take; 30 when absent, at most 600
```

- **Only your own profile, for a server of your own.** A team folder's profile that has the table is
  refused, since a file of a repository never chooses a program to run; and so is a team folder's
  server that goes through a profile of yours that has it, since the repository would choose when
  it runs. Each refusal names the program and says what to do. In a team folder, a `[before]` that a
  pull adds or changes is reviewed like any other field.
- **A program and its arguments, never a shell.** Only `${user.…}` is replaced, each inside its own
  argument, and the result is checked again. A name is looked up in the folders of the `PATH`,
  never in the current one. It starts in your home folder, with no window and no input, and is
  given nothing of the server nor any secret. On Linux and macOS it has no terminal either: a `sudo`
  that needs a password fails at once, so give it a rule with no password in `sudoers` or a
  graphical helper (`sudo -A` with `SUDO_ASKPASS`).
- **It has to end with 0 within its time limit**, or nothing is opened and the error says why. At
  the limit, or when you cancel, it is stopped with what it started, but for what runs as another
  user (`sudo`) or was set apart from it on purpose (`setsid`, or a program that leaves its job on
  Windows).
- **What it leaves running when it ends by itself stays**, also once you close the app. From then on
  nobody reads what that writes to the program's output: it gets an error there, and may end because
  of it. One that has to last should write to a file, or nowhere.
- **Once for each route that opens,** for whatever you start: a session, the explorer, a transfer, a
  forward, a connection test, or a tool started on the server. A route already up does not run it
  again, and nothing runs it again on its own. It has to be safe to run twice. What you open through
  the same profile while it runs shares that run, and its result (ADR-047).
- **The route's passwords are read once it has ended well,** so a command that gives one (`cmd:`,
  `op://`) can need the VPN.
- **Never for an agent**, also while the route is up: its call is refused, without saying which
  program it is. When an agent proposes a server that goes through the profile, the review says
  which program would run.
- **What it writes** is shown in the session's terminal, or with the error of what it stopped, and is
  written to no log.
- A server that also has a `before_connect` runs that tool first.

### `connection-types.toml`

The environment types, shared with SpelaionDB. `dev`, `test` and `prod` exist without this
file; it changes their looks or adds the team's own.

```toml
schema_version = 1

[types.staging]
name = "Staging"
tone = "amber"

[types.prod]
confirm_data_changes = true
```

A type that asks before running or changing data is **guarded** in SpelaionSSH: it asks
before the server joins an input group, before a paste of several lines, and twice before
agents are given access.

A server's `env` is read as SpelaionDB reads it: case does not matter, and `production` is
`prod`. Its name and tone come from your file, then the team's, then the built-in type; a
safeguard only adds up, so `confirm_data_changes = false` never makes `prod` unguarded. A type
no file defines is an error that names it, and while a `connection-types.toml` does not load,
no server with an `env` is used, and while a trusted team folder's does not, none of its servers
and clusters is. A team folder's types count once you trust the folder.

What only SpelaionDB uses is accepted and changes nothing here: `close_idle_after`,
`close_idle_transaction_after`, `manual_commit`, `smart_commit`, `confirm_agent_writes`,
`mask_columns`, and the waivers of your own file (`waive_confirm_data_changes`,
`waive_confirm_execution`, `waive_smart_commit`). Its masking patterns are checked as SpelaionDB
checks them: at most 100 in a type, each a column's name of up to 128 characters, not empty and
with no hidden ones. A waiver in a team's file is an error, as in SpelaionDB, and in yours it never
makes a type unguarded here. Any other field is an error.

### `clusters/payments.toml`

A Kubernetes entry (CONT-11, ADR-015): which context, which namespace and which of its pods.
The context is a variable, since each person's kubeconfig names the same cluster its own way;
nothing in the file is a credential, and nothing in it names a program or a kubeconfig: those
are only yours (`[kubernetes]` of `ssh/settings.toml`). See [Clusters](#clusters).

```toml
#:schema https://spelaion.dev/schema/ssh/cluster.schema.json
schema_version = 1
name = "Payments"
env = "prod"
context = "${user.kube_context}"
namespace = "payments"

[selector]
app = "payments-api"
```

### `known_hosts`

OpenSSH's format, reviewed by the team. It is checked before your own, so a newcomer's first
connection to a bastion is already verified. A key that differs from it blocks, even when your
own file has the right one. The app reads it and never writes it, and uses it only once you
trust the folder, and only the entries you trusted: one added or changed after a `git pull` is
not used until you review it. A team's server uses its own folder's file; your own servers use
the file of every open folder you trust.

## The personal folder

```
spelaion/
├── user.toml                   your values for the variables (shared with SpelaionDB)
├── servers/                    your own servers, in the same format
├── tunnels/                    your own network profiles (shared)
├── known_hosts                 keys you accepted in the app, and the host certificate
│                               authorities you trust there (shared)
├── connection-types.toml       your own environment types (shared)
└── ssh/                        SpelaionSSH's own
    ├── team-folders.toml       the team folders you have open
    ├── trusted-folders.toml    the team folders you trust, and what they looked like
    ├── agents.toml             which servers agents may use
    ├── server-figures.toml     the servers whose CPU, memory and disk you see
    ├── keys.toml               key files you added to the keys page
    ├── settings.toml           your preferences
    ├── schemes/                your own color schemes, one file each
    ├── running.lock            empty: how the app knows whether another copy is open
    ├── agents-work.lock        empty: how the app knows that an agent is doing something
    ├── agents-gate.lock        empty: no agent's call starts while an update is installed
    ├── agents-installer        on Windows, the time the update's installer started; soon removed
    └── state.db                the audit, the windows to restore, recent and pinned servers
```

### `user.toml`

Your value for each variable the shared files name. The app asks for a missing one the first
time it is needed and writes it here. Not for passwords.

Before a connection opens, the app asks in one dialog for every value it needs that you have
not given (SSH-85): its variables with no value, written here, and the named secrets
(`keychain:<name>`) it and its network profile use that are not in your keychain, saved there.
A second connection that names the same ones asks nothing. Settings → Variables and secrets
lists your variables, to change or remove, and the named secrets of your connections (personal
ones, and trusted team folders' with no change waiting), saying whether each is kept, to
change or remove; a secret's value is never shown.

```toml
[vars]
name = "ana"
deploy_key = "~/.ssh/deploy_ed25519"
```

### `ssh/settings.toml`

Your preferences, written by the app's settings page and applied to every window at once
(SSH-48). SpelaionSSH's own file: SpelaionDB never reads it. It holds no secret, and nothing in
it chooses a program or turns agent access on. Every field may be left out and then has its
default, so a missing file is every default; a file that does not load is shown, the defaults
apply, and it is never rewritten until it is fixed. Its JSON Schema is
`crates/spelaionssh-config/schema/settings.schema.json`.

```toml
#:schema https://spelaion.dev/schema/ssh/settings.schema.json
schema_version = 1

[appearance]
theme = "system"                # system, light or dark
interface_size = 100            # 90, 100, 110, 125 or 150 (percent)
sidebar = "left"                # left or right
language = "system"             # system, en or es

[terminal]                      # a folder or a server may override some (TERM-4)
font_family = "Cascadia Mono"   # absent: the app's own list of monospace fonts
font_size = 13                  # 6 to 72
scrollback = 2000               # lines, up to 1,000,000
scrollbar = true
cursor_shape = "block"          # block, underline or bar
cursor_blink = true
bell = "visual"                 # visual, sound or none
type = "xterm-256color"         # TERM, for a server that says none
renderer = "webgl"              # webgl or dom: what draws the terminals
environment_border = true       # a border of the environment type's tone around its panes
environment_tint = false        # a tint of that tone on their terminals' background
scheme = "system"               # the color scheme of a server whose files name none: system
                                # (the app's own of its theme), light, dark or one of ssh/schemes/

[[terminal.highlight_rules]]    # what stands out in a session's output, below; absent: a few
id = "error"                    # ready to turn on, all off
text = "ERROR"
kind = "word"                   # word, or pattern (a regular expression)
tone = "red"                    # neutral, green, blue, amber or red
on = true                       # false when absent

[scrolling]
on_output = "stay"              # stay or end, when output arrives while scrolled up

[mouse]
right_button = "menu"           # menu or paste
middle_button = "nothing"       # paste or nothing; absent, paste on Linux, nothing elsewhere
select_to_copy = false

[tabs]
close_on_clean_exit = true      # a clean exit closes its pane, and the tab with its last pane
remote_title = false
window_title = "{name}"         # {name}, {user} and {host}, the server's own
reopen_sessions = false         # restored tabs connect at start, only after a clean exit

[closing]
ask = "live_session"            # live_session or several

[opening]
ask_above = 10                  # opening more servers than this at once (a folder, what the
                                # filter shows) asks first, with their list; 1 to 500

[connection]
keepalive_interval = 15         # seconds, for a server that sets none; 0 sends none
lock_unused_keys_after = 0      # minutes a key unlocked until the app closes may go unused
                                # before it is locked again; 0 keeps it until "Lock keys"
x11_display = ""                # where servers with `session.x11` show windows, such as ":0";
                                # empty, the app's DISPLAY, else ":0" when an X server is set

[tree]
follow_active_tab = false       # the tree selects the server of the tab in front

[notices]                       # what you are told about sessions you are not looking at
connection_lost = false         # one lost its connection (TERM-15)
system = false                  # what marks a tab is a system notification too

[updates]                       # the app's signed updates, from its GitHub releases
check_on_start = true           # ask for a newer version when the app starts
prereleases = false             # offer pre-releases too (0.3.0-rc.1)

[session_log]                   # writing sessions' output to files (TERM-8)
every_session = false           # a server or folder can still turn its own on or off
directory = ""                  # a full path; empty is ssh/logs in this folder
file_name = "{name}_{date}_{time}.log"  # {name}, {host}, {date}, {time}; no folders
format = "text"                 # text (as shown) or raw (the bytes the server sent)

[x_server]                      # your own X server, which the app may start and stop (SSH-133)
program = ""                    # a path or a name on the PATH, such as
                                # "C:/Program Files/VcXsrv/vcxsrv.exe"; empty: none
args = []                       # each one, such as [":0", "-multiwindow", "-clipboard"]
start = "first_session"         # first_session, with_app or never

[local_shell]                   # the shell a local shell tab runs (SSH-108)
program = ""                    # a path or a name on the PATH, such as "pwsh" or "/bin/zsh";
                                # empty: the system's own
args = []                       # each one, such as ["-NoLogo"]; only with a program

[kubernetes]                    # your kubectl and the kubeconfig it reads (SSH-99)
kubectl = ""                    # a path or a name on the PATH; empty for kubectl
kubeconfig = ""                 # a full path (or from ~/); empty: kubectl's own default

[files]                         # the file explorer, on this computer (SSH-170)
editor = ""                     # what "Edit" opens a server's file in: a path or a name on the
                                # PATH, given the file's path; empty: a local text editor
[shortcuts]                     # your own keys for the app's commands; the rest keep theirs
toggle_side_panel = "Ctrl+Shift+B"
full_screen = ""                # "" takes a command's keys away
```

`[x_server]` is one more of your own tools (ADR-018): only these settings name it, never a
team folder, and it runs from its list of arguments, never a shell line. The app downloads and
installs nothing.

- **When it starts:** `first_session` (the default), when a session with X11 forwarding opens
  and no X server answers at the display; `with_app`, when the app starts (and for a session, if
  it is not running then); `never`, only with Settings' Start.
- **It is given 10 seconds to answer** at the display. One that does not is stopped, and the
  session opens without X11, saying why.
- **Only what the app started is stopped:** by Settings' Stop, and when the app closes. An X
  server that was already running is used and left alone.
- With no program set and no X server answering, the session says what to install.

`[kubernetes]` is only ever yours: a team folder never names a `kubectl` or a kubeconfig. The
kubeconfig named is the one read, passed both as `--kubeconfig` and as `KUBECONFIG`, and the app
never changes its current context: every call names its context. Without `kubectl`, the app
says so and the rest works.

`[files]` is only ever yours too (FILE-5): `editor` is the program "Edit" opens a server's file
in, run with the local copy's path as its one argument, never a shell line; with none, the
local text editor. A server's own `[files]` (below) has no such field, and a
team folder cannot choose one.

`[shortcuts]` names a command by its id, as Settings' Shortcuts and the command palette list
them (`command_palette`, `toggle_side_panel`, `full_screen`, `close_tab`…). Keys are `Ctrl`,
`Shift` and `Alt`, each once, then one key (`Ctrl+Shift+P`, `Ctrl+,`, `F11`); Ctrl stands for
Cmd on macOS. A shortcut needs Ctrl or Alt unless it is a function key, and anything else is
refused when the file is read.

`[[terminal.highlight_rules]]` (TERM-14, SSH-306) are the words and patterns that stand out in a
session's output, written in Settings' Highlighting:

- `id` names the rule in other files: letters, digits, `-` and `_`, no two the same. `text` has
  1 to 200 characters, and there are at most 50 rules. Where two rules meet, the first wins.
- A `word` is found whole, in upper or lower case. A `pattern` is a regular expression that
  matches upper and lower case as written: characters, classes (`[a-f]`, `\d`, `\w`, `\s`, `.`),
  groups, `|`, the repeats, `^`, `$`, `\b` and `\B`. Lookarounds, back references, `\p{…}` and
  flags are not taken: Settings says so beside the rule, which then marks nothing.
- The rules that are `on` are every session's. A server or a `_folder.toml` of your personal
  folder may name the ones it uses instead, on or off here: `[terminal] highlight = ["error"]`,
  `[]` for none. It replaces a folder's list whole, and an id you do not have marks nothing.
- The rules are each person's own: a team folder's `highlight` is ignored, trusted or not, and no
  server's or folder's file can hold a rule.

### `ssh/schemes/<name>.toml`

A color scheme of your own (TERM-4, SSH-49), made in Settings by duplicating one and changing
its colors. A scheme is colors and nothing else, each `#rrggbb` (or `#rrggbbaa`):

```toml
schema_version = 1
name = "Production red"
background = "#1a0f10"
foreground = "#f0e6e6"
cursor = "#ffb938"
selection = "#ff6b6b4d"

[colors]
black = "#484f58"
red = "#ff7b72"
# … green, yellow, blue, magenta, cyan, white, then bright_black to bright_white
```

A folder's or a server's `[terminal] scheme = "prod-red"` names one, `light` and `dark` being
the app's own. A name you do not have (a team folder's, say) falls back to your default, and
the session's tab says so.

### `ssh/agents.toml`

The only place agent access is written: never in a server's or a cluster's file, so a team
folder cannot turn it on. Everything is off for a server that is not here. Each entry names one
thing: a server itself (`server`), the containers of a server's Docker or Podman (`server` with
`containers = true`, CONT-12), or the pods of a cluster entry (`cluster`, its id under
`clusters/`). Each is turned on alone: a server's access never reaches its containers, nor
theirs the server. An entry that names both a server and a cluster, or neither, or puts
`containers` beside a cluster, makes the whole file not load, and then no agent gets anything.

The capabilities are `run_commands`, `read_files`, `write_files` and `interactive_shells`, each
`false` unless the entry says `true`. `interactive_shells` (ADR-028) gives agents shells of
their own on an SSH server: a terminal of 120 by 40 they type into and whose screen they read,
at most two on a server and four in all, closed after ten minutes with no input and no read.
None of the server's `[session]` settings reach such a shell (no agent or X11 forwarding, no
login commands, no forward with the session, no `command`, `env` or `start_directory`), and no
secret of yours is ever typed into it: a program that asks for a password there gets what the
agent types, so give the agent's account what it needs without a password, or not at all. Run
commands does not imply it, nor it run commands. It goes beside a server itself only: put
beside `containers = true` or a `cluster`, it makes the whole file not load.

`approve_in_app` (default `false`, ADR-034) makes every command, file written and input typed
by an agent on that server wait for your approval in a running SpelaionSSH: "Approve each in
the app" in the MCP agents page's Security. The app shows the server, the agent's client, and exactly
what would run or be sent (for input, the shell's screen too); nothing runs until you approve
it, and it is refused when no SpelaionSSH is running, when SpelaionSSH is too busy to respond,
when you do not answer in time (two minutes, or your `approval_wait_seconds`), or when the agent
gives the call up. Reading is not asked. It is not a capability: it
gives agents nothing alone. It goes beside a server itself only, like `interactive_shells`, and
turning it off on a guarded server asks twice. While the app runs it keeps a key for this in
`ssh/approval.key` (and, outside Windows, `ssh/approval.sock`), gone when it quits.

At its top, `propose_connections` (default `false`) lets agents propose new connections for
your personal folder (ADR-035, MCP-9): "Agents may propose new connections" in the MCP agents
page's Security. A proposal writes nothing: it waits in the local store until you review it in the app,
where each connection is shown with what it would inherit that sends or runs something, and
only the ones you tick are written, with agent access off. A team folder's `agents.toml` is
never read, so it cannot turn this on either.

Four more fields at its top hold for every agent (ADR-039), "Every agent" in the same page:

- `read_only` (default `false`): agents can only read, on every server, container and pod. Every
  command, file written and use of a shell is refused, whatever the entries below say; they
  count again when it is off.
- `approve_every_write` (default `false`): every command, file written and input typed waits for
  your approval, on every server and in every container and pod, as `approve_in_app` does for
  one server.
- `approval_wait_seconds` (default `120`): how long such a call waits for your answer, from `10`
  to `600`. A value out of that range makes the file not load, and agents get nothing.
- `approval_notice` (default `true`): the system shows a notification when a call waits and no
  SpelaionSSH window is in front. It names the agent's client and the server, never the call.

Turning `read_only` or `approve_every_write` off in the app asks twice when a guarded server or
cluster is affected. A SpelaionSSH from before these fields does not load a file that has them,
and gives agents nothing until it is updated.

```toml
schema_version = 1
propose_connections = true
approve_every_write = true
approval_wait_seconds = 300

[[access]]
folder = "/home/ana/work/infra"
server = "prod/web-1"
read_files = true

[[access]]
server = "lab/sandbox"          # no folder: a personal server
run_commands = true
read_files = true
write_files = true
interactive_shells = true       # shells of the agent's own (ADR-028)
approve_in_app = true           # each command, file and input waits for you in the app

[[access]]
server = "lab/sandbox"
containers = true               # its containers, apart from the server itself
run_commands = true

[[access]]
folder = "/home/ana/work/infra"
cluster = "shop"                # the pods clusters/shop.toml means
read_files = true
```

### `ssh/server-figures.toml`

Written by the app when you choose **Show CPU, memory and disk** in the menu of a server or a
folder of the tree (ADR-041, TERM-13). Off by default. Each entry names one thing, and says `on`
or not:

```toml
schema_version = 1

[[show]]
tree_folder = "prod"            # every server under servers/prod/, one added later too
on = true

[[show]]
server = "prod/legacy"          # but not this one
on = false

[[show]]
folder = '/home/ana/work/infra' # a team folder, by its root
tree_folder = ""                # everything in it
on = true
```

`folder` is the team folder an entry is about, left out for your own servers. An entry has
either `server`, a server's id, or `tree_folder`, a folder's path under `servers/`, `""` being
the whole of it. The entry nearest to a server decides: its own, then its folder's, then each
folder's above. Two entries about the same thing are an error. If the file does not load, no
server's figures are shown and the app says why; it is never written over.

A server or folder you move or rename in the app takes its entry along, to another layer too, and
one you delete takes it away. A new server never starts with an entry left at its path; what its
folder's entry says applies to it.

It is yours alone: a server's file and `_folder.toml` have no field for it, so a team folder
cannot turn it on for you.

### `ssh/team-folders.toml`

Written by the app: the team folders you have open, each by its root (the directory that holds
`.spelaion/`), in the order you opened them, and whether you opened it read-only (SSH-88): a
read-only folder is never offered as a place to save, and its servers open in the editor with
nothing to change. A team folder does not have to be a git repository: any folder with a
`.spelaion/` opens the same way, a network share included; git is still where a team reviews
its changes. A folder that cannot be reached (a share that is down) stays in the tree, its
servers listed as you last trusted them, and none opens until it is back. Opening a folder lists its connections and
trusts nothing; closing it keeps its trust, so opening it again asks nothing you accepted. A
folder that moved and left a link at its old path, or whose name only changed case, stays open by
the path it has now, and is trusted again as a new one. A
file of this name inside a repository is never read. If it does not load, no team folder is
open and the app says why; it is never written over.

```toml
schema_version = 1

[[folder]]
root = 'C:\repos\infra'

[[folder]]
root = '\\files\ops\connections'
read_only = true
```

Saving asks where (TEAM-10): a new connection goes to your personal folder or to a team folder
you trust and may save in, and "Move to…" moves one between them. What the app saves in a team
folder is yours: its snapshot is recorded, so it needs no review on your machine. A server that
changed in the folder since you trusted it is never saved over, deleted or moved out until you
review the change. Moved into a team folder, a connection is one new file there, as it was. The
same holds for the tree's folders (SSH-304): one is changed only when everything the app reads in
it is as you trusted it, and what it then holds needs no review on your machine.

### `ssh/keys.toml`

Written by the app's keys page (Settings → Keys and agents): key files you added though no
server names them, so the page lists them and can load them into an agent. Paths as you typed
them; `~/` is your home folder. It holds no secret; removing a key from the list does not touch
the file.

```toml
schema_version = 1

[[key]]
path = "~/.ssh/id_deploy"
```

A key's passphrase may be remembered in the system keychain, when you tick it in the
passphrase question (unticked each time): the entry `key:<the key file's canonical path>` in
the keychain service `Spelaion`, the one SpelaionDB reads too (its ADR-090). It is read before
asking, written only once it unlocked the key, and deleted when it no longer does; the keys
page says which keys have one and forgets it. Only the desktop app reads it: `spelaionssh mcp`
and the command line never do.

### `ssh/trusted-folders.toml`

Written by the app. For each team folder you trust, a snapshot of every server and folder
file (every field but the display name and the description), every network profile, every
cluster (the same), every snippet (every field but the description: **its name is pinned**,
ADR-031), of `known_hosts` entry by entry and of the environment types' safeguards (not their names or
tones). After a `git pull`, a server whose file, a `_folder.toml` above it, its network
profile in the folder, the environment types or the folder's `known_hosts` differ from their
snapshots is not used: what changed is shown to you field by field (`servers/prod/web.toml:
host`, before and after, as written: no variable replaced; `known_hosts: bastion` for each
entry gone or new), and accepting it records the new snapshots of that server's items only
(and of the folder's `known_hosts`). A cluster is held back the same way when its own file or
the environment types differ, and a snippet when its own file does. A new server, folder file,
profile, cluster or snippet is a change too. A
repository cannot write
this file, and a folder trusted in SpelaionDB is asked about again here. A file of the folder
that does not load is not recorded: once it loads, it is new.

The app also reviews a whole folder at once (SSH-84): every server, folder file, profile,
cluster and snippet that changed, is new or is gone, the environment types' safeguards and `known_hosts`, each an
item you accept on its own or all together. Accepting an item records that item's snapshot
and nothing else, and only as you were shown it: if its file changed again while you read
it, nothing is accepted and you read it again. A file that does not load is not an item: it
is shown with its problem, and reviewed once it loads. The app notices a change on disk
while it is open (a pull, a shared folder), within a few seconds, without a restart.

## Moving to another machine

Settings → Connections → "Move to another machine" (SSH-74, ADR-023) exports your personal
servers, the personal `_folder.toml` above them, the personal network profiles they name and
the keychain values they name, into one file encrypted with a passphrase of at least 12
characters (Argon2id and AES-256-GCM, the same choices as SpelaionDB's). Team folders are
never in it: they move with their repository. Nor are `known_hosts`, the trust file,
`user.toml` or your settings: the new machine asks each server's key again.

Importing it on the new machine reads the file only with its passphrase; a changed byte is
refused as a wrong passphrase is, and nothing is written. Every item is checked first and
listed: new, already here (kept unless you choose to replace it), or not imported and why. An
import never brings a server or profile whose password runs a program or is read from the
environment (`cmd:`, `op://`, `env:`), a hop reached by a command, a profile with a program to
run before its route (`[before]`), a `${env:…}` variable, or a local shell (a server with
`protocol = "local"`, or one a `_folder.toml` would make local), since it would choose a
program to run on the new machine; add those again by hand. The export carries them as they
are written, like every chosen server, and the import lists each as not imported, with why. A
named secret is imported only when the file carries it and this machine keeps no other under
that name. A server is checked with the `_folder.toml` files that will be above it afterwards,
the file's or the ones this machine keeps: one that would take a named secret, a program or an
environment variable from a folder file of this machine is not imported. The list shows each
server's host, and says when a server forwards your SSH agent to it. Each item's passwords go
to the keychain first, read back, then its file; if a step fails, what it changed is put back.

The file is for moving passwords, not for keeping them: delete it once imported.

## Port knocking

For a host whose firewall opens the SSH port only after a sequence of knocks on other ports,
a server's file or a folder's lists them, in order. The app sends them itself, with no
external program, then connects.

```toml
knock = [{ port = 7000 }, { port = 8000, protocol = "udp" }, { port = 9000 }]
knock_pause_ms = 200
```

- A knock is TCP unless it says `protocol = "udp"`. The pause, in milliseconds, follows every
  knock, the last too, so the host has time to open its port: 200 when absent, at most 10000.
- The knocks go to the first address the route reaches: the server when it has no network
  profile, else the first hop of its profile. A profile cannot hold the sequence itself: it is
  SpelaionDB's file, and gets no new field.
- **A route that starts with a proxy cannot knock**, and such a server is refused. Knocking
  through the proxy would open the port to everyone behind that proxy, since they all reach
  the host from its address; knocking around it would send packets from your own address,
  bypassing the proxy you chose. Neither is what the person asked for.
- A knock waits for no answer, and one that fails is not an error: the connection that follows
  says what happened, naming the address that did not answer.

## Port forwards

A server's forwards are started from its menu in the tree, "Start forwards", with no terminal
needed, and listed in the window's Forwards view with their state, until stopped. One with
`with_session = true` also starts on its own when a session of the server connects:

```toml
[[forwards]]
type = "local"        # 127.0.0.1:15432 here → db.internal:5432, from the server
port = 15432
to_host = "db.internal"
to_port = 5432
with_session = true   # starts with the server's sessions, stops with the last

[[forwards]]
type = "remote"       # the server's 127.0.0.1:8080 → 127.0.0.1:3000, from this computer
port = 8080
to_host = "127.0.0.1"
to_port = 3000

[[forwards]]
type = "dynamic"      # a SOCKS5 proxy on 127.0.0.1:1080, through the server
port = 1080
```

- A local or dynamic forward listens on this computer's `127.0.0.1` only; a remote one asks the
  server to listen on its own `127.0.0.1`. There is no field for another address.
- `port = 0` lets the system (or, for a remote forward, the server) choose; the Forwards view
  says which.
- A local or remote forward needs `to_host` and `to_port`; a dynamic one has neither. A file
  that says otherwise does not resolve, naming the forward by its number.
- A folder's `[[forwards]]` reach every server in it and below, unless one says its own: a list
  replaces, and `forwards = []` says none. A Telnet server has none.
- A forward whose connection ends fails, saying why, and is not opened again on its own.
- `with_session = true`: the forward starts when a session of the server connects, on that
  session's connection, unless it is running already; a second session does not start it
  again. It stops when the server's last session closes. A session connected again (the person
  reconnects it) starts it again. Absent or `false`, it starts only from the menu. The
  editor's Forwards section sets it as "Starts: With a session".
- `knock` is a list: a server's own replaces a folder's whole, and `knock = []` knocks nothing
  whatever a folder says. From a team folder, the sequence is one more field of the review of
  its changes.

## Post-quantum key exchange

The app offers every post-quantum key exchange it can speak before any classical one, so a
session with a server that has one cannot be recorded today and read later by breaking
classical cryptography. In this order: `mlkem768x25519-sha256` (OpenSSH's default since
10.0), `sntrup761x25519-sha512` and `sntrup761x25519-sha512@openssh.com` (OpenSSH's first
choice from 9.0 to 9.9), `mlkem768nistp256-sha256` and `mlkem1024nistp384-sha384`. A server
with none of them connects with a classical exchange, as before. Each hop of a route is a
connection of its own, with its own key exchange. Beside a session's status ("Connected") a
padlock says which it is:

- closed and green: every hop's exchange is post-quantum;
- closed and amber, with an exclamation mark: one is not (an older server, network
  equipment);
- open and red: the session uses an algorithm only `legacy_algorithms` offers (below), which
  also keeps its own notice over the terminal.

Pointing at it names what was agreed and says what it means; a tab's tooltip and the
connection log say each hop's exchange too. Nothing is blocked and there is nothing to
configure: no file can hide it.

The green padlock is about the key exchange only. Host keys and your own keys are still
classical: it does not mean a connection is safe against a quantum computer.

## Legacy algorithms

Old equipment (switches, appliances, servers nobody updates) may speak only key exchanges
and ciphers that current servers have dropped. A server's file, or a folder's, can turn them
on for that server (ADR-019):

```toml
legacy_algorithms = true
```

- It adds, **after** every modern one, the key exchanges `diffie-hellman-group14-sha1`,
  `diffie-hellman-group-exchange-sha1` and `diffie-hellman-group1-sha1`, and the ciphers
  `aes256-cbc`, `aes192-cbc`, `aes128-cbc` and `3des-cbc`. A server that offers anything
  better gets that, and nothing legacy is used.
- **It weakens the connection**: someone on its path who can break those algorithms can read
  or change it. Turn it on only for the equipment that needs it.
- A session that ends up using one says so and names it. A server that has nothing in common
  with the app is refused with what it offered, and the message says when this switch would
  let it connect. Nothing turns it on by itself.
- It is for the server only: the hops of its network profile (SpelaionDB's file) are never
  offered a legacy algorithm. SSH only: a Telnet server cannot have it, and a folder's does
  not reach one.
- A single value, inherited from the folders above; `false` when no file says it. From a team
  folder it is a field of the review of its changes, marked as one that weakens the
  connection.
- Host keys keep their rules: an unknown key is confirmed, a changed key blocks.

## Importing from OpenSSH

```
spelaionssh import openssh [--write] [<config>]
```

It reads an OpenSSH client configuration, `~/.ssh/config` by default, the way `ssh` reads it.
For each host, the first value of each keyword among the `Host` blocks that match it, in
order, so a `Host *` at the end gives defaults. Without `--write` it only says what it found;
with it, it writes the servers into your personal folder's `servers/openssh/` and the jumps
into `tunnels/openssh/`. A file that is already there is kept, never replaced.

- **One server per host the file names** (`Host web-1 web-2` is two). A block of patterns
  (`Host *.prod`, `!name`) is not a server: what it says goes into the hosts it matches.
- **Imported:** `HostName` (with `%h`), `User`, `Port`, the first `IdentityFile` and
  `CertificateFile` (`~` and `%d` for the home folder), `IdentityAgent none` (no agent),
  `ProxyJump`, `ServerAliveInterval`, `ServerAliveCountMax`, `ConnectTimeout`, `ForwardAgent`
  and `ForwardX11` (yes or no).
- **A `ProxyJump` becomes a network profile**, in SpelaionDB's format with nothing added. Each
  jump is read with the file's own options for it, and the jumps of a jump come first. Servers
  with the same jumps share one profile; `ProxyJump none` is `tunnel = ""`.
- With no `User`, a server logs in as `${user.name}`, your name in `user.toml`, asked once if it
  is not there (`ssh` would take your account's). It tries the agent, its key, then what the
  server asks (keyboard-interactive, a password); no password is stored.
- **A report of everything not imported**, with its line: `Match` blocks and `Include` (`ssh`'s
  to evaluate when it connects), and each keyword the app has no field for. A host reached
  through a `ProxyCommand`, or through a `ProxyJump` that cannot be imported, is not imported
  at all: reaching it directly would go around the way its file says to reach it, and an
  imported file never chooses a program to run.
- A `$` of the file stays a `$`: it never becomes one of the app's variables.

## Importing from PuTTY

```
spelaionssh import putty [--write] [<sessions.reg or folder>]
```

It reads PuTTY's saved sessions. On Windows PuTTY keeps them in the registry, and the app
does not read the registry: export the key
`HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions` with the registry editor (File,
Export) and name the `.reg` file. Away from Windows, the folder `~/.putty/sessions` is read
when no file is named. Servers go to `servers/putty/`, their routes to `tunnels/putty/`.

- **One server per saved session**, named after it (`web%201` is `web 1`). `Default Settings`
  is not a server; a session with no host, or whose protocol is not SSH or Telnet (serial,
  raw, rlogin, SUPDUP), is not imported.
- **Imported:** the host (a `user@host` in it gives the user), the port when it is not the
  protocol's own, the user, the private key (a `.ppk` is named as it is), the detached
  certificate, whether to try the agent and keyboard-interactive, agent and X11 forwarding,
  the terminal type when it is not `xterm`, the keepalive, the environment variables, and the
  `-L`, `-R` and `-D` forwards. A session log is turned on; its file name is reported.
- **A proxy becomes a network profile**, shared by the sessions that use the same one: an SSH
  jump (`ProxyMethod` 6) is a hop, taken from the saved session of that name when there is
  one, with that session's own proxy or jump before it, and so on (a host that is no saved
  session goes through the proxy of `Default Settings`, if it has one, as in PuTTY); SOCKS 4,
  SOCKS 5 and HTTP are a proxy. The proxy is always given the server's name to
  resolve: a network profile has no field for PuTTY's `ProxyDNS`, so the report says when
  PuTTY resolved the name on your computer (`ProxyDNS` at No, or at its default, Auto, with
  SOCKS 4). A SOCKS 4 proxy without SOCKS 4a does not reach that server until its `host` is an
  IP address. A stored proxy password is never
  imported: the profile asks for it and the keychain keeps it, except for SOCKS 4, which has
  none. Telnet, a local command and SSH's exec and subsystem proxies are not imported: the
  session is refused, so it is never reached around the way its file says. So is one whose jump
  is a saved session reached that way or of another protocol than SSH (Telnet, raw, serial),
  whose jumps go round in a circle, or that goes through more than 16.
- **A report** names each session it skipped and why, each setting the app has no field for
  that is not PuTTY's default (a remote command, compression, host keys typed by hand, GSSAPI,
  a code page that is not UTF-8), and how many of PuTTY's other settings it did not read.
- A `$` of a session stays a `$`: it never becomes one of the app's variables.

## Importing from WinSSHTerm

```
spelaionssh import winsshterm [--write] [<connections.xml>]
```

It reads WinSSHTerm's connections file, `Documents/WinSSHTerm/config/connections.xml` by
default. Its folders become folders under `servers/winsshterm/`, and its proxies network
profiles under `tunnels/winsshterm/`.

- **Imported:** the name, host, port, user and description, the private key (a `.ppk` as it
  is), the certificate, X11 forwarding, the files' protocol (SFTP or SCP), and the launch tool
  (an RDP or VNC client, a browser) as one of the server's tools, with its port.
- **A proxy becomes a network profile**, one per distinct one: a jump server is a hop, SOCKS 4,
  SOCKS 5 and HTTP are a proxy. A local command is not imported, and the connection is refused.
- **No stored password is imported.** WinSSHTerm encrypts them with a key file of its own;
  each is reported, and the server asks the first time.
- **A report** names each connection refused and why (no host, a name used twice, a proxy
  that cannot be imported), a custom launch tool, and every attribute it does not read, by
  name and never with its value.
- A `$` of the file stays a `$`: it never becomes one of the app's variables.
- The file is read as XML with no document type: a file that declares one is refused.

## Files

How the file explorer and transfers reach a server (FILE-9): a `[files]` table in a server's
file, or a folder's for every server below.

```toml
[files]
protocol = "scp"              # or "sftp"; absent: SFTP, else commands and SCP
port = 2022                   # absent: the shell's port
name_encoding = "iso-8859-1"  # absent: utf-8
```

- `protocol` forces one. Without it the app uses SFTP, and on a server that has no SFTP
  subsystem, or accepts it and has no program for it, it lists by commands and copies by SCP
  (FILE-6). `scp` goes by commands and SCP even when the server has SFTP; `sftp` never falls back to SCP, and a server without it says
  so. Browsing as another account through `sudo` (FILE-8) needs SFTP.
- `port` is for a server whose SFTP listens on a port that is not the shell's. The files then
  go on a connection of their own, through the same route and with the same credentials: the
  secrets the server's file names, the agent and the keys you unlocked. Nothing asks again for
  what the app has; a password you typed for the shell and did not keep is asked again, as for
  any new connection. The explorer then does not share the session's connection. That port has
  its own host key entry (`[host]:port`), as with OpenSSH.
- `name_encoding` is for old servers whose file names are not UTF-8, with the WHATWG's labels
  (`iso-8859-1`, `windows-1252`, `shift_jis`, `koi8-r`…). It changes only how a name is shown
  and typed: a file is always used by the bytes the server gave, so a name that does not decode
  is still listed, transferred, renamed and deleted. A name typed with a character the encoding
  has no place for is refused, never sent changed.
- SSH only: a Telnet server cannot have it, and a folder's does not reach one. No external
  program is ever started (ADR-010).

## Start directory

Where a server's shell starts and its file explorer opens (TERM-10), as WinSSHTerm's "Login
Dir":

```toml
[session]
start_directory = "/srv/app"   # or "~/projects/app"; "~" is the home directory
```

- Absolute, or relative to the home directory; `~/` at its start stands for the home
  directory, and `~` alone is it. Empty is an error: a server that must start at home when a
  folder above says otherwise writes `~`. Variables are replaced in it, and a folder's value is
  inherited like the rest of `[session]`.
- SSH has no way to ask for a starting directory. The app asks the server's login shell, with
  a fixed probe, whether it reads a quoted path as a POSIX shell does, then checks with `cd`
  that the directory can be entered, each on a channel of its own; the session's channel then
  runs a fixed command that changes to the directory, written as one quoted word, and starts
  the account's login shell (`$SHELL -l`) in its place (ADR-022). Nothing is typed into the
  shell. As with any command, the server shows no message of the day for it.
- A directory that cannot be entered, a login shell that is not a POSIX one (`fish`, `tcsh`),
  or a server that allows only one channel per connection does not stop the session: it starts
  in the home directory and says why. The explorer opens in the home folder in the same way.
- A `[session] command` runs where the server starts it, in the home directory: the start
  directory is the shell's. The explorer still opens there.
- SSH only.

## Login commands

Lines sent to a server's shell after each login (TERM-11), as WinSSHTerm's "Login Cmds":

```toml
[session]
login_commands = ["cd /srv/${user.app}", "source env.sh"]
```

- Each is one line, sent followed by Enter, in order. An empty one, or one with a line break or
  another control character (a tab aside), is an error. Variables are replaced in them, and `$$`
  writes a `$`: a shell's `$HOME` is written as it is, its `${PATH}` as `$${PATH}`.
- A folder's list is inherited whole; a server's own list replaces it, and nothing of the
  folder's is added. `login_commands = []` says none.
- They are sent once per login the person asked for: opening the server, or reconnecting it
  from its tab. Nothing else sends them: not a window that shows the session again, not a tab
  moved to another window, and never a reconnection on its own (there is none).
- They are not typed ahead: they wait until the shell has printed its prompt and gone quiet,
  and, when it asked the terminal where its cursor is (BusyBox's shell does at every prompt),
  until that answer came. A program that prints nothing gets them two seconds after the login.
- They hold no secret: there is no variable for a password, and none is ever added.
- SSH only.

## Snippets

Saved lines (WORK-9), each a file of `ssh/snippets/` in the personal folder, its id its path
there without `.toml`:

```toml
#:schema https://spelaion.dev/schema/ssh/snippet.schema.json
schema_version = 1
name = "Disk free"            # shown and searched; the file's name when absent
description = "Free space"    # optional
line = "df -h ${server.host}"
keys = "Ctrl+Alt+D"           # optional: sends it to the session in front
button = true                 # optional: a button above the terminal
```

- `line` is one line, sent followed by Enter, with these variables, replaced for each session
  by the values of its own server, as the session last opened: `${server.name}`,
  `${server.host}`, `${server.port}` and `${server.user}` (the last hop's), and
  `${server.tags}` (joined with `,`). `$$` writes a `$`. Any other `${…}` is an error, so a
  shell's `${PATH}` is written `$${PATH}`; a `$` before anything else is written as it is. A
  local shell or a container's session has its name and tags only: a snippet that uses another
  value is refused for it, naming it, and goes to no session.
- **A value someone else wrote puts nothing but itself into a line** (SSH-238, SSH-245, the
  owner's decision of 2026-12-09, ADR-022's allowlist). A team folder's server's name, host,
  user and tags, and the name of a container or a pod, go in only when the value is not empty,
  does not start with `-` or `@`, is not only dots (`.`, `..`: with `rm -rf /srv/apps/${server.name}`
  a name of `..` would remove `/srv`), and holds only ASCII letters, digits and `. _ - : @`.
  Each tag is checked alone, so the `,` that joins them still separates them. When any chosen
  session's value fails, **the line goes to none of them**: before anything is sent, the window
  names every such session, the variable and why (the first character found, as `U+003B`), and
  nothing is sent later. No value is changed, trimmed or quoted to make it pass. A team server's
  name is not pinned by trust, so a renamed server is caught here, not by a review. Where the
  server lives decides it, not whose snippet it is: a personal server's values, a quick
  connection's and the person's own local shell's name go as written, spaces and slashes
  included; a container's or a pod's session on the person's own server is not the person's,
  so a pod with its container, named `pod/container`, cannot give `${server.name}` (its `/`).
  The command runner builds each server's line the same way: one refused server and
  the command runs on none. `crates/spelaionssh-config` (unit tests on every character listed)
  and `crates/spelaionssh-core/tests/command_bar.rs` and `tests/runner.rs` (a trusted team
  folder, a hostile value among clean sessions, a server renamed after trust) try to get around
  it.
- No variable gives a secret, and none is ever added.
- `keys` are written as `[shortcuts]` writes them. Keys a command, a pane or the terminal's
  search has are not a snippet's: the command keeps them, and Settings says so.
- A snippet is sent from the palette ("Send snippet: …") to the session in front, every member
  of its input group or the sessions ticked, after the window shows the line each will get. Its
  keys and its button send it to the session in front. It goes as the command bar's line goes:
  never round an input group, and a production server is named and asked about first.
- Settings' Snippets adds, changes and deletes them, exports every one to a file and imports
  one: an export is `schema_version = 1` and a `[[snippet]]` per snippet, with its `id` and its
  fields. Importing adds the ones whose ids are free and leaves the rest as they are.

### A team folder's snippets

A team shares its routine lines in the team folder's `snippets/` (ADR-031), one file per
snippet, its id its path there without `.toml`:

```toml
#:schema https://spelaion.dev/schema/ssh/team-snippet.schema.json
schema_version = 1
name = "Restart the app"      # shown and searched; the file's name when absent. Pinned
description = "On the server in front."   # optional; not pinned
line = "sudo systemctl restart app # on ${server.host}"
```

- Its fields are those four and no other. **No `keys` and no `button`**: a team cannot take over
  a key the person presses for something else, and such a field is an error at its line. To put
  a team's line on a key, copy it into your own snippets (the copy does not follow later
  changes to the team's file).
- Its `line` has the same variables, and the same set for a value someone else wrote, as a
  person's own snippet, and **no control character at all, not even a tab**: at a shell's
  prompt a tab asks for completion, so what runs could differ from the line reviewed.
- **Reviewed as servers are.** Trusting the folder pins every snippet's fields but its
  description, its name included: what the person reads when choosing what to send, so
  swapping the names of a harmless snippet and a destructive one is a change to review. A
  snippet that is new or changed is shown field by field in the folder's review, and is neither
  listed nor sent until it is accepted. A file that does not load is listed with its problem.
  Nothing of an untrusted folder, or one out of reach, is offered.
- A trusted team snippet is listed in Settings' Snippets (read only, with its folder) and in the
  palette ("Send team snippet: …"), and sent as the person's own are: to the session in front,
  every member of its input group or the sessions ticked, after the window shows each one's
  line, a production server asked about first. The app sends it by its folder and id, never by
  its text: the core reads the line from the files at that moment and sends it only while the
  snippet is as it was trusted. It is not offered in the command runner.
- An agent never gets a snippet, a team's or the person's: no MCP tool lists, reads or sends
  one.
- `spelaionssh check` fails a snippet that does not load: an unknown field (`keys`, `button`, a
  program, agent access), an unknown `${…}`, or a control character in its line, naming the file
  and its line.

## Session log

A session can write what its server sends to a file (TERM-8):

```toml
[session]
log = true
```

- Off unless something turns it on. `log = true` in a server's or a folder's `[session]` turns
  it on, `false` keeps it off, and a server that says nothing follows the settings'
  `every_session`. A folder's value is inherited like any other of `[session]`; SSH only, so a
  Telnet device logs when `every_session` is on.
- Where and how are yours alone: the folder, the file's name and its form are in
  `[session_log]` of your settings, so a team folder can turn a server's log on but never
  choose where it goes. The server's name and host are written into the file's name with
  `/`, `\`, `:` and the other characters a system refuses replaced by `_`: a server named
  `../x` writes `.._x.log`, in the log folder.
- Only the server's output is written, never what you type: a password typed at a prompt
  that does not echo it is not in the file. A program that shows what you type shows it in
  the file too, as on the screen.
- `text` is what the screen shows: the characters and line breaks, without colors and cursor
  moves. `raw` is the bytes as they came, in the server's encoding.
- Each connection writes a new file, named with the date and time it started; one that never
  connects writes none. A file that cannot be written stops the log, not the session.

## A container saved as a connection

A server's file can name a container of its host (CONT-6). Opening the server then connects to
the host as usual and goes straight into that container, with no other step:

```toml
schema_version = 1
name = "Web app"
host = "docker-1.internal"
user = "${user.name}"

[container]
label = "com.example/role=web"   # or: name = "web"; one of the two
engine = "docker"                # docker or podman; absent: docker, else podman
session = "shell"                # shell (the first of bash and sh it has) or logs
```

- **Found when it opens**, among the host's containers, by its name or by a label. A label
  still finds a container that was recreated or renamed. None, or more than one, fails the
  session with a message that names the containers there are. Reconnecting looks it up again.
- **Never a program.** `engine` is one of two, run as the host's `PATH` finds it. A name, or
  a label's key and value, is letters, digits and `_`, `.`, `-` (and `/`, `:` in a label),
  starting with a letter or a digit. Anything else is refused when the file is read, and never
  reaches a command.
- **This server's own:** a `_folder.toml` cannot say it. It is not for Telnet. The host's own
  `[session]` options (environment, agent and X11 forwarding) are not used inside the container.
- In a team folder it is trusted and reviewed like every other field: a change to it waits
  for your review before the server opens.

## A local shell

A shell of this computer is a session like a server's (WORK-8): it opens in a tab or in a pane
beside a remote one, joins input groups, and is reconnected by hand like any other. The command
palette's "New local shell" opens the one `[local_shell]` names in `ssh/settings.toml`, or the
system's own when it names none: PowerShell 7 (`pwsh`), else Windows PowerShell, else `cmd` on
Windows; your `$SHELL` elsewhere (as a login shell on macOS), else `/bin/zsh` on macOS and
`/bin/sh` on Linux. Settings lists the shells found on this computer to choose from.

One can be saved in the tree, as a file of your personal folder's `servers/`:

```toml
schema_version = 1
name = "WSL Ubuntu"
protocol = "local"
program = "wsl.exe"               # absent: the one [local_shell] names, else the system's own
args = ["-d", "Ubuntu"]            # only with a program

[terminal]
scheme = "solarized-dark"
```

- **Only your personal folder can name a program to run.** A team folder's file that says
  `protocol = "local"`, or a server of yours made local by a team's `_folder.toml`, is refused
  when it is opened, trusted or not, and the program it names is never run.
- **It has no server:** `host`, `port`, `user`, authentication, a route, knocks, `[session]`,
  `[files]`, `[container]`, forwards and tools are refused in its file. Its terminal options,
  environment type, description and tags are as a server's; a folder's server defaults are not
  used.
- **Agents never get one:** it is not listed to an agent and no agent call can open it, whatever
  `ssh/agents.toml` says. Nor does it offer files or forwards.
- It starts in your home folder, from its list of arguments: no shell line is built.

## External tools

A server can open in another program, instead of a terminal or beside it (ADR-018, CONN-8): the
system's RDP client, a VNC viewer, a browser, or a tool of your own. **Only you choose a
program.** A tool is one the app brings or one you write in your personal folder; a server's
file, and a `_folder.toml`, only name tools.

```toml
# ssh/tools.toml, in your personal folder only
schema_version = 1

[[tool]]
name = "winbox"                       # lower-case letters, digits, - and _
program = "C:/Tools/winbox.exe"       # a path, or a name found on the PATH
args = ["{host}:{port}", "--title", "{name}"]
port = 8291                           # the server's port it reaches, unless the server says one
```

```toml
# in a server's file, or a _folder.toml
[[tools]]
name = "rdp"
port = 3389          # absent: the tool's own
open = true          # it opens when the server is opened, instead of a terminal

[[tools]]
name = "browser"
scheme = "https"     # http or https, for a tool whose arguments say {scheme}; http when absent
path = "/ui/login"   # for a tool whose arguments say {path}; "/" when absent
```

- **The app brings `rdp`, `vnc` and `browser`,** each starting what your system has for it:
  - Windows: `mstsc`, `vncviewer` and the default browser;
  - macOS: `open` with `rdp://`, `vnc://` and `http://` or `https://`;
  - Linux: `xfreerdp`, `vncviewer` and `xdg-open`.
  Their ports are 3389, 5900 and 80 (443 for the browser over `https`). The browser opens
  `{scheme}://{host}:{port}{path}`. A tool of yours with the same name replaces the app's.
- **Placeholders**, each inside the argument it is written in: `{name}`, `{host}`, `{port}`,
  `{user}`, `{tags}` (comma-separated), and for a web page `{scheme}` and `{path}`. There is
  none for a password or any secret: the program asks for it, or uses its own store.
- **A page's `path`** starts with `/` and holds only what a web address may: letters, digits and
  `-._~!$&'()*+,;=:@/?#%`, at most 2048 of them. A space or a quote is written encoded (`%20`).
- **The program runs from its list of arguments, never a shell line.** A server's host, name or
  tags stay inside their argument whatever they hold (a space, a quote, `;`). A value that would
  make an argument start with `-`, so the program would read an option, is refused, and so is a
  value with a control character.
- **Through the route:** when the server has a network profile, the app opens a forward on
  `127.0.0.1`, on a free port, through the route to the server's port, and gives the tool that
  address. The forward is listed with the others, and closes when the tool ends or you close it.
  A tool that hands the address to another program and returns at once (the browser, `open`)
  keeps its forward until you close it.
- **A server that opens in a tool needs no SSH on its target:** it has no `user`, and its
  terminal is never opened. At most one tool says `open = true`.
- **A name your machine does not have** (in neither your `tools.toml` nor the app's) is shown as
  not set up, with what to define, and a tool whose program is not on this computer says so;
  neither is hidden, and the server still opens otherwise.
- **In the window:** a server's tools are in its menu in the tree ("Open in Remote Desktop") and
  in the palette, once something is typed. A server with `open = true` shows its tool beside its
  name, and Enter or a double click opens it there instead of a terminal. A started tool is in
  the Forwards view, with the forward that carries it and Stop. The server editor's Tools section
  lists them (their port, a page's scheme and path, which one opens), and Settings → Tools writes
  your `ssh/tools.toml`, checked as the app reads it, its comments kept.
- `[[tools]]` is a list: a server's own replaces its folder's whole, and `tools = []` is none
  whatever a folder says. From a team folder a tool's name, port, scheme and path are fields of
  the review of its changes; a `tools.toml` in a repository is never read, and `spelaionssh check` refuses it.
- You start a tool (from the menu, the palette, or by opening the server): never an agent, the
  MCP server or a reconnect.

### Windows servers

SpelaionSSH reaches Windows servers by SSH, and has no WinRM session (ADR-026). **Turn on
OpenSSH Server** on each one:

- **Windows Server 2025** installs it and leaves it off: in Server Manager, Local Server, turn
  on "Remote SSH Access".
- **Windows Server 2019 and 2022** have it as an optional feature: add "OpenSSH Server" in
  Settings, Apps, Optional features (or `Add-WindowsCapability -Online -Name
  OpenSSH.Server~~~~0.0.1.0` in an administrator's PowerShell), then start the `sshd` service
  and set it to start automatically.

Where it cannot be turned on, the server opens in a tool of yours, through its route like any
other: Remote Desktop, or your own PowerShell running `Enter-PSSession`. The app brings no tool
that turns WinRM on, never runs PowerShell for a session, and an agent never starts a tool.

```toml
# ssh/tools.toml, in your personal folder
schema_version = 1

[[tool]]
name = "pssession"
program = "conhost.exe"
args = ["powershell.exe", "-NoExit", "-ExecutionPolicy", "RemoteSigned", "-File", "C:/Tools/enter-pssession.ps1", "{host}", "{port}"]
port = 5985
```

```powershell
# C:/Tools/enter-pssession.ps1, yours
param([string]$Computer, [int]$Port)
Enter-PSSession -ComputerName $Computer -Port $Port -Credential (Get-Credential)
```

```toml
# in the server's file, or its folder's _folder.toml
[[tools]]
name = "rdp"         # the app's: Remote Desktop
open = true

[[tools]]
name = "pssession"
```

- **`conhost.exe`** gives PowerShell a window of its own: the app starts a tool with no console
  to type into.
- **The host and the port reach the script as its arguments** (`-File`), never as PowerShell
  code, whatever the server's host holds. Written into `-Command`, they would be read as code.
- **Through a route,** `{host}` is `127.0.0.1` and `{port}` the forward's, so WinRM sees an
  address and not the server's name: Kerberos cannot be used. Use WinRM over HTTPS (port 5986,
  with `-UseSSL` and `-SessionOption (New-PSSessionOption -SkipCNCheck)` in the script), or add
  `127.0.0.1` to your computer's `WSMan:\localhost\Client\TrustedHosts`. Either is your choice,
  made on your computer and the server; the app changes neither.
- The password is asked by PowerShell (`Get-Credential`), never handed by the app.

### A tool that runs before connecting

A server can run one of your own tools to its end before its route connects (ADR-018,
SSH-129, SSH-180): bring a VPN up, fetch something. WinSSHTerm's custom launch tools do this.

```toml
# in a server's file, or a _folder.toml
before_connect = "vpn"     # one of your tools in ssh/tools.toml; "" for none
```

```toml
# ssh/tools.toml
[[tool]]
name = "vpn"
program = "C:/Tools/vpn-up.exe"
args = ["--to", "{host}"]
time_limit = 60            # seconds it may run before connecting; 60 when absent, at most 3600
```

- **Only a tool of yours**, from your `ssh/tools.toml`: never one the app brings (`rdp`,
  `vnc`, `browser`) and never a program. A name you have not defined stops the connection,
  saying what to define.
- **It is the first stage of connecting:** the tab says it is running. Its placeholders are the
  server's (`{host}` is the server's own host, never a forward), and no secret is handed to it.
- **It runs to its end within its `time_limit`.** If it ends with an error, runs out of time
  (it is stopped) or cannot start, the connection does not start. Its output is shown in the
  session's terminal, and never written to the session's log. Closing the session stops it. What it
  started is stopped or left running as [a network profile's program](#a-program-before-the-route)
  says, and like it, it has no terminal, and the route's passwords are read once it has ended well.
- **From a team folder:** the first time a team folder asks for a given tool of yours, you are
  asked. A yes is kept in `ssh/before-connect.toml` in your personal folder, by the folder and
  the tool, and that folder is not asked about that tool again; a no is not kept, so the next
  connection asks again. With nobody to ask (the command line), it is a no. The field itself is
  in the review of the folder's changes like any other.
- **Once per connection of the route,** for whatever you start that opens it: a session, the
  file explorer, a transfer, a forward, a connection test, or a tool started on the server (before
  its forward's route, or before its program when the server has no hops). A route already up,
  because a session or the explorer holds it, does not run it again; a session then never shows the
  stage. A test always opens its own. When it stops the explorer, a transfer, a forward, a test or a
  tool, its error says so, with the last of the tool's output.
- **Only for what you start.** An agent's call to such a server is refused, saying why, and the
  app's own work never opens such a route.

## Clusters

A file under `clusters/`, in your personal folder or in a team folder, is a Kubernetes entry
(CONT-11, ADR-015): one context, one namespace, and which of its pods it means. Its id is its
path there without `.toml`, as a server's.

```toml
schema_version = 1
name = "Payments"                 # the file's name when absent
description = "The payments API"
env = "prod"                      # an environment type, as a server's
context = "${user.kube_context}"  # the context of your kubeconfig; usually a variable
namespace = "payments"
server = "kubehost"               # optional: a server of this same folder whose kubectl
                                  # reaches the cluster (CONT-10); absent: your own kubectl

[selector]                        # optional: the pods with all these labels
app = "payments-api"

# or, instead of [selector]: one workload's pods
# [workload]
# kind = "deployment"             # deployment, statefulset, daemonset or job
# name = "payments-api"
```

- **Each person, their own context.** Kubeconfigs name contexts as each person set them up, so
  a team writes `${user.kube_context}` (or any variable) and each member gives theirs once.
  Every call names the context; the kubeconfig's current one is never used or changed.
- **No credentials, no programs.** The file has no field for a token, a password, a `kubectl`
  or a kubeconfig: the credentials stay in each person's kubeconfig, and the program and the
  kubeconfig are only `[kubernetes]` of your `ssh/settings.toml`. A cluster that names one is
  refused, saying so, and so is any field the file does not know.
- **Names are checked once variables are replaced**: a context that is empty, starts with `-`
  or holds a control character; a namespace that is not a DNS label; a label key or value, or a
  workload's name, that is not one. Nothing that fails reaches `kubectl`, which also receives
  each as one argument (ADR-022).
- **`server`** names a server of the same folder, by id: a team's cluster a server of that
  team folder, never one of yours. That server's own `kubectl` and kubeconfig are used, on its
  connection, under the server's own trust and review.
- **In a team folder** a cluster is trusted and reviewed like a server (ADR-014): nothing of it
  is used until the folder is trusted, and a pulled change (its namespace, its context, its
  labels, its server, its type) waits for your review, field by field
  (`clusters/payments.toml: namespace`). Its display name and description are not reviewed.
- At most one of `[selector]` and `[workload]`; with neither, the entry means every pod of the
  namespace.
- The app lists each entry in its folder's part of the tree and opens it in its Kubernetes view
  (SSH-199); its editor saves one in your personal folder or a team folder you may save in, as
  a server is saved: written as `[selector]` or `[workload]` inline tables, with the folder's
  comments kept, and recorded as reviewed on your machine.

## Variables

| Form | Value |
|---|---|
| `${user.<name>}` | The entry `<name>` of your `user.toml` |
| `${env:<NAME>}` | An environment variable of the app |
| `$$` | A `$` |

In any text value of a server, a folder file or a network profile that the connection uses:
`host`, `name`, `env`, `user`, `identity_file`, `tunnel`, `[terminal]`, `[session] command`,
`[session] start_directory`, `[session] login_commands` and the values of `[session] env`. Not in `password`: a secret reference is read as written, so a
variable never chooses what it names. `description` and `tags` are shown as written.

- A name is letters, digits, `_`, `-` and `.`. Anything else after `${`, or a `${` without its
  `}`, is an error in that field.
- Before anything else of a server is used, every `${user.…}` it needs is looked up, and the
  missing ones are asked for together; the app writes your answers in `user.toml`, changing
  only those lines. An empty value counts as missing.
- An `${env:…}` that is not set, or empty, is an error: it is not yours to answer here.
- A value is replaced once: a value that holds `${…}` is used as it is, never read again.

## Secret references

`password = { secret = "<reference>" }`, on a server, a hop or a proxy.

| Reference | Where the value is |
|---|---|
| `keychain` | Your system's keychain, in an entry of that one server or hop |
| `keychain:<name>` | Your system's keychain, in an entry every server that names it shares |
| `prompt` | Nowhere: asked every time |
| `env:<VAR>` | An environment variable of the app |
| `op://…` | 1Password, read with its command |
| `cmd:<command>` | A command's output: your team's secret manager |

The app reads the value when it connects, after whatever runs before connecting, and keeps it only
in memory. `op://` and `cmd:` run a program: only from your personal files, never from a team
folder's, trusted or not (a repository's file never chooses a program to run, nor does a profile
hop's `command`). One that has not ended after 30 seconds is stopped, with everything it started. A
command's output is never shown, nor the command itself when it fails: only how it ended and what it
said on its error output. Variables are not replaced in a reference: it is read as written.

Which keychain entry a reference reads, all in the keychain service `Spelaion`, shared with
SpelaionDB:

- `keychain` is the entry of that one server: `ssh~/<id>/password` for a personal server,
  `ssh-repo:<folder>//<id>/password` for a team folder's. A network profile's hop or proxy uses
  SpelaionDB's own names (`~/tunnel/<profile>/<n>/password`, `~/tunnel/<profile>/proxy/password`,
  or `repo:<folder>//tunnel/…` in a team folder), so a bastion's password is typed once for both
  products.
- `keychain:<name>` in **your personal files** is the entry `<name>`, exactly the one
  SpelaionDB reads: one name is one secret in both products.
- `keychain:<name>` in **a team folder's files** is the entry `repo:<folder>//<name>`, the one
  SpelaionDB reads for that folder. A repository's files cannot choose the folder's path, so two
  repositories never share an entry, and one cannot read another's password by naming it
  (ADR-008).
- `<folder>` is the folder's full path, on Windows in its long form (`\\?\C:\work\payments`), as
  SpelaionDB writes it. The `//` after it is where the folder ends, so a folder inside another
  never reaches the other's entries (ADR-042).
- A name that starts the way another kind of entry does (`~/`, `repo:`, `key:`, `ssh~/`,
  `ssh-repo:`) is refused in every file: no file can name an entry that is not its own, such as
  another repository's, a personal server's or a key's remembered passphrase.

A team folder's entries had one `/` after the folder before, and on Windows the short path. One
saved under such a name is moved to its new name the first time it is used, and only when no
other folder can have written it. On Linux and macOS, team folders inside one another may leave
that in doubt: the old entry is then left alone, and the password is asked once more. For this
check SpelaionSSH reads the folders' paths in SpelaionDB's `trusted-workspaces.toml`; it never
writes that file, and trusts nothing because of it. Neither SpelaionDB before 0.22 nor an earlier
SpelaionSSH finds an entry that moved: they ask for it.

## What a server inherits

The nearest value wins: the server's own, then each `_folder.toml` going up to `servers/`.

- A single value replaces: `user`, `port`, `env`, `tunnel`, `password`, `knock_pause_ms`,
  `legacy_algorithms`.
- A list replaces whole: `auth`, `tags`, `knock`, `tools`.
- `before_connect` replaces too, and `""` is none, whatever a folder says.
- A table merges field by field: `[terminal]`, `[session]` (`log` among them), `[files]`;
  `env` inside `[session]` merges variable by variable.
- `host`, `name` and `description` are never inherited. A folder's own `name` and
  `description` are for the folder in the tree, and a folder file has no `host`.
- `certificate` is each server's own, and a folder file has none: the OpenSSH certificate of
  the server's key, as WinSSHTerm's "Certificate" field (`certificate = "~/certs/web-cert.pub"`).
  Without it, `<key>-cert.pub` beside `identity_file` is offered when it is there, as OpenSSH
  does. A certificate named here that cannot be read, or that is another key's, is an error
  that names the file. SSH only; a hop of a network profile (SpelaionDB's file) has only the
  one beside its key.
- `tunnel = ""` means no profile, whatever a folder above says.
- A folder's SSH-only defaults (`user`, `auth`, `identity_file`, `password`, `[session]`,
  `[files]`) do not reach a Telnet server. Written in a Telnet server's own file, they are an
  error, and so is `certificate`.
- A folder file that does not load holds back every server below it until it does: its
  defaults are never skipped.

The app shows, for each field of a server, the file its value came from.

## Checking a team folder

`spelaionssh check` reads a team folder and nothing else: not your personal folder, not your
keychain. It fails on a file that does not load (an unknown field among them, so a server
cannot turn agent access on), a server whose profile does not exist in the team folder or
cannot be used (`[ssm]`, `[kubernetes]`), a malformed variable, an invalid secret reference, a
password written in a file or inside a `cmd:`, a private key anywhere in the folder (or named
by an `identity_file` inside the repository), and an `agents.toml` or a `tools.toml` in it (a
server that tries to name a program fails as an unknown field), and a cluster that names a
`kubectl`, a kubeconfig or anything else it does not know, a context or a namespace `kubectl`
would not take, a label or a workload that is not one, a type no file defines, or a server
that is not in the folder. It warns about a
`known_hosts` line SSH would not read, a guarded server with agent forwarding, and
`legacy_algorithms` turned on; `--strict` makes warnings fail too. Run it in the repository's CI and before a commit:

```bash
spelaionssh check            # the repository in the current directory
spelaionssh check --strict path/to/repository
```

Each problem is printed as `<file>:<line>:<column>: error: <message>`. It exits with 0 when
the folder passes, 1 when it does not, and 2 when there was nothing to check.
