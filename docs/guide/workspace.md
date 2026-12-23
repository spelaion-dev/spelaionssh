# Terminal and workspace

Sessions open in tabs, tabs split into panes, and tabs and panes move between windows without
reconnecting. On macOS, ⌘ takes the place of Ctrl in every key below, as the palette and
Settings' **Shortcuts** show them.

## The welcome screen

With no tab open, the window shows **Connect to a server**: **New connection…**, **Quick
connect** and **Open a team folder…**, each with its keys when it has some, and a line with the
keys of the palette and of the side panel.

The title bar has **Servers**, a menu to open or add a server, and **Search**, which opens the
[command palette](#the-command-palette-and-shortcuts).

## Tabs

Opening a server opens a tab. The tab is named after its connection, or the name you give it
with **Rename…**; with **Settings → Tabs and windows → Use the title a server sets as the tab's
name** on, the server's title names it when you gave none. While the session is not connected,
its state is written beside the name. Its icon has a green dot while it is connected and an
amber one while it connects.

- A middle click closes a tab; dragging one reorders it; dropping one outside its window moves
  it to a new window.
- **A tab's menu** (right click, the menu key, Shift+F10): **Rename…**, **Duplicate**, **Split to
  the right**, **Split down**, **Local shell beside**, **Tile panes** (a split tab),
  **Containers** and **Kubernetes** ([Containers](containers.md)), **Reconnect** (a session that
  is disconnected or failed), **Tell me when it finishes**
  ([below](#being-told-when-a-session-finishes)), **Move to new window**, **Move to** each other
  window by its title, **Connection log** ([Routes and
  authentication](routes.md#the-connection-log)), **Show files** or **Hide files**
  ([Files](files.md)), **Close other tabs** and **Close**. It also has what puts its sessions in
  an input group ([below](#typing-in-several-sessions-at-once)) and what turns tabs into a grid
  and back ([Panes](#panes)).
- **Keys:** Ctrl+W closes the tab in front, Ctrl+PageDown and Ctrl+PageUp go to the next and
  previous tab. With the tab strip focused, ← → move between tabs, Shift+← → move the tab, and
  Home End go to the first and last.
- **Closing** a tab or a window whose session is live asks first (**Close the session?**).
  **Settings → Tabs and windows → Ask before closing** chooses whether that is whenever a live
  session would close, or only when two or more would.
- **Settings → Tabs and windows → Close a session's pane when it ends cleanly**, on by
  default: when you type `exit` and the session ends with status 0, its pane closes by itself
  and the other panes of the tab keep their sessions; the tab closes with its last pane. After a
  failure, a lost connection or a non-zero exit status the pane always stays, with the reason.

**Duplicate** opens another session of the same server. A second session of a server opens on
the connection the first one has, asking nothing again; if the server will not open one more
session on it, **Open another connection?** asks before logging in again on a new one.

The line under each pane names its connection on the left (a container's or pod's name, or a
local shell's program), so you can tell which server each pane of a split tab is. A long name
is cut short, and shows whole when you point at it. The session's state is on the right of that line.

A session's state is written as text: connecting (with the hop it is on), **Connected**, ended,
**Connection lost:** with the reason, or failed with the reason. Beside **Connected** is the
key exchange padlock ([Routes and authentication](routes.md#the-key-exchange-padlock)).
**Nothing reconnects on its own**: **Reconnect** opens the session again when you ask, and
nothing you typed or ran is ever sent again. Keepalives (**Settings → Connections**, or per
server in its editor) notice a dead connection.

A server with an environment type shows its name in the tab and in the line under the terminal,
before the server's name, always.
**Settings → Terminal** can also draw a border of its color around the pane, or tint the
terminal's background.

### Being told when a session finishes

**Tell me when it finishes**, in a connected session's tab menu, is for a long job you leave
running while you look at something else. A bell on the tab says the session is being watched.
When it finishes and you are not looking at it, the bell becomes a mark, which goes away when you
look at the tab. You are told once: ask again for the next job. **Stop waiting for it to finish**
takes the bell away, and **Tell me when the session finishes, or stop** in the palette does both
for the focused pane.

- **Finished** means the shell said that the command ended, or that the session itself did.
  Shells say it with marks called OSC 133, or "shell integration": some send them on their own,
  such as fish 4, and others need a line in their startup file. The app never types anything in
  your shell to find out.
- **Gone quiet** is what you get from a shell without those marks: nothing has come for 30
  seconds. It may have finished, or still be working without a word.
- If you open another shell inside one with marks (`ssh` to another server, `sudo -i`), and the
  inner one has none, the outer shell counts it all as one command: you are told when you leave it.
- **Connection lost** is told too for a session you asked about.

You are looking at a session when its window has the focus and its pane is on screen. While you
are not, the pane of a session you asked about stays open when it ends, to have a tab to say it on.

**Settings → Tabs and windows → Tell me when a session I am not looking at loses its connection**,
off by default, marks the tab of any session that does, asked about or not.

**Settings → Tabs and windows → Show system notifications about my sessions**, off by default,
shows one from Windows, macOS or your Linux desktop each time a tab is marked, so you learn of it
in another program too. If your system shows none (its own settings silence the app, or a Linux
desktop has no notification service), the mark on the tab is still there. On Windows they need the
app installed.

A mark says only what is above, and a notification adds only the session's name: never its output
nor the command.

### A server's CPU, memory and disk

**Show CPU, memory and disk**, in the menu of a server or a folder of the tree, puts them in the
line under its terminals, before the state: `CPU 12 % · Memory 5.1 of 15.5 GB · Disk 62 %`. It is
off until you turn it on. A folder's choice is for every server in it, one added later too, and
a server's own choice wins; **Hide CPU, memory and disk** turns it off again. It is your choice
alone, for a team folder's servers as well: the team folder does not know.

- They are for Linux servers over SSH, and are what the server says of itself: in a container
  they may be the host's. **Disk** is the server's `/`.
- No command runs on the server. They are read over SFTP, on the connection you already have,
  every 5 seconds and only while the pane is on screen, whether or not its window has the
  focus. After 10 minutes with nothing typed or
  printed they pause, dimmed, and go on with your next key.
- **No CPU, memory or disk data** says that the server cannot tell; point at it to read why.
- If a server allows few sessions per connection, they give theirs up when you open something
  that needs it.
- In a narrow pane they are the first to go. Nothing of them is stored, and agents do not see
  them.

## Panes

A tab splits into panes, each with its own session. **Split to the right** and **Split down**
open a second session of the same server beside the first; **Local shell beside** opens a shell
of this computer there instead. A divider is dragged to resize; a click gives a pane the focus.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/workspace-panes-dark.png">
  <img src="images/workspace-panes-light.png" alt="A split tab, with a session of a server in each pane" width="1280">
</picture>

| Keys | In a split tab, a terminal focused or not |
| --- | --- |
| Shift+Alt+= | split to the right |
| Shift+Alt+- | split down |
| Alt+arrows | move the focus to the pane on that side |
| Shift+Alt+arrows | resize the focused pane |
| Ctrl+Alt+arrows | swap the focused pane with the one on that side |
| Ctrl+Shift+Enter | the focused pane fills the tab, or goes back |
| Ctrl+Shift+W | close the focused pane, asking first when its session is live |
| Ctrl+Shift+K | show the focused pane's host's containers beside it, or hide them |

**Tile panes** lays a tab's panes out as an even grid. **Gather all tabs into a grid**, in a tab's
menu or the palette, brings every tab of the window into that tab as panes; **Spread the grid into
tabs** gives each pane a tab of its own again. The sessions stay as they are: none reconnects.

## Typing in several sessions at once

An **input group** repeats what you type or paste in one of its sessions to all of them, in any
window. A session is in one group at most. To make one or add to it:

- a tab's menu: **New input group with this tab**, or **Add to input group N**, for all the panes of
  the tab;
- in a grid, a tab's menu: **Add this row to the input group** or **Add this column to the input
  group**, for the row or column of the focused pane, and **Take this row out of its input group**
  or **Take this column out of its input group**;
- a folder's menu in the tree: **Put its open sessions in an input group**;
- opening a folder, or the servers chosen, with **Open all as a grid, typing into all**
  ([Connections](connections.md#opening-several-servers-at-once)), or every pod of a workload
  ([Containers](containers.md#a-hosts-kubernetes)).

While a session is in a group, a line above its terminal says so, with how many sessions the group
has and how many of them are not connected, and its tab says **Group N**. The × on that line, or
**Leave the input group** in the tab's menu or the palette, takes it out at once.

A guarded server, such as a production one, asks before it joins (**Join the input group?**). A paste
of several lines says how many sessions it goes to. A session that is not connected gets nothing,
then or later. Only what you type and paste is repeated: never what an agent types, nor what a
terminal answers to a program. Groups do not come back at the next start.

## The command bar

**Show or hide the command bar**, in the palette, opens a line at the bottom of the window to send to
the sessions you choose without putting them in a group. Tick them under **Send to**, which lists
those of every window (a container's logs are left out), write the line, and press Enter or **Send
line**. It goes to the sessions ticked and to nobody else, even when one is in an input group. The
bar then names those it was sent to, and those skipped because they were not connected; they do not
get it later.

A guarded server is named and asked about first (**Send to production servers?**). ↑ and ↓ bring back
the last 100 lines sent, to send again if you choose to; they are kept in memory only, until the app
closes. Escape closes the bar.

## Snippets

A snippet is a saved line that you send with one action. **Settings → Snippets** has **Add a
snippet**, a search by name, and **Edit** and **Delete** for each:

- **Name**, **Description** and **Line**: one line, sent followed by Enter.
- **Keys**, optional, such as Ctrl+Alt+U. Keys that a command, the panes, the search or another
  snippet already has are refused.
- **A button above the terminal**.

A line can use `${server.name}`, `${server.host}`, `${server.port}`, `${server.user}` and
`${server.tags}`: each session gets its own server's values. `$$` writes a `$`, so a shell's
`${PATH}` is written `$${PATH}`. No variable gives a password, and a snippet is a plain file in your
personal folder's `ssh/snippets/`: write no secret in one.

**Sending one.** Its keys or its button send it at once to the session in front. From the palette
(**Send snippet: …**, once you type part of its name) it opens a dialog: under **Send to**, choose
**This session**, **Its input group** or **Sessions I choose**, look at **What each session will
get**, and press **Send**. A guarded server is asked about first, however you send it.

A server's name, host or user that someone else wrote (a team folder's server, a container's or a
pod's name) goes into a line only when it holds nothing but ASCII letters, digits and
`. _ - : @`, does not start with `-` or `@`, and is not only dots. Otherwise the snippet goes to no
session, and the app says which value and why.

**Export and import** writes all your snippets to a file, and adds those of a file whose names you do
not have; yours are never replaced. A team folder's snippets are listed apart, to send but not to
change ([Teams](teams.md)).

## Windows

**New window** (Ctrl+Shift+N) opens an empty window. **Move to a new window** (Ctrl+Shift+M)
moves the focused pane, or the tab when it is not split, to a new window; a tab's menu moves
it to a new window or to another open one. The session keeps running: it does not reconnect.
**Settings → Tabs and windows → Window title** sets each window's title from the active
session, with `{name}`, `{user}` and `{host}`.

## What comes back at the next start

Windows, tabs and panes come back when the app starts again. Their sessions wait: each tab
says it comes back from your last session and that nothing was sent to the server, with
**Connect**. With **Settings → Tabs and windows → Connect the tabs restored at start** on,
they connect by themselves, but only if the app was closed normally: after a crash every tab
waits for you.

## The command palette and shortcuts

**Ctrl+Shift+P** opens the command palette: every command of the app, with its keys. Type to
filter by words; ↑ ↓ select; Enter runs; Escape closes, and the focus goes back where it was, the
terminal you were typing in included. A command that acts on a tab says so
while there is none. Once something is typed, the servers' tools that match follow the commands,
as "Open web-1 in Remote Desktop" ([Tools](tools.md)), and the snippets that match
([Snippets](#snippets)).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/workspace-palette-dark.png">
  <img src="images/workspace-palette-light.png" alt="The command palette" width="1280">
</picture>

| Command | Keys by default |
| --- | --- |
| Show all commands | Ctrl+Shift+P |
| Hide or show the side panel | Ctrl+B |
| Filter the connections | Ctrl+Shift+E |
| Move the focus to the next region, to the previous region | Ctrl+F6, Ctrl+Shift+F6 |
| Full screen | F11 |
| New window | Ctrl+Shift+N |
| Move to a new window | Ctrl+Shift+M |
| Open the settings | Ctrl+, |
| Open or leave the MCP agents page | Ctrl+Shift+Y |
| Close the tab | Ctrl+W |
| Next tab, Previous tab | Ctrl+PageDown, Ctrl+PageUp |
| Split to the right, Split down | Shift+Alt+=, Shift+Alt+- (the panes' own) |
| Close the pane | Ctrl+Shift+W (the panes' own) |
| Make the pane fill the tab, or put it back | Ctrl+Shift+Enter (the panes' own) |
| Search the scrollback | Ctrl+Shift+F, ⌘F on macOS (the terminal's own) |
| Show or hide the server's containers | Ctrl+Shift+K (the panes' own) |

These have no keys by default: **Show or hide the transfers**, **Show or hide the forwards**,
**Show or hide this machine's containers** (only where it has Docker or Podman), **Show or hide
your Kubernetes clusters** (only where it has `kubectl`), **Show or hide the server's
Kubernetes**, **New connection…**, **Quick connect**, **Servers menu**, **Open a team folder…**,
**Network profiles…**, **Import from OpenSSH…**, **Import from PuTTY…**, **Import from
WinSSHTerm…**, **Rename the tab…**, **Duplicate the tab**, **Reconnect the tab**, **Tell me when
the session finishes, or stop**, **Tile the panes**, **Gather all tabs into a grid**, **Spread the
grid into tabs**, **New input group with the tab**, **Leave the input group**, **Show or hide the
command bar**, **Run a command on several servers**, **Show or hide the server's files**, **Keys
and agents**, **Known hosts**, **New local shell** and **Local shell beside the pane**.

**Settings → Shortcuts** changes them: **Change…**, then press the new keys (Escape cancels);
**No shortcut** takes a command's keys away; **Default** puts them back. They are saved in
`[shortcuts]` of your `ssh/settings.toml`. Two commands never share keys, the panes' keys and
the terminal's search cannot be given to a command, and a shortcut needs Ctrl or Alt, or is a
function key.

**A focused terminal keeps the keys a shell reads**: Ctrl and a letter, a digit or a sign a
shell reads (Ctrl+C, Ctrl+R), Ctrl with Home, End, PageUp, PageDown or an arrow, and Alt with a
key. A command with such keys acts only outside a terminal, and Settings' **Shortcuts** marks
it **Acts outside a terminal**: that is why Ctrl+B, Ctrl+W and Ctrl+PageDown do nothing while a
terminal has the focus. Ctrl+Shift keys, function keys and Ctrl+, act everywhere.

## Moving around with the keyboard

A focused terminal keeps Tab for the shell. **Ctrl+F6** takes the focus out of it to the next
region of the window, and **Ctrl+Shift+F6** to the previous one. The regions are the activity
bar, the side panel, the tab strip (or the welcome screen), then the focused pane's terminal and
what is beside it: its files, this computer's files, its containers or Kubernetes, and last the
agents' calls waiting for your approval, if there is one. The keys go around, so they also bring
you back to the terminal, and each region takes the focus back where you left it. While a dialog
is open they go only between it and those calls.

Plain F6 is left to the programs in a terminal (Midnight Commander's Move, htop's sort); if you
use none of them, **Settings → Shortcuts** can make it F6 and Shift+F6.

The activity bar and Settings' categories are one stop of Tab each: ↑ ↓ move within them, Home
and End go to the first and last, and Tab goes on to the side panel, or to the category's first
field.

## Search

**Ctrl+Shift+F** (⌘F on macOS), or **Search…** in the terminal's menu, searches the scrollback:
Enter goes to the next match, Shift+Enter to the previous, **Match case** narrows it, Escape
closes it. Ctrl+F alone stays the terminal's. **Settings → Terminal → Scrollback lines** sets how
much is kept, 2,000 lines by default.

## Copy and paste

- **Copy:** Ctrl+Shift+C; on Windows also Ctrl+C while text is selected (without a selection it
  is the terminal's Ctrl+C); ⌘C on macOS. **Settings → Mouse → Copy what you select** copies a
  selection as it is made.
- **Paste:** the system's paste (Ctrl+V, Ctrl+Shift+V, ⌘V). **Settings → Mouse** chooses what the
  right button does (**Open a menu** or **Paste**) and the middle button (**Paste** or **Do
  nothing**).
- **Pasting several lines asks first** (**Paste N lines?**), showing the lines as they will be
  sent, because a shell may run each one as it arrives. On a guarded server the question says
  so. Cancel has the focus.
- **The terminal's menu:** **Copy**, **Paste**, **Select all**, **Search…** and **Clear**.
- **Links:** Ctrl+click (⌘ on macOS) opens an http or https link in the system's browser.
- **Files** dropped on a terminal are uploaded to the shell's directory
  ([Files](files.md#dropping-files-on-a-terminal)).

## Color schemes

**Settings → Terminal → Color scheme** is your default, for every server whose files name none:
**Follow the app's theme**, or a scheme of yours. A server's own is chosen in its editor's
**Terminal** tab, and a folder's is written in its `_folder.toml` (`[terminal] scheme`). A
scheme a team folder names that you do
not have falls back to your default, and the tab says so.

**Settings → Color schemes** makes your own: **Duplicate** one (the app's own cannot be changed),
change its name, background, text, cursor, selection and its sixteen colors, with a preview,
then **Save scheme**. Its changes show at once in the sessions that use it. **Undo changes**
goes back to what is saved; **Delete…** removes it, and its sessions go back to your default.
Each is a file in your personal folder's `ssh/schemes/`.

Font, size, cursor, bell, scrollbar and the renderer are in **Settings → Terminal**, and apply
to the sessions already open.

## Highlighting

**Settings → Highlighting** makes words stand out in a session's output, for reading logs. A few
rules are there from the start (**ERROR**, **FATAL**, **FAILED**, **WARN**, **WARNING** and
**INFO**), all off: tick the ones you want. **Add rule** makes another, and each
rule has **Edit** and a button that deletes it:

- **Matches:** a **Word**, found whole and in upper or lower case, or a **Pattern**, a regular
  expression such as `\b\d+ ms\b`, whose upper and lower case matter. A pattern takes characters,
  classes, groups, alternatives and repeats; anything else is refused when you save it, saying
  where.
- **Color:** **Red**, **Amber**, **Green**, **Blue** or **Gray**.

Where two rules meet, the first of the list wins. The rules ticked apply to every session, those
already open too. A server or a folder of your own can use others: **Highlighting** in its
editor's **Terminal** tab is **As in Settings** (or as its folder says), **Nothing**, or **These
rules**, ticked there whether or not they are on in Settings. A team folder cannot choose for
you: its connections use the rules ticked in Settings.

Only how the text looks changes: what you copy, search, log or give to an agent is the same.
Text a program colors itself keeps its colors, and full-screen programs such as `vim` or `top`
are left alone.

## Session log

A session can write what its server sends to a file. It is off unless something turns it on:
**Settings → Connections → Log every session** for all, or a server's **Session log** in its
**Session** tab (or a folder's, in its file). The folder, the file's name (`{name}`,
`{host}`, `{date}`, `{time}`) and its contents (**The text as shown**, or **The bytes the
server sent**) are only in your settings, so a team folder can turn a server's log on but never
choose where it goes. Each connection writes a new file. What you type is never written: a
password typed at a prompt that does not echo it is not in the file. A file that cannot be
written stops the log, not the session, and the tab says so.

## Agent and X11 forwarding

Both are off by default and turned on per server, in its **Session** tab. While a session
forwards your SSH agent, it says that the server, and anyone with root on it, can use your keys
to log in elsewhere as you. While it forwards X11, it says that they can show windows on your
display, watch it and type into it.

X11 windows go to the display in **Settings → Connections → X11 display** (empty, the app's
`DISPLAY`). The app brings no X server, but it can start your own: **X server** takes its
**Program** and **Arguments** (such as VcXsrv on Windows), and **Start it** when the first
session with X11 forwarding opens, when the app starts, or never (only with **Start**). It
stops only what it started, by **Stop** or when the app closes. With none answering, the session
opens without X11 and says why.

## A shell of this computer

**New local shell**, in the palette, opens a shell of this computer in a tab, like any session;
**Local shell beside** in a tab's menu (or **Local shell beside the pane** in the palette) opens
one in a pane beside a server's. Which shell is **Settings → Terminal → Local shell**: a
**Program**, chosen from the shells found on this computer or by its name or path, and its
**Arguments**. Empty, it is the system's own: PowerShell 7, else Windows PowerShell, else `cmd`
on Windows; your `$SHELL` elsewhere.

A local shell can also be saved in the tree: a **New connection…** with **Protocol** **Local
shell**, a program and its arguments, for example `wsl.exe` with `-d Ubuntu`. Only your personal
folder can hold one: a team folder cannot name a program to run. Agents never get a local
shell, and it has no files or forwards.

## Running a command on several servers

**Run a command on several servers**, in the palette, or **Run a command on its servers…** in
a folder's menu in the tree, opens the command runner. A folder's menu ticks that folder's SSH
servers. Tick servers with the filter and **Tick those shown**, write one line or choose a
snippet, and press **Review**. `${server.name}`, `${server.host}`, `${server.port}`,
`${server.user}` and `${server.tags}` are each server's own, as in a snippet; `$$` writes a `$`.
A value a team folder wrote goes in only when it holds nothing but ASCII letters, digits and
`. _ - : @`, does not start with `-` or `@`, and is not only dots. When one server's value is
anything else, the command runs on no server: **Review** says which server, which value and
why. Your own servers' values go as you wrote them.

The review shows the command as each server will get it. Nothing has run yet. Servers whose
environment type asks first, such as Production, are listed apart. **Run it** asks about those
servers once more, on their own, before anything runs on any server.

Each server is connected first. A host key you have not seen yet, or a password that is not
kept, is asked for then, before any command starts. Each command then runs on a channel of its
own with no terminal, on a few servers at a time (**Servers at once (1 to 16)**, 4 unless you change
it). Tick **Give each command a terminal** for a command that needs one.

A command ends at its time limit (**Time limit of each command, in seconds**, 60 unless you change
it), and only the first part of a long output is kept, marked as cut. The table shows each
server's state, exit status and how long it took. **Output** shows what that server printed, with
a search. **Run again** runs that server again, and only it, once the run has ended: nothing runs
twice by itself. **Stop** ends the commands that are running, and the servers that had not started
show **Not run**.

**Save** writes every server's command, result and output to the text file you name. The
results are kept nowhere else: closing the runner lets them go.
