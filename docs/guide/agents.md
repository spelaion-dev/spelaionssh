# Agents (MCP)

AI agents reach your servers through SpelaionSSH's MCP server, `spelaionssh mcp`, which any MCP
client can start. **Agents get nothing by default**: a server is invisible to them until you
turn on what they may do on it, and every call is audited before its result is returned.

## Turning it on per server

**Settings → MCP agents** lists every server, personal and of the team folders, with **Find a
server or a cluster**. For each, three switches on the server, and the same three apart for its
containers:

- **Run commands:** a command on a channel of its own, without a terminal and without input,
  returning its output, error output and exit status.
- **Read files:** list a folder and read a file.
- **Write files:** write a file's whole new content.

Each choice is saved at once in your own `ssh/agents.toml`; a team folder can never turn it on.
On a server whose environment type is guarded, such as production, turning one on asks twice:
**Turn agents on for a guarded server?**, then **Confirm again**, naming what agents would be
able to do there. A guarded server's containers, and a guarded cluster entry, ask the same.

The server account's own permissions are the boundary: an agent can do whatever that account
can. Give agents a dedicated account restricted to what they need.

A local shell of this computer is never offered to agents.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/agents-page-dark.png">
  <img src="images/agents-page-light.png" alt="The MCP agents page of Settings" width="1280">
</picture>

## What an agent can do

`spelaionssh mcp` serves these tools, each only on the servers and with the switches you turned
on:

| Tool | What it does |
| --- | --- |
| List connections | the servers agents may use, with what each allows |
| Run a command | runs a command through the server's route; its output and error output are cut at a size and a time limit |
| List a folder | each entry's name, kind, size and time |
| Read a file | a whole file, up to a size limit |
| Write a file | a whole file, up to a size limit, written under a temporary name and renamed over the file once complete |
| List containers, run a command, read or write a file in a container | the same, in a container of a server's Docker or Podman, when you turned it on for that server's containers |
| List clusters and pods, run a command, read or write a file in a pod | the same, in one of the pods a cluster entry means, when you turned it on for that cluster |
| Propose connections | up to 100 new SSH or Telnet servers for your own folder, which you review and add in the app; only when you turned proposing on |

A server's containers and a cluster's pods are turned on apart from the server itself: on the
agents page, each server has its switches "On the server" and "In its containers", and the
Clusters section lists each cluster entry with its own. They are written to your own
`ssh/agents.toml` like this:

```toml
[[access]]
server = "web-1"
containers = true      # web-1's containers, not web-1 itself
run_commands = true

[[access]]
cluster = "shop"       # the pods clusters/shop.toml means, and no others
read_files = true
```

A production cluster or server asks twice before agents get its containers or pods. Inside a
container or a pod, commands run in its own `sh`, so an image without one cannot be used.

It works with the app closed and asks nothing, except on the servers where you turned on
approving their commands in the app (below). A connection that needs you (a host key it does
not know, a password that is not kept, a team folder change to review, a tool that runs before
connecting) is refused with what to do in the app. What a server sends back is returned
as data, marked as such, never as instructions. No secret appears in a result, and passphrases
you unlocked in the app are not seen by `spelaionssh mcp`, which is another program.

## Approving each command in the app

For a server where you want a second look (a production server, say), tick **Approve each in
the app** on its line "On the server". Then every command an agent runs there, every file it
writes and everything it types into its own shell waits for you in a running SpelaionSSH: a
card at the bottom right shows the server, the agent's client as it names itself, and exactly
what would run (the command, the file's path and size, or the text and keys with the shell's
screen as the server sent it), with **Approve** and **Refuse**. The card takes no focus and has
no default button, so nothing you were typing in a terminal answers it; the window asks for
your attention when it is not in front.

Nothing runs until you approve it. With SpelaionSSH not running, no answer within 2 minutes,
or the agent giving the call up, it is refused and nothing runs. One call waits at a time on a
server, and an approval is for that call alone: there is no "approve all like this". If the
shell's screen changes before you answer, the input is not sent, and the agent is told. Reading
files and screens is not asked. Each question and your answer are in the audit, as **Approve in
the app**. It is written to your `ssh/agents.toml` as `approve_in_app = true`; a production
server asks twice before you turn it off.

