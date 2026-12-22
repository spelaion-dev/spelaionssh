# ADR-039: One switch makes every agent read-only, another asks before every write, and the person sets the wait

- **Status:** Accepted
- **Date:** 2026-12-22
- **Accepted by the owner:** 2026-12-22, in chat ("Accept all five", for ADR-038 to ADR-042: the
  six answers below, as recommended)
- **Amends:** ADR-011 (what gives an agent access) and ADR-034 (which calls are asked about, how
  long they wait and how the person is told). MCP-4 and MCP-8 of `docs/product-spec.md` change.
  The exact texts are under "What changes in other documents"; all but the lines of the two
  ADRs come with the implementation (SSH-318, and SSH-320 for the check after an approval).

## Context
Agent access is given server by server, with a box per capability. Three things are missing:
- **A way to stop agents changing anything, everywhere, now.** Today the person opens each
  server and unticks its boxes, and has to remember what was ticked to put it back.
- **A way to be asked about every change.** "Ask me before each call" is a box on each server,
  and inside containers and pods nothing asks at all.
- **Time, and a notice.** A call waits two minutes, always. If the app is not in front, only its
  taskbar button flashes; someone in another program misses the call.

What the code does today:
- `ssh/agents.toml`, in the person's own folder, holds the access
  (`crates/spelaionssh-config/src/agents.rs`): `run_commands`, `read_files`, `write_files`,
  `interactive_shells` and `approve_in_app` per server, the first three for its containers or
  for a cluster, and one switch for all, `propose_connections`. It is read again at every call.
  A file that does not load gives agents nothing.
- Approval (`crates/spelaionssh-core/src/approval/`) covers `run_command`, `write_file` and
  `send_input` on a server with `approve_in_app`. `ApprovalLimits` fixes 120 seconds. One call
  per server waits at a time.
- Calls inside containers and pods (`crates/spelaionssh-core/src/agents_inside.rs`) are never
  asked about, and an approval request can name only a server.
- **Access is not checked again after the person approves.** `agent_call_approved`
  (`crates/spelaionssh-core/src/agents.rs`) and `agent_send_input`
  (`crates/spelaionssh-core/src/agent_shells.rs`) check it before asking, and then run what was
  approved. Someone who takes the access away while a card waits, and then approves the card,
  still runs the call. A read-only switch would have the same hole.
- The app drops a request that has been open for 5 minutes (`LONGEST_OPEN` in
  `approval/app.rs`), which matters if the wait can be longer.
- The app asks for attention only when its windows are not in front
  (`apps/desktop/src-tauri/src/approvals.rs`), and shows no system notification.

**How SpelaionDB does it.** Its ADR-033 has the switch "Every agent is read-only": off by
default, read on every call, refusing only writes, and a damaged value counts as on. Its
ADR-071 has "Ask me to approve every agent's write", with a wait of 10 seconds to 10 minutes
(2 minutes by default), a notification that is on by default, "Bring the window to the front"
that is off by default, at most five requests waiting, every check repeated after the click, and
a "Deny and make every agent read-only" button.

What holds whatever is decided: an agent can never change a mode or loosen anything, and neither
can a team folder: these switches are in the person's own file, no MCP tool writes them, and the
app reads nothing of the kind from a repository.

## The options
**The read-only mode**
- **A. Refuse everything that can change something:** commands, writes and shells. Reading
  files and lists goes on.
- **B. Refuse writes and let "harmless" commands run.** SpelaionDB can tell a `SELECT` from a
  `DELETE`, and its database enforces it. A shell has neither: `cat`, `find` and `git` can all
  write or run something else, by their arguments or by what the server has under those names. A
  list of safe commands would be a promise this app cannot keep.
- **C. Nothing global:** the person unticks each server.

**Which calls are asked about**
- **D. A switch that asks about every write,** on servers, containers and pods.
- **E. Only the box on each server,** as today.

