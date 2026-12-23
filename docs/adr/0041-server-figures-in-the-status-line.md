# ADR-041: A server's CPU, memory and disk in the status line, read over SFTP with no command

- **Status:** Accepted
- **Date:** 2026-12-22
- **Accepted by the owner:** 2026-12-22, through the coordinator ("Accept all five", for
  ADR-038 to ADR-042: the five answers below, as recommended)
- **Builds on:** ADR-010 (SFTP on a channel of the session's connection), ADR-017 (what is the
  person's own lives under `ssh/`), ADR-021 (every channel counts against the server's limit;
  what the app does on its own never asks), ADR-022 (commands on a server)
- **Extends:** ADR-021 (a session the app holds for itself is given back before the person is
  asked anything)

## Context
A person working on a server wants to see whether it is busy, short of memory or out of disk
without typing `top` or `df`. MobaXterm shows it in a bar under the terminal. The owner asked
to note the idea on 2026-12-21.

It is a decision and not only a feature, because **the app would do something on a server that
the person did not ask for at that moment, again and again**. Everything the app does on a
server today starts with the person: a terminal, the explorer, a list of containers.

MobaXterm's version shows what goes wrong. It polls each server, it is off by default, and at
least one computing centre (NHR@KIT) tells its users to leave it off on its login nodes,
because every user's polling loads a machine they all share
([its guide](https://docs.nhr.kit.edu/services/mobaxterm/), read on 2026-12-22).

### What the code does today
- Each pane has a status line under its terminal: the server's environment type and name, the
  session's state and the key exchange's padlock (`apps/desktop/src/App.tsx:2303`). It says
  nothing of the server's load.
- The explorer already opens an SFTP channel on the session's connection when the person
  shows the files, with `russh-sftp` (`crates/spelaionssh-core/src/files.rs`). That library
  can also ask a file system's size (`statvfs@openssh.com`); nothing uses it yet.
- What the app does on its own is told apart (`Asker::App`,
  `crates/spelaionssh-core/src/routes.rs:43`): it never asks the person for a second
  connection. The open sessions of a connection are counted
  (`crates/spelaion-transport/src/connection.rs:236`).

### What the experiment found
`spikes/server-figures/`, on 2026-12-22, against OpenSSH 10.0 on Linux in a container:
- **No command is needed.** Over SFTP an ordinary login reads `/proc/stat` (CPU) and
  `/proc/meminfo` (memory), and asks the size of `/` (disk), whatever its login shell.
- **The two files can stay open.** Read again from the start, they give new figures.
- **A command per reading is worse where it matters.** Some servers answer every request with
  one fixed command (`ForceCommand`, or `command=` in `authorized_keys`): a menu, a backup.
  Five requests ran that command five times; one SFTP channel ran it once, as opening the
  explorer does.
- **Logs.** At sshd's default level neither way writes a line. At `VERBOSE`, 30 readings wrote
  2 lines over one held SFTP channel and 60 with a command each. Where `sftp-server` logs
  every operation, 10 readings wrote 7 lines with the files held open and 52 without.
- **Cost.** One small process on the server while it is shown, 1 to 2 ms of its CPU a
  reading, and about 4 KB received: at one reading every 5 seconds, under 0.1 % of one CPU and
  about 3 MB an hour.

## The options

| | What it costs |
|---|---|
| **A. Do not do it.** The person runs `top` or `df`. | Nothing. The figures are never at hand. |
| **B. A command every few seconds** (`cat /proc/stat`, `df`). | A shell started on the server at each reading, a pair of log lines each at `VERBOSE`, a record each where `auditd` records commands, and a forced command run again and again. Works without SFTP. |
| **C. One script left running** that prints the figures. | One start, but it is a script: ADR-022's probe first, refused where the login shell is `fish` or `tcsh`. A program of ours stays on the server. Works without SFTP, and could be written for other systems. |
| **D. Two files and the disk's size over one SFTP channel.** | One of the server's sessions while it is shown. Only Linux, and only where SFTP works. |

A program installed on the server is not an option: ADR-010 and ADR-015 rule it out.

## Decision
**D, off by default, turned on by each person for a server or a folder of the tree.** The app
never runs a command on a server by itself, so the question of what may be run does not come
up: ADR-022 stays as it is, and what the feature does is what the explorer already does.

### What is read
- `/proc/stat`: its first line, for the share of CPU in use between two readings. The first
  figure appears after a second reading, one second later.
- `/proc/meminfo`: `MemTotal` and `MemAvailable`.
- The size and free space of `/`, with `statvfs@openssh.com`, once a minute. Other disks are
  not read in the first version.
- The paths are constants in the code. Nothing of the person's, of a file's or of the server's
  goes into a request.
- **The answer is not trusted.** At most 4 KB of each file is read, the numbers are taken from
  it as numbers, and anything else counts as "not available": no text of the server's reaches
  the window.

### On which servers
Linux with SFTP on the terminal's own connection. In a container or a virtual machine whose
`/proc` shows the host, the figures are the host's, and the text shown when pointed at says
"as the server reports them".

Not on macOS, BSD, Windows or network devices, which have no `/proc`; not where a file forces
SCP or SFTP is refused; not for Telnet, a local shell, or a session in a container or a pod,
where the host's figures would mislead.

### When, and over which connection
- **Every 5 seconds, only while a pane of that server is visible** in a window that is not
  minimised. Two panes of one connection share one reading.
- **It pauses after 10 minutes in which nothing was typed or printed** in that connection's
  visible panes, and goes on with the next key or output. sshd can close a connection when
  none of its channels carries anything (`ChannelTimeout global=…`), and constant readings
  would defeat that rule. With the pause, a server that closes after 15 minutes closes after
  about 25. The shell's own limit (`TMOUT`) and a limit on the terminal's channel alone are not
  affected.
- **On the session's own connection**, as one more SFTP channel. It never opens a connection,
  so it never logs in or asks for anything, and it does not keep a connection open: when the
  last session closes, it closes too.
- The channel closes 30 seconds after the last pane is hidden, and at once when it pauses. A
  reading with no answer in 5 seconds closes it, and no second one is sent meanwhile.

### The server's limit of sessions (ADR-021)
- It holds one session (of OpenSSH's 10) while it is shown.
- It asks as the app, so a refusal asks the person nothing and shows no figures. It tries
  again when the pane is next shown, not on a timer.
- **It gives its session back first.** When something the person started, or a waiting
  transfer, is refused for lack of a session, the core closes the figures' channel and tries
  again before ADR-021's question. The person is never asked for a second connection because
  of the figures.
- On a server that allows one session there are no figures: the terminal has it.

### Who turns it on
- **The person, for a server or a folder of the tree**, their own or a team's, from its menu.
  The nearest choice wins, so one server of a folder can be left out. Production is not asked
  about apart: nothing is changed or run there.
- It is kept in a file of the person's own, `ssh/server-figures.toml`, and follows a server
  that moves, as its agent access does.
- **A team folder cannot turn it on.** One line in a repository would set every member's app to
  polling every server of the team, which is what the computing centre above asks people not
  to do. A server's file and `_folder.toml` get no field for it.

### What is shown
- In the status line, before the state: `CPU 12 % · Memory 5.1 of 15.5 GB · Disk 62 %`. In a
  narrow pane the figures are what goes first.
- **Where the server cannot say:** "No CPU, memory or disk data", muted, and pointed at, why: no
  SFTP, no `/proc`, no free session. If only one of the three is missing, the others are shown.
- While paused, the last figures muted, with their time when pointed at.
- The status line is announced by screen readers when it changes. The figures sit outside that
  announcement, or they would be read aloud every 5 seconds.

### What is kept, and agents
**Nothing is stored**: no history, no graph, nothing in the local store, the session log, the
connection log or the audit. The last figures live in memory while they are shown.
**Agents get nothing**: no MCP tool returns them, and turning them on changes nothing an agent
may do.

## What would be built
- **Core:** a reader per connection, with one state type (starting, reading, paused, not
  available and why), told by the window which sessions are visible. The rule that gives the
  session back, at the one place where a session is asked for.
- **Configuration:** `ssh/server-figures.toml`, its inheritance, and following a move.
- **App:** the menu entry on servers and folders, and the status line, in English and Spanish.
- **Tests, against `testing/docker`:**
  - the figures on the target, and none, with the reason, on the one without SFTP;
  - on the one-session port, a terminal and no question;
  - on a full connection, one more terminal opens with no question and the figures go;
  - no request while hidden or paused;
  - a hostile server that answers with escape sequences, endless data or nothing;
  - a team folder's file that names the setting is refused, as any unknown field is.
- **Documents:** `docs/configuration.md` and the agent map. `docs/product-spec.md` gains, with
  this ADR:
  *"**TERM-13** When the person turns it on for a server or a folder, off by default, the
  status line of a Linux server's session shows its CPU, memory and disk in use. They are read
  over SFTP with no command run, only while the pane is visible, and never stored or given to
  agents."*

## Consequences
- With it on, a server sees one more SFTP session per person for as long as a pane of it is
  visible, and its administrator may see that in the logs.
- The figures are missing on servers without SFTP, which are often the smallest ones.
- The explorer, transfers and terminals never lose a session to it.

## Revisit if
- People want the figures on servers without SFTP or on other systems: option C, with its
  probe, would be a new ADR.
- A team asks to turn it on, or to forbid it, for everybody from its folder.
- People ask for a history, other disks or alerts: that is monitoring, another product's job
  until decided otherwise.

## What the owner decides
Decided on 2026-12-22: all five, as recommended.

1. The app **may read** a server's CPU, memory and disk by itself, **off until the person turns
   it on** for a server or a folder.
2. It reads them **through the file channel (SFTP), with no command run** (A): Linux servers with
   SFTP only, and no script where there is no SFTP (not B).
3. A team's shared folder **cannot turn it on** for everybody: each person does.
4. **Every 5 seconds, only while the terminal is visible**, pausing after 10 minutes of no
   activity.
5. **Only shown:** nothing stored, and nothing given to agents.

## Items that follow
- SSH-321, the implementation, as decided.
