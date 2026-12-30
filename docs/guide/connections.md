# Connections

The activity bar, on the window's edge, shows or hides the side panel's views: **Connections**,
**Transfers**, **Forwards**, **This machine's containers** (only where this computer has Docker or
Podman), **Kubernetes** (only where it has `kubectl`) and, at the bottom, **MCP agents** (a page
of its own in place of the side panel and the sessions, [Agents](agents.md)) and **Settings**.
Pressing the active view's button again hides the side panel; **Ctrl+B** does the same outside a
terminal. The side panel can sit on the right (**Settings → Appearance → Side panel**).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/connections-main-window-dark.png">
  <img src="images/connections-main-window-light.png" alt="The main window, with the connection tree and a session" width="1280">
</picture>

## The tree

**Connections** lists your servers as a tree of folders: your personal ones first, then each
open team folder as a group of its own ([Teams](teams.md)). A server shows its environment type
as a badge with its name, never as a color alone; **Production** is the only solid one. A server
with a connected session has a green dot on its icon, and the others none; its tooltip and its
icon's name say **Connected** or **Not connected**. The line at the bottom of the panel counts
the open sessions. A server whose file does not load stays in the tree, marked **Does not
load**, with the reason.

- **Open a server** with Enter or a double click. It opens in a new tab ([Terminal and
  workspace](workspace.md)); a server set to open in a tool opens there instead ([Tools](tools.md)).
