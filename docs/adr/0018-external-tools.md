# ADR-018: External tools: a server opens in another program, which only the person chooses

- **Status:** Accepted
- **Date:** 2026-12-02
- **Accepted by the owner:** 2026-12-02 (their direction: at least what WinSSHTerm does here,
  and more)
- **Builds on:** ADR-006 (routes), ADR-008 and ADR-014 (team folders), ADR-017 (the schema)

## Context
WinSSHTerm has "Launch Tools". A connection can open the system's RDP client, a VNC client or
a browser instead of a terminal, and a person can write their own: a PowerShell script that
runs before the session with the connection's values, its password included, as variables.
Two of its built-in tools, several jump servers and port knocking, are already part of
SpelaionSSH's routes (ROUTE-1, ROUTE-7).

What people do with the rest: open a Windows server by RDP, a console by VNC, an appliance's
web page, and run something of their own before connecting (bring a VPN up, fetch something).
A team's list of servers is rarely only SSH: leaving these out sends people back to a second
tool for half of their machines.

The risk is in two places: a program run with values that came from a shared file, and
secrets handed to a script.

## Decision
- **A tool is a named way to open a server in another program**: the program, its arguments
  as a list, with placeholders for the server's values (name, host, port, user, tags), and
  the port of the server it needs, if any.
- **Only the person chooses a program.** A tool is one the app brings or one the person
  wrote in their own personal folder (`ssh/tools.toml`). The app brings `rdp`, `vnc` and
  `browser`, each starting what the person's system has for it; where a system has nothing,
  the tool says what is missing. No file of a team folder can define a tool or name a
  program.
- **A server names tools, never programs.** A server's file, or its `_folder.toml`, lists
  the tools that apply to it by name, with their port. One of them can be what opens when the
  server is opened, instead of a terminal: such a server needs no SSH on the target. A name
  the person's machine does not have is shown as not set up, with what to define.
- **Through the route.** When the server is behind hops or a proxy, the app opens a forward
  on `127.0.0.1`, on a free port, to the server's port through its route, gives the tool that
  address, shows the forward with its state like any other (FWD-2) and closes it when the
  tool ends or the person closes it. RDP, VNC and a web page reach a server behind any number
  of bastions: WinSSHTerm cannot do that.
- **How a tool runs.** From a list of arguments, never a shell line. A placeholder's value
  stays inside the argument it is written in, and a value that the program would read as an
  option is refused. The person starts it (the menu, the palette, opening the server); never
  an agent, never the MCP server, never a reconnect.
- **Before connecting.** A server can name one of the person's own tools to run before its
  session connects: it runs to its end within a time limit, and if it fails the connection
  does not start and its output is shown. The first time a team folder asks for a given tool
  of the person's to run this way, the person is asked.
- **No secret is handed to a tool.** There is no placeholder for a password: the program
  asks for it or uses its own store. WinSSHTerm passes the password to its scripts; this is
  the one thing SpelaionSSH does less, on purpose.
- **In a team folder** these fields are under the same trust and review as the rest of a
  server (ADR-014): a server that gains a tool, or a tool to run before connecting, is shown
  before it is used.

## Not in the first release
Handing a credential to a tool; tools an agent can start; definitions of tools shared in a
team folder (a team documents them, each person writes theirs).

## Consequences
- Windows servers, consoles and web interfaces live in the same tree, with the same folders,
  environment types and bastions as the SSH servers.
- RDP and VNC stay protocols the app does not speak (the spec's non-goals): it opens the
  person's own client.
- A tool is as safe as the program the person chose for it. The rule that a repository's
  file never chooses a program to run holds.
- The server's file gains fields (ADR-017's schema grows; the shared files do not change):
  the items that build this add them to `docs/configuration.md`.

## Revisit if
People need a credential handed to the program (an RDP password, most likely): that goes
through that program's own credential store and gets its own decision. Or teams ask to share
tool definitions: that needs a way for a person to accept a program a repository proposes,
which this decision avoids.
