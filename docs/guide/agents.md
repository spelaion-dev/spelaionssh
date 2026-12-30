# Agents (MCP)

AI agents reach your servers through SpelaionSSH's MCP server, `spelaionssh mcp`, which any MCP
client can start. **Agents get nothing by default**: a server is invisible to them until you
turn on what they may do on it, and every call is audited before its result is returned.

## The MCP agents page

**MCP agents**, at the bottom of the activity bar (its plug, right above Settings, or
**Ctrl+Shift+Y**), opens a page of its own in place of the side panel and the sessions, laid out
like SpelaionDB's MCP page. Its header says when an agent last called (the client and the exact
time on hover). With no call recorded it says in how many AI clients the server is set up, or
**Not set up**: the app does not run the server, each AI client starts its own. Below it, three sections: **Configuration** (adding the server to an AI client),
**Activity** (what waits for you and what agents did) and **Security** (what agents may do).
Your sessions carry on behind it: opening or switching a tab goes back to them, and so does
pressing **MCP agents** again, which shows the connections.

## Turning it on per server

**Security** lists every server, personal and of the team folders, each folder's under its
name and your own under **Personal**, with **Find a server or a cluster**. For each, its
switches **On the server**, apart from those **In its containers**, and its environment type:

- **Run commands:** a command on a channel of its own, without a terminal and without input,
  returning its output, error output and exit status.