- **A server's menu** (right click, the menu key, Shift+F10, or its row's "…"): **Open**, each
  **Open in …** of its tools ([Tools](tools.md)), **Open files** ([Files](files.md)), **Start
  forwards** ([Port forwards](forwards.md)), **Pin** or **Unpin**
  ([below](#pinned-and-recent-servers)), **Show CPU, memory and disk** ([Terminal and
  workspace](workspace.md#a-servers-cpu-memory-and-disk)), **Edit…**, **Duplicate**, **Move to…**
  and **Delete…**. A team folder's server that may not be changed from here (not trusted,
  read-only, out of reach) offers only what opens or pins it or shows its figures, and **View…**
  in a read-only folder.
- **Moving**: **Move to…** picks a folder, your personal folder's or a team folder's you trust
  and may save in; the server's file moves there and takes that folder's defaults. A personal
  server can also be dragged onto a personal folder, or onto the tree's empty space for the top.
  What named it by its place follows it, by the rules of [a folder that
  moves](#what-follows-a-server-that-moves).
- **Deleting** asks first: the server is removed and its file deleted, with its saved password and
  what agents could do on it. It cannot be undone. It is refused, naming them, while a cluster is
  reached through the server.
- **Choosing several servers**: Ctrl+click (⌘+click on macOS) adds a server to the ones chosen,
  with the one selected before, or takes it away; Shift+click chooses every server from the last
  one clicked to this one. The menu of any of them [opens them all at
  once](#opening-several-servers-at-once). A plain click chooses one again. Enter, dragging and a
  server's other actions still act on the row in focus.
- **A folder's menu** (the same ways) expands or collapses it, [opens its servers at
  once](#opening-several-servers-at-once), puts the ones already open in an input group (**Put its
  open sessions in an input group**, see [Terminal and
  workspace](workspace.md#typing-in-several-sessions-at-once)), runs a command on them (**Run a
  command on its servers…**, see [Terminal and
  workspace](workspace.md#running-a-command-on-several-servers)), shows or hides their CPU, memory
  and disk, and holds **New folder…**, **Edit defaults…**, **Rename…**, **Duplicate**, **Move
  to…** and **Delete…**: see [Managing folders](#managing-folders).
- **Keys**, with the tree focused: ↑ ↓ Home End select; → opens a folder, then goes into it;
  ← closes it, or goes to the folder above; Enter opens; F2 edits a server and renames a
  folder; Delete deletes either, after its confirmation; the menu key or Shift+F10 opens the row's menu; Escape cancels a drag.
  Shift+↑ ↓ (Home End) choose every server from the anchor to the row; Ctrl+↑ ↓ (⌘ on macOS)
  move without changing what is chosen, and Ctrl+Space adds or takes away the server in focus.

With **Settings → Appearance → The connection tree follows the active tab** on, the server of
the session in front is selected in the tree and scrolled into view.

The header of the side panel has **Network profiles…** ([Routes and
authentication](routes.md)), **Open team folder…** ([Teams](teams.md)), **New connection…** and
**Hide side panel**. **New connection…** is a split button: its arrow, **More ways to add a
connection**, holds **Import from OpenSSH…**, **Import from PuTTY…**, **Import from WinSSHTerm…**,
**New folder…**, **New cluster…** ([Containers](containers.md#cluster-entries)) and **Quick
connect**.

## Finding a server

Type in **Filter the connections** (**Ctrl+Shift+E** puts the focus there from anywhere, a
terminal included). Each word must match; a plain word is looked for in the
name, host, folder, tags and description, and a word with a field's name before a colon looks
in that field alone:

| Term | Looks in |
| --- | --- |
| `tag:web` | the tags |
| `env:prod` | the environment type |
| `user:ana` | the user |
| `host:10.0` | the host |
| `name:web` | the name |
| `folder:eu` | the folder |

The tree shows the servers that match and how many. Enter opens the selected match, else the
first; ↓ goes into the tree; Escape clears the filter. The button at the end of the filter, **Open
the servers shown**, opens every match at once.

## Opening several servers at once

A folder's menu (with the folders inside it), the menu of the servers chosen, and **Open the
servers shown** beside the filter each have three ways to open all of theirs:

- **Open all as tabs**, a tab for each;
- **Open all as a grid**, a pane for each in one tab;
- **Open all as a grid, typing into all**: the same grid with its sessions in one input group, so
  that what you type in one goes to all of them ([Terminal and
  workspace](workspace.md#typing-in-several-sessions-at-once)).

Each says how many servers it opens. A server that opens in a tool instead of a terminal, or whose
file does not load, is left out. Above 10 servers the app lists them and asks first (**Settings →
Tabs and windows → Ask before opening more servers than**). All the tabs or panes appear at once and
connect a few at a time, so one that fails or waits for a password holds only its own.

In a grid that types into all, each session joins the group as it connects, and one that does not
connect stays out. A server that asks first, such as a production one, is asked about once the
others have opened, one at a time.

## Folders and what they pass down

A folder's `_folder.toml` sets defaults for every server in it and in the folders below: the
user, how to log in, the network profile, the environment type, terminal and session options,
files, forwards, tools. The nearest value wins: the server's own, then each folder going up. A
list (such as the tags or the authentication methods) replaces the folder's whole, and a table
such as `[terminal]` or `[session]` merges field by field. The name, host and description are
never inherited. [`../configuration.md`](../configuration.md#what-a-server-inherits) has the
complete rules.

**Edit defaults…**, in a folder's menu, opens them in the server editor's own fields, without
those only a server has (its name, host and certificate). **Save defaults** writes the
folder's `_folder.toml` and keeps whatever else it says.

The server editor says, for each value the server does not set itself, which file it comes
from (**From …**). A tab where the server sets nothing of its own says **Inherited or default
values** at its top.

### Managing folders

A folder is a directory under `servers/`, with an optional `_folder.toml`. From the tree:

- **New folder…** makes one: in **New connection…**'s arrow, at the top of your personal
  connections; in a folder's menu, inside it; in a team folder's menu, at its top.
- **Rename…** (F2) changes the directory's name, and so the id of every server in it. A name is
  one directory: it cannot hold `/` or `\`, start or end with a dot, or be one Windows keeps for
  itself, such as `con`.
- **Move to…** puts it, with everything in it, inside another folder of yours or of a team
  folder you trust and may save in. Its servers take the defaults of the folders above them
  there. A folder already there with that name is never merged or replaced.
- **Duplicate** copies it beside itself, named "… (copy)".
- **Delete…** says first how many servers and folders go with it. It cannot be undone. Files in
  it that the app does not read are left where they are.

### What follows a server that moves

What named a server by its place follows it when it is moved, or its folder is renamed or moved:
the pinned and recent servers, its saved password, its tabs and the clusters reached through it.
Some changes are refused, saying why, and then nothing changes:

- deleting a server or a folder, or moving it between your personal folder and a team folder, while
  a cluster is reached through the server, or one in the folder: the message names the clusters;
- moving a server, or renaming or moving its folder, while the server has something open (a
  session, a transfer, a forward or a file being edited);
- renaming, moving or duplicating a folder that holds a link to another place;
- any change in a team folder that is not trusted, is read-only or out of reach, or where
  something in the folder has changes you have not reviewed.

**What agents may do** follows a server only when it stays the same server: if the folders above
it in its new place change any of its settings, or it goes to or from a team folder, its agent
access is turned off and the app says so. A copy never has any ([Agents](agents.md)).

If the system keychain does not move a saved password, the app says so and asks for it again. If
it does not remove one from the place a server left, the app names that place: delete the entry in
the keychain, or a server put there later is given that password. A server that you edit into
another one asks for its password again: see [Logging in](routes.md#logging-in).

## The server editor

**New connection…** (or **Edit…** on a server) opens the editor. Its sections are tabs under
its title, and it opens on **General**: choose a tab to see its fields, or move between the
tabs with ← → (Home and End go to the first and the last). A section the protocol has no
fields in has no tab: a Telnet server has no **Authentication**, **Files** or **Forwards**, and
a local shell has only **General**, **Terminal** and **Tools**. The editor keeps its size
whatever the tab; a long tab scrolls. When **Add connection** or **Save connection** finds a
field to change, the editor shows that field's tab and puts the cursor in it.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/connections-editor-dark.png">
  <img src="images/connections-editor-light.png" alt="The server editor" width="1280">
</picture>

- **General:** **Save in** (for a new server: **Personal**, or a team folder you trust and may
  save in), **Name** (empty, the host is used), **Description**, **Tags** (separated by commas),
  **Environment type** (`dev`, `test`, `prod` or a type of your own), **Protocol** (**SSH**,
  **Telnet** or **Local shell**), **Host** and **Port**. Telnet is not encrypted, and the
  editor says so: everything typed in the session, passwords included, crosses the network as
  it is. A Telnet device asks for its user and password in the session; the app stores and types
  none.
- **Authentication:** **User**, **Authentication** (**Default (SSH agent)**, **SSH agent**,
  **Private key**, **Password**, **Keyboard-interactive**, or **Several, in order…**),
  **Private key file**, **Certificate file** and **Password reference**. See [Routes and
  authentication](routes.md#logging-in).
- **Route:** **Network profile** (**None**, or **None, whatever the folders say** to ignore a
  folder's), with **Network profiles…** to make or change one; **Legacy algorithms**; **Connect
  timeout (seconds)**; **Port knocking**. See [Routes and authentication](routes.md).
- **Terminal:** **Terminal type** (`TERM`; empty, the one in Settings), **Character encoding**
  (empty, UTF-8; for Telnet devices and old servers), **Color scheme** and, in your personal
  folder, **Highlighting** ([Terminal and workspace](workspace.md#highlighting)).
- **Session:** **Command** (runs instead of the shell), **Start directory** (where the shell
  starts and the file explorer opens: absolute, or under the home directory, as `~/projects`),
  **Login commands** ([below](#login-commands)), **Environment variables**, **Agent forwarding**,
  **X11 forwarding**, **Session log**, **Keepalive interval (seconds)** and **Unanswered
  keepalives**. Agent and X11 forwarding are off by default; the editor says what each lets the
  server do.
- **Files:** **Protocol for files**, **Port for files** and **Encoding of file names**. See
  [Files](files.md#how-the-files-are-reached).
- **Forwards:** see [Port forwards](forwards.md).
- **Tools:** see [Tools](tools.md).

**Test connection** saves the changes first, then reaches every part of the route in order and
shows each one's result ([Routes and authentication](routes.md#testing-a-route)). **Add
connection** or **Save connection** saves and closes. What the app writes is the server's TOML
file, keeping its comments and whatever else it says; a change is a small diff.

A server of a team folder opened read-only is shown in the same editor with nothing to change.

**Duplicate** saves a copy named "… (copy)" beside it, with everything the server says.

### Login commands

**Login commands**, in the **Session** tab, are lines the app types for you after each login you
start, one per line, each followed by Enter: opening the server, or **Reconnect**. They wait until
the shell has shown its prompt. Nothing else sends them: not a tab that moves to another window, nor
one restored that you have not connected.

A folder can give them to every server below it; a server that lists its own does not send the
folder's. They are written in the server's file, so never put a password in one. `$$` writes a `$`
before a `{`: a shell's `${PATH}` is written `$${PATH}`, while its `$HOME` is written as it is.

## Environment types

`dev`, `test` and `prod` exist from the start, named **Development**, **Test** and
**Production**. A `connection-types.toml`, in your personal folder or a team folder, changes
their looks or adds the team's own, shared with SpelaionDB
([`../configuration.md`](../configuration.md#connection-typestoml)). A type that asks before
running or changing things, as `prod` does, is **guarded**. On a guarded server:

- the question before a paste of several lines says so;
- joining an input group, and a line sent to it from the command bar or a snippet, ask first,
  naming it;
- a command run on several servers asks about it apart from the others;
- files dropped on its terminal, and deletions when synchronising folders, ask first;
- starting, stopping or restarting one of its containers, and installing a key on it, ask a second
  time;
- turning agents on for it asks twice, and so does turning off what holds them back there
  ([Agents](agents.md#every-agent-read-only)).

A session always shows its type's name above its terminal and in its tab. Its tone can also
border the pane and tint the terminal (**Settings → Terminal**). A server whose type no file
defines does not open, and the tree says which name is unknown.

## Pinned and recent servers

Above the tree, the side panel lists your **Pinned** servers and the **Recent** ones you opened,
under **Pinned and recent servers**; they hide while the filter has words. **Pin** and **Unpin**,
in a server's menu, keep one there. Enter or a double click opens one, and its menu is the
server's own. A team folder's server with changes to review shows the review first.

The same servers come first in the palette before anything is typed, and in the **Servers**
menu at the left of the window's title bar, which also has the whole tree. **Servers menu**, in
the palette, opens it from the keyboard.

## Quick connect

**Quick connect**, from **New connection…**'s arrow or the palette, shows a field at the top
of the side panel that opens a session without saving anything: type `user@host:port`,
`ssh://…` or `telnet://…` and press Enter. Escape clears it, and on an empty field puts it
away; it also goes once its session opens. For an SSH
target, **Legacy algorithms, for this session only** turns them on for that one session; it
goes back off once the session opens ([Routes and authentication](routes.md#legacy-algorithms)).

The session's tab says that it is a quick connection and is not saved, with **Save
connection…**, which opens the editor filled with what was typed.

## Windows servers

A Windows server is reached by SSH: turn on its **OpenSSH Server** first. Where that cannot be
done, it can open in a tool of yours, such as Remote Desktop or your own PowerShell running
`Enter-PSSession`, through its route like any other ([Tools](tools.md)). The steps and an
example are in [Configuration](../configuration.md#windows-servers).

## Importing from OpenSSH

**Import from OpenSSH…** reads an OpenSSH client configuration: your `~/.ssh/config` when the
field is left empty. **Read** shows the servers and network profiles it gives, and a report of
everything **Not imported**, line by line. Nothing is written until **Import N servers**: the
servers go to your personal folder's `servers/openssh/`, and each `ProxyJump` becomes a network
profile in `tunnels/openssh/`. A file already there is kept, never replaced.

A host reached through a `ProxyCommand` is not imported: an imported file never chooses a
program to run. No password is imported. With no `User`, a server logs in as `${user.name}`,
asked once. The command line does the same: `spelaionssh import openssh [--write] [<config>]`.
[`../configuration.md`](../configuration.md#importing-from-openssh) lists each keyword read.

## Importing from PuTTY or WinSSHTerm

**Import from PuTTY…** reads PuTTY's saved sessions. On Windows PuTTY keeps them in the
registry, which the app does not read: open the registry editor, select
`HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions`, choose File, Export, and name that
`.reg` file. On Linux and macOS, an empty field reads `~/.putty/sessions`. **Import from
WinSSHTerm…** reads WinSSHTerm's `connections.xml`, the one in `Documents\WinSSHTerm\config`
when the field is left empty, with its folders.

As with OpenSSH, **Read** shows what it found and a report of everything **Not imported**, and
nothing is written until **Import N servers**: into `servers/putty/` or `servers/winsshterm/`, and
each proxy or jump server becomes a network profile. A PuTTY session that jumps through another
one brings that one's own proxy or jump too, and so on to the first. No stored password is
imported: a server or proxy that had one asks the first time, and the keychain keeps it if you
want. A connection reached through a local command or a Telnet proxy, or that jumps through a
session that cannot be imported or is not SSH, is not imported at all. The command line does the
same: `spelaionssh import putty|winsshterm [--write] [<file>]`.
[`../configuration.md`](../configuration.md#importing-from-putty) says what each one reads.

## Moving to another machine

**Settings → Connections → Move to another machine** carries your personal servers, their
folder files, the network profiles they name and their passwords to another computer, in one
file encrypted with a passphrase of at least 12 characters.

- **Export connections…** asks where to write the file (such as `D:\connections.spelaion-ssh`)
  and the passphrase twice. The passphrase is never kept: without it the file cannot be read.
  Anyone with the file and its passphrase has these passwords, so delete the file once it is
  imported. Where there is no system keychain, the file carries no password, and each is asked
  on the new machine.
- **Import connections…** on the other machine: the file and its passphrase, then **Read
  file**. Every item is listed: new, already here (kept unless you choose **Replace it**), or
  not imported and why, with the host each server connects to and a warning when one forwards
  your SSH agent. **Import** writes them.

Team folders are never in the file: they move with their repository. Nor are host keys, your
values or your settings: the new machine asks for each server's key again. A server whose
password runs a program or comes from the environment (`cmd:`, `op://`, `env:`) is not
imported, nor is a shell of this computer (a local shell): add them again by hand on the new
machine.
