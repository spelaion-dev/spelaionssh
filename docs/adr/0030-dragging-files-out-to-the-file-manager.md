# ADR-030: Dragging a server's files out to the system's file manager goes through the local pane; FILE-3 is amended

- **Status:** Accepted
- **Date:** 2026-12-09
- **Accepted by the owner:** 2026-12-09, in chat
- **Amends:** `docs/product-spec.md` FILE-3 ("to the system's file manager")
- **Builds on:** ADR-010 (the explorer and the transfer queue), ADR-021 (two transfers per
  connection)

## Context
FILE-3 asks to upload and download "by drag and drop (from and to the system's file manager
too), by menu and between a local pane and a remote pane". SSH-54 built every part but one:

- Within the window, entries are dragged both ways between the local pane and the server's
  pane, and every drop is a job of the transfer queue (progress, pause, resume, retry, the
  "already there" question asked once).
- From the file manager onto the window: Tauri's own drop gives the dropped files' paths, and
  they are uploaded through the queue.
- **From the window onto the file manager: not built.** A server's file is not on this
  machine, and nothing within the rules lets the window hand the file manager one.

What it would take:

1. **The webview cannot do it.** An HTML5 drag carries no file a file manager takes. Tauri's
   drop handler, which the window keeps on to take the file manager's drops, turns HTML5 drag
   and drop off on Windows.
2. **A native drag is started from the window, by code of each system**: Windows'
   `DoDragDrop` with an `IDataObject`, macOS' `NSDraggingSession`, GTK's drag source. Calling
   them from Rust is `unsafe`, which the workspace forbids, so it would be a dependency's code.
   The one there is, CrabNebula's `drag` (2.1, MIT or Apache-2.0, with `tauri-plugin-drag` for
   Tauri 2), drags:
   - files that already exist, by their absolute paths, on the three systems;
   - or bytes given only when the drop asks for them, on macOS only. On Windows and Linux that
     variant gives an empty drag.

   It tells only whether the drag was dropped or cancelled, and where the pointer was: not
   where the file went. It has no virtual files (Windows' `CFSTR_FILEDESCRIPTOR` and
   `CFSTR_FILECONTENTS`, macOS' file promises). GTK has no equivalent of these. What `drag`
   does on each system is taken from its README, its docs.rs pages and its source: it was not
   tried here.
3. **The file must exist when it is dropped**, and the drag starts at once, while the button is
   held. So either:
   - the file is downloaded to a temporary folder first, which is a wait before every drag and
     a second copy;
   - or it is a virtual file the file manager fills when it is dropped. That is different code
     on each system, none of it in a dependency we have, and nothing on Linux. The file manager
     reads it at its own pace, outside the queue: no pause, resume or retry, no "already there"
     question of ours, and no progress in the transfers panel. It holds a channel of the
     server's connection outside ADR-021's count, too.
4. **Where the person dropped it is never known.** A drop onto the file manager cannot be
   turned into a job of the queue that downloads into that folder.

**Which dependencies with `unsafe` of their own are admissible.** The same rule as ADR-032
(SSH-205): the workspace's own code has no `unsafe` (ADR-001). Tauri and its official plugins
(`tauri-apps`), which the app is built on and `cargo deny` checks, are admitted, though they
use `unsafe` inside. A crate added for one feature, whose work is to call the system's `unsafe`
APIs for it, counts as `unsafe` code of the project: it needs an ADR allowing it. `drag` and
`tauri-plugin-drag` are such crates (CrabNebula's, not official Tauri plugins).

## Options
**A. Not build it, and amend FILE-3 (recommended).** Dragging a server's entry out goes through
the local pane: show it beside the server's (the button in the explorer's header), open the
folder there, and drop it there. Everything goes through the queue as it does today. Dropping
from the file manager onto the window stays. FILE-3 would read: "by drag and drop (from the
system's file manager too), by menu and between a local pane and a remote pane".

**B. Download, then drag.** An entry dropped outside the window is downloaded through the
queue to a temporary folder. Once it is done, the person drags it from the transfers panel,
where it is a file on disk, using `drag`'s file drag on the three systems. It costs:

- a new dependency and its plugin, which by the rule above needs an ADR allowing their
  `unsafe`;
- a temporary folder to clean;
- a second copy of every file;
- a drag done in two steps that does not look like a drag out.

**C. Virtual files.** Windows' `IDataObject` with `CFSTR_FILECONTENTS`, and macOS' file
promises, written for this, with nothing on Linux. It needs our own `unsafe` code, against the
workspace's rule, or a dependency that does not exist today. The transfer happens outside the
queue, as point 3 says.

**D. Drop outside the window = download to Downloads.** An entry dropped outside the window is
queued to the Downloads folder, as the menu's "Download" does, and the folder is shown in the
file manager. It needs nothing new and goes through the queue, but the file does not land where
it was dropped. That surprises the person, which is the reason not to do it.

## Decision
Option A. FILE-3 is amended as above. The local pane is how a server's files reach this
machine's folders by dragging. A drag out of the window onto anything else does nothing, and
the person is told nothing at that moment: SSH-54's drag inside the page ends where the window
ends, as any drop on a place that takes nothing. The files guide (`docs/guide/files.md`)
already says that dragging out into the file manager is not done, and that an entry dropped on
this computer's side is downloaded there.

## What the owner decides
1. Whether FILE-3 may lose "to the system's file manager" (A), or must keep it.
2. If it must keep it: B, which needs a new dependency (`drag` and `tauri-plugin-drag`, with
   `unsafe` code of their own, so an ADR allowing them) and a temporary folder, or C, which
   needs a new ADR to allow our own `unsafe` or a dependency that does not exist yet, and
   transfers outside the queue.
3. If B: whether the copy in the temporary folder is deleted when it is dropped, when the app
   closes, or when the person clears finished transfers.

## Consequences
- With A, SSH-208's follow-up item is not created. When the owner accepts, this same pull
  request changes FILE-3's text in `docs/product-spec.md`, together with this ADR's status and
  its "Accepted by the owner" line, so the spec and the ADR never disagree on `dev`.
- With B or C, an item builds it and is tried by hand on the three systems. A drag between
  windows of other programs cannot be driven by the smoke test, and macOS has no machine here.

## Revisit when
- A dependency offers virtual files, or file promises, on Windows and macOS without our own
  `unsafe` code.
- Tauri lets a window start a native drag of files itself.
- People ask for dragging out often, in reports from outside the team.