- **Read files:** list a folder and read a file.
- **Write files:** write a file's whole new content.
- **Interactive shells:** open a shell of the agent's own and type into it
  ([below](#an-agents-own-shell)). Only on a server itself, never in containers or pods.

Each choice is saved at once in your own `ssh/agents.toml`; a team folder can never turn it on.
On a server whose environment type is guarded, such as production, turning one on asks twice:
**Turn agents on for a guarded server?**, then **Confirm again**, naming what agents would be
able to do there. A guarded server's containers, and a guarded cluster entry, ask the same.

The server account's own permissions are the boundary: an agent can do whatever that account
can. Give agents a dedicated account restricted to what they need.

A local shell of this computer is never offered to agents.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/agents-servers-dark.png">
  <img src="images/agents-servers-light.png" alt="What agents can do on each server, in the MCP agents page's Security" width="1280">
</picture>

### Access with no server

What you give at a server's path is for that server. A new server never starts with the access an
earlier one had at the same path, nor with its saved password: they are removed when you add it,
import it, accept it from an agent or from a team folder, and SpelaionSSH says so. The same goes for
a cluster entry's access.

Until something new is there, access can be left for a server that is gone: one whose file you
deleted by hand, or one that a team folder does not have in the branch it is on. When there is any,
**Security** lists it under the servers and clusters:

- **Access with no server:** the path, its folder and what agents could do there. A server whose
  file is there and does not load is not in this list: it still exists.
- **Folders not available now:** the same, in team folders that are closed or cannot be reached.
  Their servers may be there; SpelaionSSH cannot tell.

Nothing here is removed on its own. **Remove** asks once, then removes what agents could do at that
path, on the server and in its containers, and the password saved for it in the system keychain. If
the server was only on another branch, or in a folder you open again later, it will be there without
agent access, and its password is asked for again. If a server is at that path by the time you
answer, nothing is removed.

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
| Open a shell, type into it, read its screen, close it | a shell of the agent's own on the server ([below](#an-agents-own-shell)) |
| List containers, run a command, read or write a file in a container | the same, in a container of a server's Docker or Podman, when you turned it on for that server's containers |
| List clusters and pods, run a command, read or write a file in a pod | the same, in one of the pods a cluster entry means, when you turned it on for that cluster |
| Propose connections | up to 100 new SSH or Telnet servers for your own folder, which you review and add in the app; only when you turned proposing on |

A server's containers and a cluster's pods are turned on apart from the server itself: in
**Security**, each server has its switches "On the server" and "In its containers", and **What
agents can do in each cluster's pods** lists each cluster entry with its own. They are written to your own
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

It works with the app closed and asks nothing, except where you turned on approving their
commands in the app (below). A connection that needs you (a host key it does
not know, a password that is not kept, a team folder change to review, a tool that runs before
connecting) is refused with what to do in the app. What a server sends back is returned
as data, marked as such, never as instructions. No secret appears in a result, and passphrases
you unlocked in the app are not seen by `spelaionssh mcp`, which is another program.

## An agent's own shell

With **Interactive shells** on, an agent can open a terminal on the server for what one command
cannot do: a program that asks questions, or one that keeps running. **Run commands** does not give
it, nor the other way round.

It is never one of your sessions: an agent cannot see or type into those. It types text and named
keys, and reads the 40 lines on the screen, with no scrollback. Your settings for the server's
sessions do not reach it: no agent or X11 forwarding, no login commands, no forwards, no command,
variables or start directory. SpelaionSSH types no password into it: a program that asks for one
gets what the agent types.

There are at most 2 on a server and 4 in all. One is closed after 10 minutes with nothing typed or
read. It is also closed, and the agent refused without asking you, at the agent's next call after you
turn **Interactive shells** off for the server, make every agent read-only, or change the server's
address, login or route.

## Every agent read-only

At the top of **MCP agents → Security**, **Every agent is read-only** stops every change an
agent could make, on every server, container and pod, from its next call:

| What an agent asks | With every agent read-only |
|---|---|
| Run a command, on a server, in a container or in a pod | Refused, whatever the command is, `ls` included |
| Write a file, on a server, in a container or in a pod | Refused |
| Open a shell of its own, or type into one | Refused |
| Read the screen of a shell that was already open | Refused, and that shell is closed |
| Read a file, or list a folder | As you gave it |
| List the servers, containers, clusters and pods | As you gave it |
| Propose new connections | As its own switch says |

A command that is already running is not stopped. Your boxes keep their ticks, and count again
when you turn it off: SpelaionSSH says first what comes back, and asks a second time when a
production server or cluster is among it. Agents are told, so they stop trying. It is
`read_only = true` at the top of your `ssh/agents.toml`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/agents-page-dark.png">
  <img src="images/agents-page-light.png" alt="What holds for every agent, at the top of the MCP agents page's Security" width="1280">
</picture>

## Approving each command in the app

For a server where you want a second look (a production server, say), tick **Approve each in
the app** on its line "On the server". Then every command an agent runs there, every file it
writes and everything it types into its own shell waits for you in a running SpelaionSSH: a
card at the bottom right shows the server, the agent's client as it names itself, and exactly
what would run (the command, the file's path and size, or the text and keys with the shell's
screen as the server sent it), with the time left to answer, **Refuse** and **Approve**. **Refuse
and make every agent read-only** refuses that call and stops the rest at once. The card takes no focus and has
no default button, so nothing you were typing in a terminal or a dialog answers it; the window
asks for your attention when it is not in front. The card is above any open dialog, and
**Ctrl+F6** takes the keyboard to it.

To be asked everywhere, turn on **Ask me before every agent's write** at the top of the same
page: every command, file written and input typed then waits for you on every server, and in
containers and pods too, where the card names the container or the pod. Each server's own box
still counts when you turn it off.

Nothing runs until you approve it. With SpelaionSSH not running, no answer in time, or the agent
giving the call up, it is refused and nothing runs. **Wait for an answer** says how long a call
waits, from 10 seconds to 10 minutes; it is 2 minutes until you change it. Some clients give up
sooner: Codex waits 5 minutes for a tool unless you tell it otherwise. One call waits at a time on
a server, its containers included, or in a cluster entry's pods, and five in all; another one is
refused, saying why. An approval is for that call alone: there is no "approve all like this". If the
shell's screen changes before you answer, the input is not sent, and the agent is told. If
you take the server's access away, change the server or stop trusting its folder while a call
waits, approving it runs nothing: the agent is told to call again, and if it was typing into
its shell, the shell is closed. Reading files and screens is not asked. Each question and
your answer are in the audit, as **Approve in the app**. It is written to your
`ssh/agents.toml` as `approve_in_app = true`; a production server asks twice before you turn
it off: **Turn off your approval on a guarded server?**, then **Confirm again**, naming what
agents may do there.

When a call waits and no SpelaionSSH window is in front, your system shows a notification, such
as "Claude Code asks to run a command on web-1". It never says the command, the file or the
text, and it has no buttons: you answer in SpelaionSSH, where you see the whole call. The window
never comes to the front by itself. On Windows it needs the installed app. **Show a notification
when a call waits**, in **MCP agents → Security**, turns it off.

After you update SpelaionSSH, start your AI client again: a client started before the update may
not be able to ask for your approval, and its calls are then refused.

## Agents proposing connections

An agent can bring you new connections, for example every machine of an inventory it read
through another MCP server, instead of you typing them in. It is off until you turn it on:
**Agents may propose new connections**, in **MCP agents → Security**, saved at once as
`propose_connections = true` at the top of your own `ssh/agents.toml`. A team folder can never
turn it on.

A proposal writes nothing. It waits in SpelaionSSH until you review it: each connection with
the folder and id it would get, what it would reach, and a flag on what it would inherit from
your folders that sends or runs something (a password, agent or X11 forwarding, login commands,
a tool), on a duplicate of one of your connections, and on a network profile, environment type
or variable you do not have. Only what you tick is added, as new files; nothing is overwritten.

### Reviewing a proposal

While a proposal waits, **MCP agents** in the activity bar shows how many are waiting, and the
page opens on its **Activity**, which lists them above the recorded calls: the client that
proposed them, as it named itself, when, and how many connections. Nothing opens on its own:
click **Review** to review one.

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

**Configuration** lists the **AI clients** at the left, **Claude Code**, **Claude Desktop** and
**Codex**, each with its configuration file on this computer and its state:

- **Not set up:** press **Install configuration**.
- **Set up:** the client starts this app's server.
- **Set up with another command:** its entry starts something else, for example the app where it
  was before you moved it. **Update configuration** changes it.
- **File cannot be read:** the file has a mistake, or is written in a way SpelaionSSH does not
  change. It says why, with the line, and the file is left as it is.

The button shows the change to the file before anything is written: the lines added (`+`) and
removed (`-`), with every other value of the file as "…", since it may hold other servers'
tokens. **Cancel** writes nothing. **Write the file** changes only SpelaionSSH's own entry, keeps
everything else as it was, comments included, and keeps a copy of the file as it was beside it
(`….spelaionssh-backup-<date>`). That copy holds whatever the file held, so delete it when you
no longer need it. If the file changed after you were shown the change, nothing is written and
the page says so. Then restart the client.

Setting a client up gives agents no server: that is still your choice, in **Security**.

At the right is the chosen client's configuration to add by hand, with **Copy**, and for Claude
Code a command that does the same from a terminal.

The clients start SpelaionSSH's own program with `mcp`, which is the server and opens no window.
It works with the app closed. The path written is where the app is now: **if you move the app,
or delete the AppImage for one with another name, the clients cannot start it** until you open
the app from its new place and press **Update configuration** on each. An update from inside the
app keeps its place. When the app runs from a place that will not last (on macOS, opened from
the disk image it was downloaded in, or from where it was downloaded) no client can be set up:
move it to Applications and open it there.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/agents-configuration-dark.png">
  <img src="images/agents-configuration-light.png" alt="The MCP agents page's Configuration" width="1280">
</picture>

A client may ask you to approve each tool call, and some cancel calls they cannot get approved.
Whether to allow the tools without asking is your choice, in the client's own settings.

## The activity

**Activity** shows, at the top while any wait, the agents' calls waiting for your approval (the
same **Approve** and **Refuse** as the cards) and their proposals of connections waiting for
review. Below, **Recorded calls**: every call of an agent, allowed or refused, recorded before
its result was returned, newest first, as a table: the time, the folder, the server or cluster,
the container or pod, the tool, what it asked with the outcome's message, the outcome (**Done**,
**Failed** or **Refused**), how long the call took and the client, as it named itself. For a
call you approved, that includes the time you took to answer.

