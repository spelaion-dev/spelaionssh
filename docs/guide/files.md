# Files

Every SSH server has a built-in file explorer, with no other program to install.

## Opening a server's files

- **Beside its terminal:** **Show files** in the tab's menu, or **Show or hide the server's
  files** in the palette. The explorer opens a channel of the session's own connection, so it
  asks for nothing again. The **×** at the right end of the explorer's bar (**Hide files**)
  closes it, as **Hide files** in the tab's menu does, and the terminal gets the keys back. In a
  split tab each pane has its own explorer: the menu and the command show or hide the focused
  pane's.
- **In a tab of their own, with no terminal:** **Open files** in the server's menu in the tree.

The explorer opens in the server's **Start directory** when it has one, else in the home folder;
when the start directory cannot be opened, it says so.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/files-explorer-dark.png">
  <img src="images/files-explorer-light.png" alt="The file explorer beside a terminal" width="1280">
</picture>

## Browsing

The path bar shows where you are: type a path there, or use **Folder above**. The columns
**Name**, **Size**, **Modified** and **Permissions** sort the folder, folders first; **Hidden
files** shows the entries whose names start with a dot. The line under the list says how many
entries there are and which connection they come through. A folder of tens of thousands of
entries scrolls as one of fifty.

In a narrow pane the options of the bar are icons, and what has no room is in its **More** button
(**…**): in a split window, for one, **Hidden files**, **New folder…** or **Hide files**.

An entry's menu (right click, the menu key, Shift+F10) has **Open** (a folder), **Edit** (a
file), **Download**, **Rename…**, **Permissions…** (three or four octal digits, such as `755` or
`0644`), **Upload files…**, **Upload a folder…**, **New folder…**, **Refresh** and **Delete…**. Deleting asks first, naming what goes
and from where; a folder goes with everything in it. It cannot be undone.

| Keys, with the explorer focused | |
| --- | --- |
| ↑ ↓ Page Up Page Down Home End | select |
| Enter | open a folder |
| Backspace | the folder above |
| F2 | rename |
| Delete | delete, after its confirmation |
| F5 | refresh |
| Ctrl+U (⌘U on macOS) | upload files into the folder shown |
| Ctrl+Shift+N | new folder |
| Ctrl+. | hidden files |
| the menu key, Shift+F10 | the entry's menu |

Typing a name's first letters, with a list focused (the server's, or this computer's beside
it), selects the first entry that starts with them; the same letter again goes to the next one.

## Uploading

**Upload files…** and **Upload a folder…**, in the menu of the server's list, open the system's
dialog to choose what to upload. From a folder's menu it goes into that folder, and from any other
into the folder shown. Ctrl+U chooses files for the folder shown, also when it is empty.