**Telling the person**
- **F. A system notification.** It costs a new dependency, Tauri's notification plugin.
- **G. Bringing the window to the front.** The person may be typing somewhere else at that
  moment, and what they type would land in a terminal here and be sent to a server.
- **H. Flashing the taskbar button only,** as today.

## Recommendation: A, D and F

### 1. "Every agent is read-only"
A switch at the top of the Security page, off by default. While it is on, on every server,
container and pod:

| What an agent asks | Under read-only |
|---|---|
| Run a command, on a server, in a container or in a pod | **Refused**, whatever the command is, `ls` included |
| Write a file, on a server, in a container or in a pod | **Refused** |
| Open a shell of its own, or type into one | **Refused** |
| Read the screen of a shell that was already open | **Refused**, and that shell is closed |
| Read a file, or list a folder | As the person gave it |
| List the servers, containers, clusters and pods | As the person gave it |
| Propose new connections | As its own switch says: a proposal changes nothing until the person accepts it |

- **It takes away, and never gives.** What was not ticked stays refused. The boxes keep their
  ticks, and count again when it is turned off.
- **At once, for clients already running,** from their next call. A command that is already
  running is not stopped. A call waiting for approval is refused, even if the person then
  approves it.
- **The agent is told.** `list_connections` and each refusal say that the person made every
  agent read-only, so it stops trying.
- **Turning it off is asked once,** saying what comes back, and twice when a guarded server
  (production) would let agents write again, as giving that access does today.
- It is `read_only = true` in the person's `ssh/agents.toml`.

### 2. "Ask me before every agent's write"
A second switch, off by default. While it is on, every command, every written file and every
input to an agent's shell waits for the person's yes, on every server **and inside containers
and pods**.
- It adds to each server's own box and never removes it. Reading is not asked about.
- Read-only wins: a call that read-only refuses is refused without asking.
- The card names the container, the pod or the cluster as well as the server.
- One call per server waits at a time, as now, and at most five in all. Beyond that a call is
  refused, saying why.
- There is no "approve everything for the next ten minutes": that is a switch nobody remembers
  to turn off.
- Turning it off is asked twice when a guarded server would stop being asked about, as its own
  box does.
- It is `approve_every_write = true`.

ADR-034 rejected approval on every server **as the default**, because it teaches people to
approve without reading. That stays: this is off until the person turns it on, and each card
still needs its own click.

### 3. After the yes, everything is checked again
Before an approved call runs, access, read-only, the trust of its folder and where the
connection leads are read again. If something is not as it was when the card was shown, the call
is refused and the agent is told to ask again. This closes the hole above. It holds for the
approvals of today too, so it is an item of its own (SSH-320), built before the rest.

### 4. The wait
- **"Wait for an answer": from 10 seconds to 10 minutes, 2 minutes by default,** the same for
  every server. SpelaionDB's range.
- The card shows the time left, instead of the fixed "within 2 minutes".
- Some clients give up sooner. Codex waits 5 minutes for a tool unless it is told otherwise,
  and Claude Code much longer (their documentation and source, read on 2026-12-22). When the
  client gives up, the card closes and nothing runs, as today. The setting says so.
- The app's own 5-minute limit on an open request goes above 10 minutes.
- It is `approval_wait_seconds = 120`. A value out of the range makes the file not load, and
  agents get nothing.

### 5. The notice
- **A system notification when a call waits and no window of the app is in front.** It names the
  server and the client: "Claude Code asks to run a command on web-1." **Never** the command, the
  path or the text to type: notifications are shown on locked screens and shared ones.
- It is on by default, with its own switch, `approval_notice`. The taskbar button flashes as
  today.
- The notification has no buttons. The person approves in the app, where they see the whole call.
- **The app never brings its window to the front by itself.** ADR-034 says a request never takes
  the keyboard.

### 6. "Refuse and make every agent read-only"
A third button on each card. It is what the person needs when a call looks wrong: one click
refuses this one and stops the rest. It only tightens, so it asks nothing.