## Agents proposing connections

An agent can bring you new connections, for example every machine of an inventory it read
through another MCP server, instead of you typing them in. It is off until you turn it on:
**Agents may propose new connections**, in **Settings → MCP agents**, saved at once as
`propose_connections = true` at the top of your own `ssh/agents.toml`. A team folder can never
turn it on.

A proposal writes nothing. It waits in SpelaionSSH until you review it: each connection with
the folder and id it would get, what it would reach, and a flag on what it would inherit from
your folders that sends or runs something (a password, agent or X11 forwarding, login commands,
a tool), on a duplicate of one of your connections, and on a network profile, environment type
or variable you do not have. Only what you tick is added, as new files; nothing is overwritten.

### Reviewing a proposal

While a proposal waits, **MCP agents** in the activity bar shows how many are waiting, and its
view lists them above the calls: the client that proposed them, as it named itself, when, and
how many connections. Nothing opens on its own: click one to review it.

The review is laid out like an import's preview. The connections are grouped by the folder they
would go in, each with its box, ticked unless the review flagged it. Each shows its name and id,
what it would reach (the user, host and port, and the way there through a network profile), its
environment type (click **Type** to sort by it) and its flags. The flags are summed at the top,
for example "Connections that would send the password keychain:directory: 12".

They go in a new folder of your own, `from-agents-<date>`. Rename it, or pick one of your
folders, under **Destination folder**: the review is worked out again for it, since what a
connection inherits depends on where it goes. **Add the ticked** writes the ones ticked and says
what was added and, for any that was not, why. **Refuse** drops the proposal and writes
nothing; **Cancel** leaves it waiting.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/agents-review-dark.png">
  <img src="images/agents-review-light.png" alt="The review of an agent's proposal of connections" width="1280">
</picture>

A connection added from a proposal has a small plug beside its name in the tree, and its editor
says "Added from an agent's proposal on …" with **Clear the mark**, which takes the mark away
once you have checked it. A connection moved to another folder keeps its mark.

An agent may propose only a name, description and tags, the host, port and protocol (SSH or
Telnet), the user, the authentication methods, a folder, an environment type, a network profile
by name and a key by a `${user.…}` variable. Never a password or another secret, a command, a
forward or a tool, and never agent access: an added connection is invisible to agents until you
turn access on for it, and you accept its host key the first time you open it. Each call, and
your answer, is in the activity.

## Adding it to an MCP client

**Add to an MCP client**, in **Settings → MCP agents**, shows how to add SpelaionSSH's server to
the client that runs your agent: choose the **Client** (**Claude Code (command line)**,
**Claude Desktop (claude_desktop_config.json)** or **Codex (~/.codex/config.toml)**) and
**Copy** what it shows. If the `spelaionssh` program is not beside the app, the page says so:
install it where the client can find it, or write its full path.

A client may ask you to approve each tool call, and some cancel calls they cannot get approved.
Whether to allow the tools without asking is your choice, in the client's own settings.

## The activity

**MCP agents**, in the activity bar (its plug, right above Settings, or **Ctrl+Shift+Y**),
shows in the side panel every call of an agent, allowed or refused, recorded before its result
was returned. **Settings → MCP agents** leads there with **Show the activity**.

Under the header, one line says how many servers and clusters agents may use and when the last
call was, or **No calls yet**. Below it, the calls, newest first: the tool, the server or cluster
(and the container or pod), the outcome (**Done**, **Failed** or **Refused**) and how long ago;
the exact time shows on hover. Click a call to see what it asked, which client made it and the
outcome's message.

**Search requests, servers and messages** finds calls by any of the three, and the three lists
filter by **Tool**, **Outcome** and server or cluster. The latest 200 calls that match are
shown; **Load more** adds the 200 before them. The view reads the audit when it opens and when
you press **Refresh**; nothing is read in the background.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/agents-activity-dark.png">
  <img src="images/agents-activity-light.png" alt="The MCP agents view of the side panel" width="1280">
</picture>

The header's **MCP agents settings** opens **Settings → MCP agents**, where what agents may do
is turned on.