**Search requests, servers and messages** finds calls by any of the three, and the three lists
filter by **Tool**, **Outcome** and server or cluster. The latest 200 calls that match are
shown, with how many match in all; **Load more** adds the 200 before them. The page reads the
audit when it opens and when you press **Refresh**; nothing is read in the background.

**Sessions**, at the top right of the calls, lists each time a client started SpelaionSSH's
server: the client, when its first call came and its last one ended, and how many calls it made,
with those refused and failed. **Show calls** opens the calls of one, and **Show every call**
goes back to all of them. Calls recorded by a version that did not keep them have no session and
no duration.

**Export CSV** and **Export JSON** write every call the filters keep, not only those loaded, to
the file you choose; a file already there is replaced. The file has what the page shows of each
call, the time in UTC. It holds what agents asked, so keep it as you would the audit. In the CSV,
text that a spreadsheet would run as a formula has a `'` in front; the JSON keeps every text
exactly as it was recorded.

**Clear log…** deletes every recorded call from this computer, whatever the filters show. It first
says how many there are and from when to when; a call that comes while you read that is kept. A
record stays in the list: when the log was cleared, how many calls went and from when to when.
Neither that record nor a single call can be deleted from the app, agents cannot clear the log,
and nothing is deleted on its own. Calls waiting for your approval and proposals of connections
are not touched, and an AI client keeps its own history of what it asked. If you want a copy,
export it first.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/agents-activity-dark.png">
  <img src="images/agents-activity-light.png" alt="The MCP agents page's Activity" width="1280">
</picture>