### Where it differs from SpelaionDB, and why
| | SpelaionDB | Here | Why |
|---|---|---|---|
| Read-only | refuses the statements that write | refuses every command | a command line cannot be told harmless |
| Where it is kept | its local store | `ssh/agents.toml` | access is already there, read again at every call, and one file says it all |
| "Bring the window to the front" | offered, off by default | not offered | keys typed for another program would go to a server |
| A read-only limit on each connection | yes | no | there a repository's file can allow writes; here only the person gives access, and unticks it |
| `mcp --read-only` for one client | yes | not now | the switch covers the need; it can come later without changing anything here |

## What changes in other documents
With this acceptance: ADR-011, ADR-034 and their rows in the index say that this ADR amends
them.

With the implementation:
- **`docs/product-spec.md`**, MCP-4: the approval of a call "on a server where the person turned
  approval on, or on every write when they ask for it". MCP-8 adds the two switches: turning one
  off is confirmed again when a guarded connection is affected.
- **`docs/mcp-security.md`**: what read-only refuses and what a notification says, each with
  its test. That access is checked again after an approval comes with SSH-320.
- **`docs/contracts.md`** and **`docs/agent-map/mcp-and-cli.md`**: the four fields of
  `agents.toml`, and the container, pod or cluster in an approval request.
- **The guide**: the table above, the wait and the notice.

## Alternatives considered
- **Turning agents off altogether** with one switch. Read-only leaves reading, which is what
  most people keep an agent for. Removing the server from the client does the rest.
- **A different wait for each server.** One more thing to set in each place, for no case anyone
  has met.
- **Approving from the notification.** A click on a truncated line is not reading the call.
- **Asking about reads too.** Dozens of cards for one task; people stop reading them.

## Consequences
- One switch stops every change by an agent, and turning it off brings back exactly what there
  was.
- With read-only on, an agent cannot run even `systemctl status`. Someone who wants that keeps
  commands on, and asks to approve them.
- Asking about every write makes an agent slow on purpose. It is for the days when that is
  wanted.
- An older SpelaionSSH does not know the new fields, so it does not load the file and gives
  agents nothing until it is updated: the safe side, as ADR-035 accepted.
- The app gains the `notify-rust` crate, used directly, and the approval request between
  `spelaionssh mcp` and the app gains fields. A client started before an update has to be
  started again for its calls to be approved. (Corrected on 2026-12-22 by the owner's decision:
  it said Tauri's notification plugin, which would need exceptions in `deny.toml` for three
  packages unmaintained on Linux, RUSTSEC-2026-0370, -0371 and -0372.)

## Revisit if
Servers offer a way to run a command that cannot write and that can be checked from outside; the
clients settle on a way to say how long they wait; or people ask for a read-only client beside
one that writes, which is what `mcp --read-only` would give.

## What the owner decides
Decided on 2026-12-22: all six, as recommended.

1. Add "Every agent is read-only", which refuses **every** command, every written file and every
   agent shell, and leaves reading as it is? **Yes** (recommended) / no.
2. Add "Ask me before every agent's write", off by default, for servers, containers and pods?
   **Yes** (recommended) / only servers / no.
3. Let the person choose how long a call waits, from 10 seconds to 10 minutes, with 2 minutes to
   start with? **Yes** (recommended) / leave it fixed at 2 minutes.
4. Show a system notification when a call waits and the app is not in front, on by default and
   never showing the command? **Yes** (recommended) / yes, but off by default / no.
5. Leave out SpelaionDB's "Bring the window to the front", because what is being typed elsewhere
   could end up on a server? **Yes, leave it out** (recommended) / offer it, off by default.
6. Add the button "Refuse and make every agent read-only" to each card? **Yes** (recommended) /
   no.

## Items that follow
- SSH-320, the check after an approval (point 3), for the approvals there are today. It does not
  wait for the rest.
- SSH-318, everything else, as decided ("Needs: SSH-303, SSH-320").
