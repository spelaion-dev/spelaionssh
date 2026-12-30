# Tools

A server can open in another program, instead of a terminal or beside it: the system's Remote
Desktop client, a VNC viewer, the browser, or a tool of your own. The app speaks no RDP or VNC
itself.

**Only you choose a program.** A tool is one the app brings or one you define in your personal
folder; a server's file, a team folder's included, only names tools and never defines one. No
password is ever handed to a tool: the program asks for it, or uses its own store.

## The tools there are

The app brings three, each starting what your system has for it:

| Tool | Windows | macOS | Linux | Port |
| --- | --- | --- | --- | --- |
| **Remote Desktop** (`rdp`) | `mstsc` | `open rdp://…` | `xfreerdp` | 3389 |
| **VNC** (`vnc`) | `vncviewer` | `open vnc://…` | `vncviewer` | 5900 |
| **Browser** (`browser`) | the default browser | `open http://…` or `https://…` | `xdg-open` | 80, or 443 over https |

**Settings → Tools** lists **Every tool**, the app's and yours, and says whether its program is
on this computer. Under **Your tools**, **Add a tool** defines one: a **Name** (lower-case letters,
digits, `-` and `_`), a **Program** (a path, or a name found on the `PATH`), its **Arguments**,
one per line, the server's **Port** it reaches unless the server says one, and a **Time limit
(s)** for a tool that runs before connecting. Each argument is
passed to the program as it is, never through a shell, and may hold `{name}`, `{host}`, `{port}`,
`{user}`, `{tags}`, `{scheme}` and `{path}`. **Save tools** writes your `ssh/tools.toml`. A tool of
yours with the name of one of the app's replaces it.

## A server's tools

A server's **Tools** tab names the tools it opens in: **Add tool**, then the **Tool**, its
**Port** (empty, the tool's own), and for the browser a **Scheme** (`http` or `https`) and a
**Path** that starts with `/`. **When the server is opened** chooses **A terminal** or one of its
tools; a server that opens in a tool needs no SSH on its target, and the tree says "Opens in …
instead of a terminal" beside it. A folder's tools reach the servers below it, unless a server
lists its own.

To open a server in a tool:

- **Open in …** in its menu in the tree, such as **Open in Remote Desktop**;
- the palette, once something is typed: "Open web-1 in Remote Desktop";
- or, for a server set to open in a tool, Enter or a double click in the tree.

When the server has a network profile, the app first opens a forward on `127.0.0.1`, on a free
port, through the route to the server's port, and gives the tool that address. A started tool is
listed in **Forwards**, with its state (**Starting…**, **Running**, **Running, through
127.0.0.1:…**, **Ended**, **Failed:**) and the forward that carries it, and **Stop**. The forward
closes when the tool ends, or when you stop it; for a tool that hands the address to another
program and returns at once, such as the browser, the forward stays until you stop it.

A tool your machine does not have is shown as not set up, saying what to define in **Settings →
Tools**, and one whose program is not on this computer says so; the server still opens
otherwise. Only you start a tool: never an agent, the MCP server or a reconnect.

## A tool that runs before connecting

A server's file, or a folder's, can name one of your own tools to run to its end before its
session connects, such as one that brings a VPN up:

```toml
before_connect = "vpn"     # one of your tools; "" for none
```

The tab says it is running, its output is shown in the session's terminal, and it must end
within its time limit (60 seconds when not set). If it fails, runs out of time or cannot start,
the session does not connect, and says why. It must be a tool you defined: never one the app
brings. As with [a network profile's program](routes.md), what it leaves running when it ends well
goes on, the route's passwords are read after it, and on Linux and macOS it has no terminal to ask
in.

The first time a team folder asks to run a given tool of yours, the app asks (**Run … before
connecting?**), naming the program it starts. **Allow and run** keeps your answer for that folder
and that tool; cancelling is not kept, so the next connection asks again. **Test connection** runs the
tool too, as its first step, and asks the same. An agent's call to such a server is refused. The editor has no field for it yet; see
[`../configuration.md`](../configuration.md#a-tool-that-runs-before-connecting).
