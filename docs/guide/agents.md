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

It works with the app closed and never asks anything. A connection that needs you (a host key
it does not know, a password that is not kept, a team folder change to review, a tool that runs
before connecting) is refused with what to do in the app. What a server sends back is returned
as data, marked as such, never as instructions. No secret appears in a result, and passphrases
you unlocked in the app are not seen by `spelaionssh mcp`, which is another program.

## Adding it to an MCP client

**Add to an MCP client**, in **Settings → MCP agents**, shows how to add SpelaionSSH's server to
the client that runs your agent: choose the **Client** (**Claude Code (command line)**,
**Claude Desktop (claude_desktop_config.json)** or **Codex (~/.codex/config.toml)**) and
**Copy** what it shows. If the `spelaionssh` program is not beside the app, the page says so:
install it where the client can find it, or write its full path.

A client may ask you to approve each tool call, and some cancel calls they cannot get approved.
Whether to allow the tools without asking is your choice, in the client's own settings.

## The audit

**Audit**, on the same page, shows every call of an agent, allowed or refused, recorded before
its result was returned: when, which client, its outcome (**Done**, **Failed** or **Refused**)
and what it did. Filter by **Server**, **Tool** and **Outcome**; **Refresh** reads it again. The
latest 200 calls that match are shown.