Files can also be uploaded from [this computer's files](#this-computers-files-and-drag-and-drop), by
dragging them from the file manager, or by [dropping them on a
terminal](#dropping-files-on-a-terminal).

## Following the terminal

**Follow the terminal**, in the explorer's bar (the link icon where the bar is narrow), moves the
explorer to each directory the shell beside it moves to. The shell has to say where it is: until it
does, the explorer shows the line to add to its startup file (bash, zsh or sh), with **Copy**; add
it and open a new shell. Nothing is ever typed into the shell for it.

**Add to my startup file**, beside **Copy**, adds it for you, once per server. It asks first,
showing the shell (which you can switch), the file it writes (`~/.bashrc`, `~/.zshrc` or
`~/.profile`, in your home folder on the server) and the exact text: the line between two
comment lines that name SpelaionSSH. **Add** writes it through the explorer's own file channel,
as your login user: the rest of the file stays exactly as it was and keeps its permissions, and
a missing file is created. If the file already has it, nothing is written and the explorer says
so. It takes effect in the next shell you open: the explorer then follows it. A file it cannot
write (read-only, or another account's) is named in the error, and nothing of it changes. A
container's files do not offer it, and files opened as another account refuse it: the file
would be that account's.

A path selected in the terminal, on one line, can be opened from the terminal's menu: **Open in
files** shows its folder (a file is selected in it), and **Download** queues it. `~` is the home
folder, and a relative path is taken from the shell's directory. The path is only looked up by
the explorer, never typed or run; one that does not exist says "Could not find the path: …".
Pasting a whole path into the path bar goes there too.

If the connection drops, the explorer says so and offers **Connect again**; it does not
reconnect on its own.

## Dropping files on a terminal

Drag files or folders from the system's file manager onto a server's terminal to upload them to
the directory its shell is in, with no explorer open. While they are over it, the terminal shows
where they will go. Nothing is typed into the shell, and in an input group they go to that session
alone.

The shell has to say which directory it is in, as for [following the
terminal](#following-the-terminal). When it has not, the drop asks for the folder, and shows the line
to add so that the next one asks nothing. A guarded server asks first, naming the folder, and what is
already there is asked about as [in any upload](#when-a-file-already-exists). The terminal then says
what was queued, with **Show transfers**.

On the shell of a server's container or pod, they are uploaded into it. A Telnet session, a local
shell and a container of this machine have no files: dropping there uploads nothing, and says so.

## This computer's files, and drag and drop

**This computer's files**, in the explorer's bar, shows this computer's folders on the
explorer's left, starting in your home folder, with its own path bar. Drag an entry from one
side and let it go on the other side's list, or on a folder there:

- dropped on the server's side, it is **uploaded** into that folder;
- dropped on this computer's side, it is **downloaded** there.

Without dragging, an entry of this computer's side is uploaded from its menu (right click, the menu
key, Shift+F10): **Upload to …** names the folder the server's side shows, where it goes.

Files and folders from the system's file manager can be dropped on the server's side too.
Dragging out of the app into the file manager is not done. What is already there is asked once
for the whole drop, with the choices of [When a file already
exists](#when-a-file-already-exists). When a transfer the explorer queued ends, the side it went
to is listed again.

## Comparing and synchronising two folders

With this computer's files shown, **Compare the two folders…**, in the explorer's bar, compares
the folder open on each side, subfolders included. Reading a large tree takes a while: the
dialog counts the entries read, and **Cancel** stops it.

Files are compared by **size and modification time**, to the second; their contents are not
read. Two files of the same size changed within a second of each other look the same. Where a server
gives no usable times, files are compared by size alone, and the dialog says so.

**Show** chooses what is listed: all the differences, only on this computer, only on the server,
different, the same, or not compared. What is not compared says why, and is never copied,
replaced or deleted: symbolic links (never followed), names this computer cannot have or that
differ only in case, a file on one side where the other has a folder, and folders that could not
be read whole, with everything in them.

To make one side like the other:

1. Choose the direction, **To the server** or **To this computer**. The list says what would be
   done with each entry: **Create**, **Copy**, **Replace**.
2. Untick what you want left out; a folder's box leaves out everything in it.
3. Tick **Delete from … what … does not have** only if you want that. It is off each time you
   choose a direction.
4. **Synchronise**. Deleting from a server whose environment type is guarded, such as
   production, asks once more.

It runs in **Transfers**, as one job, with its progress, **Pause**, **Cancel** and **Try again**.
Each entry is looked at again just before it is touched: one that changed on either side since
the comparison is skipped, never overwritten or deleted. Deletions come last, and only when
every copy went well. **Show what was not done** lists what was skipped or failed, and **Try
again** does only what failed. A file that was being downloaded when it stopped starts again
from its beginning.

A copied file gets the original's modification time, so comparing again shows no differences. If
a server does not let the app set it, the job says so. Nothing starts by itself: the folders are
not watched, and synchronising is always one way.

## Downloads and the Transfers view

**Download** copies a file or a whole folder to the system's Downloads folder, under its name on
the server.

### When a file already exists

When something is already where a download or an upload goes, the app asks what to do, once for
everything copied together:

- **Skip what exists**;
- **Continue the partial file**, from what is already there;
- **Keep both**: the new one is saved beside it, as `report (2).pdf`;
- **Replace if newer**: only if the file being copied was modified later;
- **Replace** it.

For a folder, the answer goes for each file in it. "Replace if newer" leaves a file alone when
either side has no usable time.

Downloads and uploads run in a queue, shown in **Transfers** on the activity bar, which counts the ones in
progress. Each says where it goes, its progress and speed when they are known, and has **Pause**,
**Resume**, **Try again** after a failure, and **Cancel**. **Clear finished** removes the ones
that are done. The queue is the same in every window. A transfer whose connection was lost, or
whose server closed the file channel, says which.

## Editing a server's file in your own editor

**Edit** downloads the file and opens it in your editor; each time you save it there, it is
uploaded to the server, and the explorer says so ("… was uploaded (save 2)"). The files being
edited are listed in the explorer, each with **Stop editing**.

If the file changed on the server since you opened it, your save is not uploaded and the app
asks (**Changed on the server**): **Upload mine over it**, **Take the server's copy** (your
changes are lost), or **Decide later**, which leaves **Resolve…** in the list.

The editor is **Settings → Files → Editor**: **Local text editor**, or **A
program**, by its path (such as `C:/Program Files/Notepad++/notepad++.exe`) or a name on the
`PATH` (such as `code`). It is run with the file's path as its one argument; no shell reads it.
Windows defaults to Notepad and macOS to TextEdit. On Linux the app looks for GNOME Text Editor,
Kate, gedit, Mousepad or Xed. If none is installed, select a program in Settings.

## How the files are reached

A server's **Files** tab, or a folder's `[files]` in its file, changes how:

- **Protocol for files:** **Default (SFTP, else SCP)**; **SFTP**, which never falls back; or
  **SCP, always**. A server with no SFTP is browsed by commands and copied by SCP, and the
  line under the list says so ("without SFTP: by commands and SCP"). That mode needs the
  account's login shell to be a POSIX one.
- **Port for files:** for a server whose SFTP listens on another port than the shell's. The
  files then go on a connection of their own, through the same route and with the same
  credentials; a password you typed for the shell and did not keep is asked again. That port
  has its own host key entry.
- **Encoding of file names:** for old servers whose names are not UTF-8, such as `iso-8859-1`.
  It changes only how names are shown and typed: a file keeps its name.

A container's files are browsed through its host: see [Containers](containers.md#a-containers-files).
