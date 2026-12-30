# Settings

**Settings**, at the bottom of the activity bar (**Ctrl+,**, or **Open the settings** in the
palette), holds what applies to the whole app. Changes are saved as you make them, in your
personal folder's `ssh/settings.toml`, and apply to every window at once, and to the sessions
already open. Escape closes Settings. If the file does not load, Settings says why, the
defaults apply, and nothing is saved until it is fixed.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/settings-dark.png">
  <img src="images/settings-light.png" alt="Settings" width="1280">
</picture>

## Appearance

**Language** (**As the system**, **English** or **Español**), **Theme** (**As the system**,
**Light** or **Dark**), **Interface size** (90 % to 150 %), **Side panel** (**On the left** or
**On the right**), and **The connection tree follows the active tab**.

## Terminal

**Color scheme** (your default; see [Terminal and workspace](workspace.md#color-schemes)),
**Font** (a fixed-width font of this computer, or a name you type), **Font size**, **Scrollback
lines** (2,000 by default), **Show the scrollbar**, **Cursor** (**Block**, **Underline** or
**Bar**), **The cursor blinks**, **Bell** (**Flash the terminal**, **Play a short sound** or
**Nothing**), **Renderer** (**WebGL, while on screen**, usually faster, or **DOM**, which can be
faster where drawing is done in software), **Border in the environment's color**, **Tint the
terminal in the environment's color**, and **Terminal type**, announced to servers that set
none, such as `xterm-256color`; a change to it reaches the sessions opened afterwards.

**Local shell** chooses the **Program** and **Arguments** of a new local shell
([Terminal and workspace](workspace.md#a-shell-of-this-computer)).

## Scrolling

**When output arrives while you have scrolled up**: **Stay where you are** or **Jump to the
end**. Typing always takes you to the end.

## Mouse

**Right button** (**Open a menu** or **Paste**), **Middle button** (**Paste** or **Do nothing**;
paste by default on Linux), and **Copy what you select**.

## Tabs and windows

**Close a session's pane when it ends cleanly** (on by default), **Connect the tabs restored at
start**, **Use the title a server sets as the tab's name**, **Tell me when a
session I am not looking at loses its connection** and **Show system notifications about my
sessions** (both off by default), **Window title** (with `{name}`,
`{user}` and `{host}`), **Ask before closing** (**Whenever a live session would close**, or **Only
when two or more live sessions would close**), and **Ask before opening more servers than** (10 by
default; see [Connections](connections.md#opening-several-servers-at-once)). See [Terminal and
workspace](workspace.md).

## Connections

- **Move to another machine:** export and import your personal servers
  ([Connections](connections.md#moving-to-another-machine)).
- **Keepalive interval, in seconds**, for servers that set none; 0 sends none.
- **Session log:** **Log every session**, **Log folder**, **Log file name** and **Log contents**
  ([Terminal and workspace](workspace.md#session-log)).
- **X11 display** and **X server** ([Terminal and workspace](workspace.md#agent-and-x11-forwarding)).

## Files

**Editor**: what **Edit** opens a server's file in ([Files](files.md#editing-a-servers-file-in-your-own-editor)).

## Tools

Your own tools, and every tool there is ([Tools](tools.md)).

## Snippets

Your saved lines, with their keys and buttons, and the team folders' ([Terminal and
workspace](workspace.md#snippets)).

## Keys and agents

**Unlocked keys** says how many keys are unlocked until the app closes, and how many typed
passwords are kept, for which servers. **Lock keys** locks them all and forgets those passwords.
**Lock an unused key after, in minutes** (0 keeps a key until you lock it or the app closes).
Below, the keys page ([Routes and authentication](routes.md#the-keys-page)).

## Variables and secrets

Your variables and the named secrets your connections use ([Teams](teams.md#variables-and-named-secrets)).

## Known hosts

The host keys and certificate authorities the app trusts ([Routes and
authentication](routes.md#the-known-hosts-page)).

## Color schemes

Your own color schemes ([Terminal and workspace](workspace.md#color-schemes)).

## Highlighting

The words and patterns that stand out in a session's output ([Terminal and
workspace](workspace.md#highlighting)).

## Shortcuts

Every command with its keys, to change ([Terminal and
workspace](workspace.md#the-command-palette-and-shortcuts)).

## Updates

The app updates itself from SpelaionSSH's signed GitHub releases, only when you choose to.
**Look for updates when the app starts** asks the releases at each start, and **Offer
pre-releases** offers versions still being tried, such as `0.3.0-rc.1`. **Check now** asks at
once.

When a newer version is there, the window says so, with **Update…** and **Later**. **Update…**
shows what changed and what is under way: live sessions, unfinished transfers, forwards, commands
running on several servers, files open for editing, the X server the app started, and what is being
done at that moment to a server or a container: a key being installed, a startup file being changed,
a container starting or stopping, a folder being deleted. Installing cuts all of it, and nothing
connects or starts again afterwards, so nothing you typed or ran is sent again; only an X server set
to start **When the app starts** does so again. On Windows, installing also cuts what your agents are
doing, a shell that they left open included, and the question says so, without saying which; on Linux
and macOS that goes on. **Install and restart** downloads the
update and checks it against SpelaionSSH's signing key before anything is closed or installed; an
update that does not match is refused, and nothing is installed. If something else starts before
that, nothing closes and the window asks you again.

While the update is being installed nothing new connects or starts, as it would be cut with the
rest. On Windows that holds for your agents too: each call is refused, with the reason. On Linux the system may ask for the administrator's password, in a window or in the terminal
you started SpelaionSSH from. If the update is not installed in the end, what was under way goes on,
and **Update…** tries again. A build from source does not update itself.

## MCP agents

Settings has no MCP agents of its own: what agents may do on each server, how to add the MCP
server to a client and what agents did are all on the **MCP agents** page of the activity bar
([Agents (MCP)](agents.md)).
