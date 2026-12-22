import { type FormEvent, type KeyboardEvent, type PointerEvent, useCallback, useEffect, useId, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { useTranslation } from "react-i18next";
import type {
  CommandError,
  EditStateItem,
  FileActionItem,
  FollowSnippetItem,
  SnippetShellItem,
  UnavailableItem,
  WhenExistsItem,
} from "../bindings";
import { commands, events } from "../bindings";
import type { ConnectionKey, FilesInside } from "../connections";
import { errorText } from "../errorText";
import { downloadExists, uploadExists } from "../existsText";
import { type OwnKind, OwnTransfers } from "../transfers";
import { shownKeys } from "../keymap";
import {
  type Entry,
  joined,
  movedSelection,
  parent,
  parseMode,
  permissionsText,
  dateText,
  rowWindow,
  type Sort,
  type SortColumn,
  sizeText,
  sorted,
  validName,
  visible,
} from "../explorer";
import { resolvedPath, SNIPPET_SHELLS, textAsPath } from "../terminalPath";
import { cssPoint, type DragSource, type DropTarget, dragAction, dropTargetOf, startsDrag } from "../fileDrag";
import { draggedShare, filesSizes, localShare, pixels, shareSeparator, steppedShare } from "../filesPanel";
import { Dialog } from "./Dialog";
import { useFittingColumns } from "./fittingColumns";
import { Icon } from "./Icons";
import { CompareDialog } from "./CompareDialog";
import { LocalPane } from "./LocalPane";
import { Menu, type MenuItem } from "./Menu";
import { Splitter } from "./Splitter";
import type { PathAction } from "./TerminalView";
import { useTypeAhead } from "./typeAhead";

/** The height of a row, as `--row-h` draws it: the rows drawn are worked out from it. */
const ROW_HEIGHT = 26;

type Opened =
  | { readonly kind: "opening" }
  | {
      readonly kind: "open";
      readonly handle: number;
      readonly connection: number;
      readonly withoutSftp: boolean;
      /** The container whose files these are (SSH-97), `null` for the server's. */
      readonly container: string | null;
      /** What the container's image has no program for. */
      readonly unavailable: readonly UnavailableItem[];
    }
  | { readonly kind: "failed"; readonly error: CommandError };

type Ask =
  | { readonly kind: "newFolder" }
  | { readonly kind: "rename"; readonly entry: Entry }
  | { readonly kind: "delete"; readonly entry: Entry }
  | { readonly kind: "permissions"; readonly entry: Entry }
  /** Something is already where a transfer goes: replace it, continue it, or skip. Asked once
   *  for what one drop or one choice queues. */
  | { readonly kind: "exists"; readonly title: string; readonly text: string; readonly go: (exists: WhenExistsItem) => void };

/** What the terminal beside an explorer tells it (SSH-58, FILE-7). */
export type BesideTerminal = {
  /** The directory its shell last reported (OSC 7), `null` before it reports one. */
  readonly directory: string | null;
  /** The explorer follows that directory. */
  readonly follow: boolean;
  readonly onFollow: (follow: boolean) => void;
  /** A path selected in the terminal, to open or download, with a number of its own. */
  readonly asked: { readonly id: number; readonly action: PathAction; readonly text: string } | null;
  /** The path numbered `id` was acted on: it is not acted on again. */
  readonly onAnswered: (id: number) => void;
  /** The folder it shows, once open; `null` when it closes (SSH-150: where a drop on the
   *  terminal asks from). */
  readonly onFolder: (folder: string | null) => void;
  /** Whether this machine's list shows beside the server's (SSH-266: the panel is wider then). */
  readonly onTwoLists: (two: boolean) => void;
  /** Hides the panel, as the tab's menu's "Hide files" does (SSH-277). */
  readonly onHide: () => void;
};

/** An entry being dragged, and where the pointer is. */
type Dragging = { readonly entry: Entry; readonly x: number; readonly y: number };

/** The questions that change files on the server. */
type ChangeAsk = Exclude<Ask, { readonly kind: "exists" }>;

/** Opens the files of `connection`'s server, or of the container or pod they are `inside`. */
export function openFiles(connection: ConnectionKey, inside: FilesInside | null) {
  if (inside === null) return commands.filesOpen(connection);
  switch (inside.kind) {
    case "container":
      return commands.filesOpenContainer(connection, inside.engine, inside.name);
    case "pod":
      return commands.filesOpenPod(connection, inside.pod);
    default: {
      const unknown: never = inside;
      return unknown;
    }
  }
}

/** What names the place files are `inside`, as one value an effect can depend on. */
function insideKey(inside: FilesInside | null): string {
  if (inside === null) return "";
  switch (inside.kind) {
    case "container":
      return JSON.stringify(["container", inside.engine, inside.name]);
    case "pod":
      return JSON.stringify(["pod", inside.pod.context, inside.pod.namespace, inside.pod.pod, inside.pod.container]);
    default: {
      const unknown: never = inside;
      return unknown;
    }
  }
}

/** A server's files (SSH-53, FILE-2, ADR-010): a path bar, columns to sort by, hidden files,
 *  a selection moved by the keys, a context menu, new folder, rename, delete (asked) and
 *  permissions. It opens its own SFTP channel on the server's connection through the core, and
 *  closes it when it goes; a file's contents never pass through the page. Only the rows in view
  *  are drawn, so a folder of 50,000 entries scrolls as one of fifty. Given what they are
 *  `inside`, the files are a container's, reached through its host's engine (SSH-97, CONT-5),
 *  or a pod's container's, through its host's `kubectl` (SSH-105): what its image has no
 *  program for is turned off, and the explorer says why. */
export function FileExplorer({
  connection,
  name,
  inside = null,
  terminal = null,
  width = null,
}: {
  connection: ConnectionKey;
  name: string;
  inside?: FilesInside | null;
  /** The terminal it is beside, when it is beside one (SSH-58). */
  terminal?: BesideTerminal | null;
  /** Its width beside the terminal, in pixels (SSH-266); `null` for the default. */
  width?: number | null;
}) {
  const { t, i18n } = useTranslation("shell");
  const [opened, setOpened] = useState<Opened>({ kind: "opening" });
  const [path, setPath] = useState("/");
  const [typed, setTyped] = useState("/");
  const [entries, setEntries] = useState<readonly Entry[] | null>(null);
  const [listing, setListing] = useState(false);
  /** What went wrong last; `reconnect` when it was the server's files that could not be read,
   *  as when their connection dropped. */
  const [problem, setProblemState] = useState<{ readonly text: string; readonly reconnect: boolean } | null>(null);
  const setProblem = (text: string | null, reconnect = false) => setProblemState(text === null ? null : { text, reconnect });
  /** What was just queued, said in the status line until the next listing. */
  const [queued, setQueued] = useState<string | null>(null);
  /** The server's start directory, when it could not be opened (SSH-120): said in the status
   *  line until the person goes to another folder. */
  const [startNotOpened, setStartNotOpened] = useState<string | null>(null);
  /** The folder it opened in: where the shell started, from which a relative path is taken
   *  until the shell reports its directory (SSH-58). */
  const [startFolder, setStartFolder] = useState("/");
  /** The folder whose entries are listed. */
  const [listed, setListed] = useState<string | null>(null);
  /** A file to select once its folder is listed: a path opened from the terminal (SSH-58). */
  const [toSelect, setToSelect] = useState<{ readonly folder: string; readonly name: string } | null>(null);
  /** The files this explorer opened in the person's editor (SSH-56), by edit. */
  const [edits, setEdits] = useState<ReadonlyMap<number, { readonly name: string; readonly state: EditStateItem }>>(new Map());
  /** The edit whose conflict is being asked about. */
  const [conflict, setConflict] = useState<number | null>(null);
  useEffect(() => {
    const listening = events.editChanged.listen(({ payload }) => {
      setEdits((current) => {
        const edit = current.get(payload.id);
        if (!edit) return current;
        const next = new Map(current);
        if (payload.state.kind === "closed") next.delete(payload.id);
        else next.set(payload.id, { ...edit, state: payload.state });
        return next;
      });
      if (payload.state.kind === "conflict") setConflict((now) => now ?? payload.id);
    });
    return () => void listening.then((unlisten) => unlisten());
  }, []);
  // Every upload is said, in the status line.
  const announced = useRef(new Map<number, number>());
  useEffect(() => {
    for (const [id, edit] of edits) {
      if (edit.state.kind !== "watching") continue;
      const before = announced.current.get(id) ?? 0;
      if (edit.state.uploads > before) setQueued(t("files.editUploaded", { name: edit.name, count: String(edit.state.uploads) }));
      announced.current.set(id, edit.state.uploads);
    }
  }, [edits, t]);
  const [showHidden, setShowHidden] = useState(false);
  const [sort, setSort] = useState<Sort>({ column: "name", descending: false });
  const [selected, setSelected] = useState(0);
  const [menu, setMenu] = useState<{ readonly entry: Entry | null; readonly x: number; readonly y: number } | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [height, setHeight] = useState(400);
  /** Each try at opening the files: "Connect again" makes another. */
  const [attempt, setAttempt] = useState(0);
  const list = useRef<HTMLDivElement>(null);
  const section = useRef<HTMLElement>(null);
  const id = useId();
  /** This machine's files beside the server's (SSH-54), and the folder they show. */
  const [localShown, setLocalShown] = useState(false);
  /** The folder this computer's pane shows, once it has one. */
  const [localFolder, setLocalFolder] = useState<string | null>(null);
  /** The two folders being compared, as they were when it was asked. */
  const [comparing, setComparing] = useState<{ readonly local: string; readonly remote: string } | null>(null);
  // This machine's list and the server's share the panel (SSH-266): half each until the person
  // drags the splitter between them; the share is the window's, kept with its layout.
  const sides = useRef<HTMLDivElement>(null);
  const [sidesRoom, setSidesRoom] = useState<{ readonly width: number; readonly splitter: number; readonly minList: number } | null>(null);
  const sizes = useSyncExternalStore(filesSizes.subscribe, filesSizes.get);
  const [sharing, setSharing] = useState<number | null>(null);
  const sharePressed = useRef(0.5);
  const shareMoving = useRef<number | null>(null);
  const columns = useFittingColumns(list, 3);
  /** Bumped when a download into the local pane ends: it lists its folder again. */
  const [localReload, setLocalReload] = useState(0);
  const [dragging, setDragging] = useState<Dragging | null>(null);
  /** Where a drag (the pointer's, or files from the system) would drop now. */
  const [over, setOver] = useState<DropTarget | null>(null);
  /** The transfers this explorer queued: when an upload ends the server's folder is listed
   *  again, when a download ends the local pane's, and both when a synchronisation stops. */
  const [ours] = useState(() => new OwnTransfers());

  // Its own channel, for as long as it is open.
  useEffect(() => {
    let handle: number | null = null;
    let gone = false;
    setOpened({ kind: "opening" });
    setProblem(null);
    const opening = openFiles(connection, inside);
    void opening.then((result) => {
      if (result.status === "ok") {
        handle = result.data.handle;
        if (gone) {
          void commands.filesClose(handle);
          return;
        }
        setOpened({
          kind: "open",
          handle: result.data.handle,
          connection: result.data.connection,
          withoutSftp: result.data.withoutSftp,
          container: result.data.container,
          unavailable: result.data.unavailable,
        });
        setPath(result.data.home);
        setTyped(result.data.home);
        setStartFolder(result.data.home);
        setStartNotOpened(result.data.startNotOpened);
      } else {
        setOpened({ kind: "failed", error: result.error });
      }
    });
    return () => {
      gone = true;
      if (handle !== null) void commands.filesClose(handle);
    };
    // The place by what names it: a new object with the same names is the same files.
  }, [connection, insideKey(inside), attempt]);

  const handle = opened.kind === "open" ? opened.handle : null;
  /** The program the container's image lacks for `action`, or `null` when it can be done. */
  const lacking = (action: FileActionItem): string | null =>
    (opened.kind === "open" ? opened.unavailable.find((item) => item.action === action)?.program : undefined) ?? null;
  /** Editing downloads the file, and uploads it on each save. */
  const lackingForEdit = lacking("download") ?? lacking("upload");
  const lackingPrograms = opened.kind === "open" ? [...new Set(opened.unavailable.map((item) => item.program))] : [];
  /** Lists `folder` again; `keepStatus` leaves what the status line says (a queued transfer). */
  const reload = useCallback(
    async (folder: string, keepStatus = false) => {
      if (handle === null) return;
      setListing(true);
      const result = await commands.filesList(handle, folder);
      setListing(false);
      if (result.status === "ok") {
        setEntries(result.data);
        setListed(folder);
        setProblem(null);
        if (!keepStatus) setQueued(null);
      } else {
        setProblem(errorText(t, "listFiles", result.error), true);
      }
    },
    [handle, t],
  );
  useEffect(() => {
    void reload(path);
    setSelected(0);
    setScrollTop(0);
    list.current?.scrollTo({ top: 0 });
  }, [path, reload]);
  const pathNow = useRef(path);
  pathNow.current = path;
  const onFolder = terminal?.onFolder;
  const shownFolder = opened.kind === "open" ? path : null;
  useEffect(() => onFolder?.(shownFolder), [onFolder, shownFolder]);
  useEffect(() => () => onFolder?.(null), [onFolder]);
  /** Lists again what a transfer of this explorer changed; `null`: nothing yet. */
  const listAgain = (kind: OwnKind | null) => {
    switch (kind) {
      case null:
        return;
      case "sync":
        void reload(pathNow.current, true);
        setLocalReload((n) => n + 1);
        return;
      case "upload":
        void reload(pathNow.current, true);
        return;
      case "download":
        setLocalReload((n) => n + 1);
        return;
      default: {
        const unknown: never = kind;
        return unknown;
      }
    }
  };
  const listAgainNow = useRef(listAgain);
  listAgainNow.current = listAgain;
  useEffect(() => {
    const listening = events.transferChanged.listen(({ payload }) => listAgainNow.current(ours.changed(payload.id, payload.state)));
    return () => void listening.then((unlisten) => unlisten());
  }, [ours]);

  useEffect(() => {
    const element = list.current;
    if (!element) return;
    const observer = new ResizeObserver(() => setHeight(element.clientHeight));
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const rows = useMemo(() => sorted(visible(entries ?? [], showHidden), sort, i18n.language), [entries, showHidden, sort, i18n.language]);
  const drawn = rowWindow(rows.length, ROW_HEIGHT, scrollTop, height);
  const current = rows[selected];

  const go = (folder: string) => {
    setStartNotOpened(null);
    setPath(folder);
    setTyped(folder);
  };
  const open = async (entry: Entry) => {
    if (handle === null || !entry.readable) return;
    const target = joined(path, entry.name);
    if (entry.kind === "folder") go(target);
    else if (entry.kind === "link") {
      const result = await commands.filesIsFolder(handle, target);
      if (result.status === "ok" && result.data) go(target);
    }
  };
  const act = async (run: () => Promise<{ status: "ok" } | { status: "error"; error: CommandError }>) => {
    const result = await run();
    if (result.status === "error") setProblem(errorText(t, "changeFiles", result.error));
    else setProblem(null);
    setAsk(null);
    await reload(path);
    list.current?.focus();
  };
  /** Downloads an entry to the Downloads folder, through the core's queue (SSH-55): asked
   *  first when something is there already. */
  /** "Edit": the file in the person's own editor, uploaded on each save (SSH-56). */
  const edit = async (entry: Entry) => {
    if (handle === null || !entry.readable || entry.kind !== "file" || lackingForEdit !== null) return;
    setQueued(t("files.editOpening", { name: entry.name }));
    const result = await commands.editOpen(handle, joined(path, entry.name));
    if (result.status === "error") {
      setQueued(null);
      setProblem(errorText(t, "edit", result.error));
      return;
    }
    const id = result.data.id;
    setEdits((current) => {
      if (current.has(id)) return current;
      return new Map(current).set(id, { name: entry.name, state: { kind: "watching", uploads: 0 } });
    });
    setQueued(t("files.editOpened", { name: entry.name }));
  };
  const download = async (entry: Entry) => {
    if (!canDownload(entry)) return;
    await downloadPath(joined(path, entry.name), entry.name, null);
  };
  /** Downloads the server's `remote`, named `name`, into the local `folder` (the Downloads
   *  folder when `null`), through the core's queue (SSH-55, SSH-54): asked first when
   *  something is there already. */
  const downloadPath = async (remote: string, name: string, folder: string | null) => {
    if (handle === null || lacking("download") !== null) return;
    const place = await commands.downloadPlace(remote, folder);
    if (place.status === "error") {
      setProblem(errorText(t, "download", place.error));
      return;
    }
    const local = place.data.local;
    const go = (exists: WhenExistsItem) => void queueDownload(remote, name, exists, local, folder);
    if (place.data.exists) setAsk({ kind: "exists", ...downloadExists(t, name, local), go });
    else go("replace");
  };
  const queueDownload = async (remote: string, name: string, exists: WhenExistsItem, local: string, folder: string | null) => {
    if (handle === null) return;
    setAsk(null);
    const result = await commands.transferDownload(handle, remote, exists, folder);
    if (result.status === "error") setProblem(errorText(t, "download", result.error));
    else {
      listAgainNow.current(ours.queued(result.data, "download"));
      setProblem(null);
      setQueued(t("files.queued", { name, local }));
    }
    list.current?.focus();
  };
  /** A path selected in the terminal or pasted in the path bar (SSH-58, FILE-7), found through
   *  the file client and nothing else: a relative one from the directory the shell last
   *  reported. A folder opens; a file opens its folder, selected, or downloads through the
   *  queue. One that does not exist says so. */
  const reach = async (text: string, action: PathAction) => {
    const written = textAsPath(text);
    if (handle === null || written === null) return;
    const target = resolvedPath(written, terminal?.directory ?? null, startFolder);
    setQueued(t("files.finding", { path: target }));
    const result = await commands.filesLocate(handle, target);
    setQueued(null);
    if (result.status === "error") {
      setProblem(errorText(t, "findPath", result.error));
      return;
    }
    setProblem(null);
    const found = result.data;
    const folder = found.kind === "folder" ? found.path : parent(found.path);
    const fileName = found.path.slice(found.path.lastIndexOf("/") + 1);
    switch (action) {
      case "download":
        if (found.kind !== "file" && found.kind !== "folder") setProblem(t("files.notDownloadable", { path: found.path }));
        // A container whose image cannot copy files out says so, as its Download does.
        else if (lacking("download") !== null) setProblem(t("files.lacks", { program: lacking("download") ?? "" }));
        else await downloadPath(found.path, fileName, null);
        return;
      case "open":
        if (found.kind !== "folder") {
          if (fileName.startsWith(".")) setShowHidden(true);
          setToSelect({ folder, name: fileName });
        }
        go(folder);
        return;
      default: {
        const unknown: never = action;
        return unknown;
      }
    }
  };
  /** Uploads the local files and folders `locals` into the server's `folder` (SSH-54), through
   *  the queue: asked once first when any is there already. */
  const upload = async (locals: readonly string[], folder: string) => {
    if (handle === null || locals.length === 0 || lacking("upload") !== null) return;
    const places: { readonly local: string; readonly remote: string; readonly exists: boolean }[] = [];
    for (const local of locals) {
      const place = await commands.uploadPlace(handle, local, folder);
      if (place.status === "error") {
        setProblem(errorText(t, "upload", place.error));
        return;
      }
      places.push({ local, ...place.data });
    }
    const there = uploadExists(t, places, folder);
    const go = (exists: WhenExistsItem) => void queueUploads(places, folder, exists);
    if (there === null) go("replace");
    else setAsk({ kind: "exists", ...there, go });
  };
  const queueUploads = async (places: readonly { readonly local: string; readonly remote: string }[], folder: string, exists: WhenExistsItem) => {
    if (handle === null) return;
    setAsk(null);
    for (const place of places) {
      const result = await commands.transferUpload(handle, place.local, folder, exists);
      if (result.status === "error") {
        setProblem(errorText(t, "upload", result.error));
        return;
      }
      listAgainNow.current(ours.queued(result.data, "upload"));
    }
    setProblem(null);
    setQueued(
      places.length === 1
        ? t("files.uploadQueued", { remote: places[0]?.remote ?? "" })
        : t("files.uploadQueuedMany", { count: String(places.length), folder }),
    );
    list.current?.focus();
  };
  /** Uploads what the person chooses in the system's dialog, some files or one folder, into the
   *  server's `folder` (SSH-357). */
  const uploadChosen = async (what: "files" | "folder", folder: string) => {
    if (handle === null || lacking("upload") !== null) return;
    const chosen = await commands.browseToUpload(what === "folder");
    if (chosen.status === "error") setProblem(errorText(t, "upload", chosen.error));
    else await upload(chosen.data, folder);
  };
  /** What a drop of `source` on `target` does: an upload or a download, into a folder row's
   *  folder when it lands on one. */
  const dropped = async (source: DragSource, target: DropTarget) => {
    const action = dragAction(source.side, target.side);
    switch (action) {
      case "upload": {
        const local = await commands.localJoin(source.folder, source.name);
        if (local.status === "ok") await upload([local.data], target.name === null ? target.folder : joined(target.folder, target.name));
        return;
      }
      case "download": {
        const into = target.name === null ? null : await commands.localJoin(target.folder, target.name);
        const folder = into === null ? target.folder : into.status === "ok" ? into.data : null;
        if (folder !== null) await downloadPath(joined(source.folder, source.name), source.name, folder);
        return;
      }
      case null:
        return;
      default: {
        const unknown: never = action;
        return unknown;
      }
    }
  };
  // The shell's directory, followed when the person asks (FILE-7): each report moves it.
  const following = terminal?.follow === true ? terminal.directory : null;
  useEffect(() => {
    if (handle !== null && following !== null) go(following);
  }, [handle, following]);
  // A path chosen in the terminal's menu, once the files are open: acted on once.
  const asked = terminal?.asked ?? null;
  const answered = terminal?.onAnswered;
  const lastAsked = useRef(0);
  useEffect(() => {
    if (handle === null || asked === null || asked.id === lastAsked.current) return;
    lastAsked.current = asked.id;
    answered?.(asked.id);
    void reach(asked.text, asked.action);
  }, [handle, asked, answered]);
  // The file opened from the terminal, selected once its folder is listed.
  useEffect(() => {
    if (toSelect === null || listing || listed !== toSelect.folder) return;
    const index = rows.findIndex((entry) => entry.name === toSelect.name);
    if (index >= 0) select(index);
    setToSelect(null);
  }, [toSelect, listing, listed, rows]);

  /** Whether `target` is a drop this explorer takes now. */
  const takes = (target: DropTarget | null, from: DragSource["side"] | "system"): target is DropTarget => {
    if (target === null) return false;
    if (from === "system") return target.side === "remote" && lacking("upload") === null;
    const action = dragAction(from, target.side);
    return action === "upload" ? lacking("upload") === null : action === "download";
  };
  /** A row was pressed: past a few pixels it is dragged, and where it is let go decides. */
  const beginDrag = (source: DragSource, entry: Entry, event: PointerEvent) => {
    const start = { x: event.clientX, y: event.clientY };
    let moved = false;
    const at = (x: number, y: number): DropTarget | null => {
      const element = document.elementFromPoint(x, y);
      return element !== null && section.current?.contains(element) ? dropTargetOf(element) : null;
    };
    const move = (next: globalThis.PointerEvent) => {
      if (!moved && !startsDrag(next.clientX - start.x, next.clientY - start.y)) return;
      moved = true;
      setDragging({ entry, x: next.clientX, y: next.clientY });
      const target = at(next.clientX, next.clientY);
      setOver(takes(target, source.side) ? target : null);
    };
    const up = (last: globalThis.PointerEvent) => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      setDragging(null);
      setOver(null);
      if (!moved) return;
      const target = at(last.clientX, last.clientY);
      if (takes(target, source.side)) void dropped(source, target);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };
  // Files dragged from the system's file manager: Tauri's drop gives their paths (SSH-54).
  const fromSystem = useRef<(paths: readonly string[] | null, position: { readonly x: number; readonly y: number } | null) => void>(() => {});
  fromSystem.current = (paths, position) => {
    if (position === null) {
      setOver(null);
      return;
    }
    const point = cssPoint(position, window.devicePixelRatio);
    const element = document.elementFromPoint(point.x, point.y);
    const target = element !== null && section.current?.contains(element) ? dropTargetOf(element) : null;
    if (paths === null) {
      setOver(takes(target, "system") ? target : null);
      return;
    }
    setOver(null);
    if (takes(target, "system")) void upload(paths, target.name === null ? target.folder : joined(target.folder, target.name));
  };
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let gone = false;
    void getCurrentWebviewWindow()
      .onDragDropEvent(({ payload }) => {
        switch (payload.type) {
          case "enter":
          case "over":
            fromSystem.current(null, payload.position);
            return;
          case "drop":
            fromSystem.current(payload.paths, payload.position);
            return;
          case "leave":
            fromSystem.current(null, null);
            return;
          default: {
            const unknown: never = payload;
            return unknown;
          }
        }
      })
      .then((stop) => {
        if (gone) stop();
        else unlisten = stop;
      });
    return () => {
      gone = true;
      unlisten?.();
    };
  }, []);
  const sortBy = (column: SortColumn) =>
    setSort((now) => ({ column, descending: now.column === column ? !now.descending : false }));

  const select = (index: number) => {
    setSelected(index);
    const element = list.current;
    if (!element) return;
    const top = index * ROW_HEIGHT;
    if (top < element.scrollTop) element.scrollTop = top;
    else if (top + ROW_HEIGHT > element.scrollTop + element.clientHeight) element.scrollTop = top + ROW_HEIGHT - element.clientHeight;
  };
  const typeAhead = useTypeAhead(rows, (entry) => entry.name, selected, select);
  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (typeAhead(event)) return;
    const page = Math.max(1, Math.floor(height / ROW_HEIGHT) - 1);
    const moved = movedSelection(event.key, selected, rows.length, page);
    if (moved !== null) {
      event.preventDefault();
      select(moved);
      return;
    }
    if (event.key === "Enter" && current) {
      event.preventDefault();
      void open(current);
    } else if (event.key === "Backspace") {
      event.preventDefault();
      go(parent(path));
    } else if (event.key === "F2" && current?.readable && lacking("rename") === null) {
      event.preventDefault();
      setAsk({ kind: "rename", entry: current });
    } else if (event.key === "Delete" && current?.readable && lacking("delete") === null) {
      event.preventDefault();
      setAsk({ kind: "delete", entry: current });
    } else if (event.key === "F4" && current?.kind === "file" && lackingForEdit === null) {
      event.preventDefault();
      void edit(current);
    } else if (event.key === "F5") {
      event.preventDefault();
      void reload(path);
    } else if ((event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey)) && current) {
      event.preventDefault();
      const row = list.current?.querySelector(`[data-row="${selected}"]`)?.getBoundingClientRect();
      setMenu({ entry: current, x: row ? row.left + 24 : 0, y: row ? row.bottom : 0 });
    } else if (event.key.toLowerCase() === "n" && (event.ctrlKey || event.metaKey) && event.shiftKey && lacking("makeFolder") === null) {
      event.preventDefault();
      setAsk({ kind: "newFolder" });
    } else if (event.key.toLowerCase() === "u" && (event.ctrlKey || event.metaKey) && !event.shiftKey && !event.altKey) {
      event.preventDefault();
      void uploadChosen("files", path);
    } else if (event.key === "." && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      setShowHidden((now) => !now);
    }
  };

  const cannotUpload = handle === null || lacking("upload") !== null;
  /** Where the menu of `entry` uploads: into it when it is a folder, else into the one shown. */
  const uploadsInto = (entry: Entry | null) => (entry?.kind === "folder" && entry.readable ? joined(path, entry.name) : path);
  const menuItems = (entry: Entry | null): MenuItem[] => [
    ...(entry
      ? [
          { id: "open", label: t("files.open"), disabled: !entry.readable || entry.kind === "file" || entry.kind === "other", onSelect: () => void open(entry) },
          { id: "edit", label: t("files.edit"), disabled: !entry.readable || entry.kind !== "file" || lackingForEdit !== null, onSelect: () => void edit(entry) },
          {
            id: "download",
            label: t("files.download"),
            disabled: !canDownload(entry) || lacking("download") !== null,
            onSelect: () => void download(entry),
          },
          { id: "rename", label: t("files.rename"), disabled: !entry.readable || lacking("rename") !== null, onSelect: () => setAsk({ kind: "rename", entry }) },
          {
            id: "permissions",
            label: t("files.permissions"),
            disabled: !entry.readable || lacking("permissions") !== null,
            onSelect: () => setAsk({ kind: "permissions", entry }),
          },
        ]
      : []),
    { id: "uploadFiles", label: t("files.uploadFiles"), disabled: cannotUpload, onSelect: () => void uploadChosen("files", uploadsInto(entry)) },
    { id: "uploadFolder", label: t("files.uploadFolder"), disabled: cannotUpload, onSelect: () => void uploadChosen("folder", uploadsInto(entry)) },
    { id: "newFolder", label: t("files.newFolder"), disabled: lacking("makeFolder") !== null, onSelect: () => setAsk({ kind: "newFolder" }) },
    { id: "refresh", label: t("files.refresh"), onSelect: () => void reload(path) },
    ...(entry
      ? [{ id: "delete", label: t("files.delete"), danger: true, disabled: !entry.readable || lacking("delete") !== null, onSelect: () => setAsk({ kind: "delete", entry }) }]
      : []),
  ];

  const onTwoLists = terminal?.onTwoLists;
  useEffect(() => {
    onTwoLists?.(localShown);
  }, [onTwoLists, localShown]);
  useEffect(() => {
    const element = sides.current;
    if (!element) return;
    const measure = () => {
      const style = getComputedStyle(element);
      setSidesRoom({
        width: element.clientWidth,
        splitter: pixels(style.getPropertyValue("--space-sm")),
        minList: pixels(style.getPropertyValue("--files-list-min-w")),
      });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  const share = sidesRoom ? (sharing ?? localShare(sizes.localShare, sidesRoom.width, sidesRoom.splitter, sidesRoom.minList)) : 0.5;
  const remoteShare = 1 - share;
  const keepShare = (next: number | null) => filesSizes.set({ ...filesSizes.get(), localShare: next });

  const header = (column: SortColumn, label: string) => (
    <button
      type="button"
      className="files-header-cell"
      aria-sort={sort.column === column ? (sort.descending ? "descending" : "ascending") : undefined}
      onClick={() => sortBy(column)}
    >
      {label}
      {sort.column === column && <Icon name={sort.descending ? "moveDown" : "moveUp"} />}
    </button>
  );

  return (
    <section ref={section} className="files" aria-label={t("files.label", { name })} style={width === null ? undefined : { width }}>
      <form
        className="files-bar"
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          void reach(typed.trim() === "" ? "/" : typed, "open");
        }}
      >
        <button type="button" className="icon-button" aria-label={t("files.up")} title={t("files.up")} onClick={() => go(parent(path))}>
          <Icon name="moveUp" />
        </button>
        <input
          className="input input-code files-path"
          aria-label={t("files.path")}
          value={typed}
          spellCheck={false}
          onChange={(event) => setTyped(event.target.value)}
          onPaste={(event) => {
            // A path pasted over the whole field is gone to at once (SSH-58); pasted into part
            // of it, it is only text.
            const field = event.currentTarget;
            const whole = field.selectionStart === 0 && field.selectionEnd === field.value.length;
            const pasted = textAsPath(event.clipboardData.getData("text/plain"));
            if (!whole || pasted === null) return;
            event.preventDefault();
            setTyped(pasted);
            void reach(pasted, "open");
          }}
        />
        <label className="check-field files-hidden">
          <input type="checkbox" className="checkbox" checked={showHidden} onChange={(event) => setShowHidden(event.target.checked)} />
          <span>{t("files.hidden")}</span>
        </label>
        {terminal && (
          <label className="check-field files-follow">
            <input type="checkbox" className="checkbox" checked={terminal.follow} onChange={(event) => terminal.onFollow(event.target.checked)} />
            <span>{t("files.follow")}</span>
          </label>
        )}
        <button
          type="button"
          className="icon-button"
          aria-label={t("files.newFolder")}
          title={lacking("makeFolder") === null ? t("files.newFolder") : t("files.lacks", { program: lacking("makeFolder") ?? "" })}
          disabled={lacking("makeFolder") !== null}
          onClick={() => setAsk({ kind: "newFolder" })}
        >
          <Icon name="add" />
        </button>
        <button
          type="button"
          className="icon-button"
          aria-label={t("files.localToggle")}
          aria-pressed={localShown}
          title={t("files.localToggle")}
          onClick={() => setLocalShown((now) => !now)}
        >
          <Icon name="connections" />
        </button>
        {localShown && (
          <button
            type="button"
            className="icon-button"
            aria-label={t("files.compare")}
            title={t("files.compare")}
            disabled={handle === null || localFolder === null}
            onClick={() => {
              if (localFolder !== null) setComparing({ local: localFolder, remote: path });
            }}
          >
            <Icon name="compare" />
          </button>
        )}
        {terminal && (
          <button
            type="button"
            className="icon-button"
            aria-label={t("tabs.hideFiles")}
            title={shownKeys("toggle_files") === "" ? t("tabs.hideFiles") : t("withShortcut", { label: t("tabs.hideFiles"), shortcut: shownKeys("toggle_files") })}
            onClick={terminal.onHide}
          >
            <Icon name="close" />
          </button>
        )}
      </form>
      {lackingPrograms.length > 0 && (
        <p className="files-note" role="note">
          <Icon name="info" />
          <span>{t("files.containerLacks", { programs: lackingPrograms.join(", ") })}</span>
        </p>
      )}
      {terminal?.follow && terminal.directory === null && (
        <FollowSnippet
          text={t("files.followWaiting")}
          handle={opened.kind === "open" && opened.container === null ? opened.handle : null}
        />
      )}
      {problem !== null && (
        <div className="files-problem" role="alert">
          <Icon name="error" />
          <span>{problem.text}</span>
          {/* A connection that dropped is opened again only when the person asks. */}
          {problem.reconnect && (
            <button type="button" className="button" onClick={() => setAttempt((n) => n + 1)}>
              {t("files.connectAgain")}
            </button>
          )}
        </div>
      )}
      {edits.size > 0 && (
        <ul className="files-edits" aria-label={t("files.edits")}>
          {[...edits].map(([id, item]) => (
            <li key={id} className={item.state.kind === "conflict" || item.state.kind === "failed" ? "files-edit files-edit-trouble" : "files-edit"}>
              <Icon name={item.state.kind === "conflict" || item.state.kind === "failed" ? "error" : "file"} />
              <span>{t(editText(item.state).key, { name: item.name, ...editText(item.state).values })}</span>
              {item.state.kind === "conflict" && (
                <button type="button" className="button" onClick={() => setConflict(id)}>
                  {t("files.editResolve")}
                </button>
              )}
              <button type="button" className="button" onClick={() => void commands.editClose(id)}>
                {t("files.editStop")}
              </button>
            </li>
          ))}
        </ul>
      )}
      <div className="files-sides" ref={sides}>
      {localShown && (
        <LocalPane
          reload={localReload}
          share={share}
          dropFolder={over?.side === "local" ? (over.name ?? "") : null}
          onDragStart={(source, entry, event) => beginDrag(source, entry, event)}
          onFolder={setLocalFolder}
          uploadsTo={path}
          cannotUpload={cannotUpload}
          onUpload={(source) => void dropped(source, { side: "remote", folder: path, name: null })}
        />
      )}
      {localShown && sidesRoom && (
        <Splitter
          direction="row"
          className="files-sides-splitter"
          label={t("files.sidesSplitter")}
          value={shareSeparator(share, sidesRoom.width, sidesRoom.splitter, sidesRoom.minList)}
          onStart={() => {
            sharePressed.current = share;
            shareMoving.current = null;
          }}
          onMove={(moved) => {
            shareMoving.current = draggedShare(sharePressed.current, moved, sidesRoom.width, sidesRoom.splitter, sidesRoom.minList);
            setSharing(shareMoving.current);
          }}
          onEnd={() => {
            if (shareMoving.current !== null) keepShare(shareMoving.current);
            shareMoving.current = null;
            setSharing(null);
          }}
          onStep={(step) => keepShare(steppedShare(share, step, sidesRoom.width, sidesRoom.splitter, sidesRoom.minList))}
          onReset={() => keepShare(null)}
        />
      )}
      {/* Its share of the room beside this machine's list: data, not a size of the design. */}
      <div className="files-remote" data-columns={columns} style={localShown ? { flexGrow: remoteShare } : undefined}>
      <div className="files-header" role="presentation">
        {header("name", t("files.name"))}
        {header("size", t("files.size"))}
        {header("modified", t("files.modified"))}
        {header("permissions", t("files.permissionsColumn"))}
      </div>
      <div
        ref={list}
        className={over?.side === "remote" && over.name === null ? "files-list files-drop-target" : "files-list"}
        data-drop="remote"
        data-folder={path}
        role="listbox"
        tabIndex={0}
        aria-label={t("files.entries", { path })}
        aria-activedescendant={current ? `${id}-row-${selected}` : undefined}
        onKeyDown={onKey}
        onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}
        onContextMenu={(event) => {
          event.preventDefault();
          setMenu({ entry: null, x: event.clientX, y: event.clientY });
        }}
      >
        {entries !== null && rows.length === 0 && !listing && (
          <p className="files-empty">{entries.length > 0 ? t("files.onlyHidden") : t("files.empty")}</p>
        )}
        <div className="files-rows" style={{ height: rows.length * ROW_HEIGHT }}>
          {rows.slice(drawn.first, drawn.last).map((entry, offset) => {
            const index = drawn.first + offset;
            const folder = entry.kind === "folder" && entry.readable;
            const classes = ["files-row"];
            if (index === selected) classes.push("files-row-selected");
            if (folder && over?.side === "remote" && over.name === entry.name) classes.push("files-drop-target");
            return (
              <div
                key={entry.name}
                id={`${id}-row-${index}`}
                data-row={index}
                role="option"
                aria-selected={index === selected}
                className={classes.join(" ")}
                style={{ top: index * ROW_HEIGHT }}
                {...(folder ? { "data-drop": "remote", "data-folder": path, "data-name": entry.name } : {})}
                onPointerDown={(event) => {
                  if (event.button !== 0 || !canDownload(entry) || lacking("download") !== null) return;
                  beginDrag({ side: "remote", folder: path, name: entry.name }, entry, event);
                }}
                onClick={() => select(index)}
                onDoubleClick={() => void open(entry)}
                onContextMenu={(event) => {
                  event.preventDefault();
                  event.stopPropagation();
                  select(index);
                  setMenu({ entry, x: event.clientX, y: event.clientY });
                }}
              >
                <span className="files-name">
                  <Icon name={entry.kind === "folder" ? "folder" : entry.kind === "link" ? "link" : "file"} />
                  <span>{entry.name}</span>
                </span>
                <span className="files-size">{entry.kind === "folder" ? "" : sizeText(entry.size, i18n.language)}</span>
                <span className="files-date">{dateText(entry.modified, i18n.language)}</span>
                <span className="files-mode">{permissionsText(entry.permissions)}</span>
              </div>
            );
          })}
        </div>
      </div>
      </div>
      </div>
      {dragging && (
        <div className="files-drag" style={{ left: dragging.x, top: dragging.y }} aria-hidden="true">
          <Icon name={dragging.entry.kind === "folder" ? "folder" : "file"} />
          <span>{dragging.entry.name}</span>
        </div>
      )}
      {opened.kind === "failed" ? (
        <div className="files-status files-status-trouble" role="alert">
          <Icon name="error" />
          <span>{errorText(t, "openFiles", opened.error)}</span>
          <button type="button" className="button" onClick={() => setAttempt((n) => n + 1)}>
            {t("files.connectAgain")}
          </button>
        </div>
      ) : (
        <p className="files-status" role="status">
          {opened.kind === "opening"
            ? t("files.opening")
            : listing
              ? t("files.listing", { path })
              : queued !== null
                ? queued
                : startNotOpened !== null
                  ? t("files.startNotOpened", { directory: startNotOpened })
                  : opened.container !== null
                    ? t("files.countInContainer", {
                      count: rows.length.toLocaleString(i18n.language),
                      container: opened.container,
                      connection: String(opened.connection),
                    })
                    : t(opened.withoutSftp ? "files.countWithoutSftp" : "files.count", {
                      count: rows.length.toLocaleString(i18n.language),
                      connection: String(opened.connection),
                    })}
        </p>
      )}
      {menu && (
        <Menu
          x={menu.x}
          y={menu.y}
          label={menu.entry ? t("files.actions", { name: menu.entry.name }) : t("files.folderActions")}
          items={menuItems(menu.entry)}
          onClose={() => setMenu(null)}
        />
      )}
      {conflict !== null && edits.get(conflict)?.state.kind === "conflict" && (
        <Dialog title={t("files.conflictTitle")} size="md" onCancel={() => setConflict(null)}>
          <p className="dialog-text">{t("files.conflictBody", { name: edits.get(conflict)?.name ?? "" })}</p>
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={() => setConflict(null)}>
              {t("files.conflictLater")}
            </button>
            <button
              type="button"
              className="button"
              onClick={() => {
                const id = conflict;
                setConflict(null);
                void commands.editResolve(id, "takeServers");
              }}
            >
              {t("files.conflictTake")}
            </button>
            <button
              type="button"
              className="button button-danger"
              onClick={() => {
                const id = conflict;
                setConflict(null);
                void commands.editResolve(id, "overwrite");
              }}
            >
              {t("files.conflictOverwrite")}
            </button>
          </div>
        </Dialog>
      )}
      {comparing !== null && handle !== null && (
        <CompareDialog
          handle={handle}
          local={comparing.local}
          remote={comparing.remote}
          server={name}
          onClose={() => setComparing(null)}
          onQueued={(transfer) => {
            listAgainNow.current(ours.queued(transfer, "sync"));
            setComparing(null);
            setProblem(null);
            setQueued(t("compare.queued"));
          }}
        />
      )}
      {ask && handle !== null && ask.kind === "exists" && <ExistsDialog title={ask.title} text={ask.text} onCancel={() => setAsk(null)} onChoose={ask.go} />}
      {ask && handle !== null && ask.kind !== "exists" && <AskDialog ask={ask} path={path} handle={handle} onCancel={() => setAsk(null)} onDone={act} />}
    </section>
  );
}

/** An edit's state as a sentence (SSH-56), with the file's name added by the caller. */
function editText(state: EditStateItem): { readonly key: string; readonly values: Readonly<Record<string, string>> } {
  switch (state.kind) {
    case "downloading":
      return { key: "files.editState.downloading", values: {} };
    case "watching":
      return state.uploads === 0
        ? { key: "files.editState.watching", values: {} }
        : { key: "files.editState.uploaded", values: { count: String(state.uploads) } };
    case "uploading":
      return { key: "files.editState.uploading", values: {} };
    case "conflict":
      return { key: "files.editState.conflict", values: {} };
    case "failed":
      return { key: "files.editState.failed", values: { message: state.message } };
    case "closed":
      return { key: "files.editState.closed", values: {} };
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** The follow-the-terminal snippet of `shell`, its startup file and what adding it appends, as
 *  the core has them; `null` until the core answers. */
function useFollowSnippet(shell: SnippetShellItem): FollowSnippetItem | null {
  const [info, setInfo] = useState<{ readonly shell: SnippetShellItem; readonly item: FollowSnippetItem } | null>(null);
  useEffect(() => {
    let current = true;
    void commands.followSnippet(shell).then((item) => {
      if (current) setInfo({ shell, item });
    });
    return () => {
      current = false;
    };
  }, [shell]);
  return info !== null && info.shell === shell ? info.item : null;
}

/** What adding the snippet to the startup file said, under the snippet (SSH-279). */
type Added =
  | { readonly kind: "none" }
  | { readonly kind: "added"; readonly file: string }
  | { readonly kind: "alreadyThere"; readonly file: string };

/** Following the terminal, before its shell has said where it is: what to add to the shell's
 *  startup file so that it does (OSC 7), for the shell the person picks, a button that copies
 *  it and, with the explorer's `handle` (a server's own files), one that adds it to the startup
 *  file over the file channel once the person confirms (SSH-279). Nothing is sent to the shell. */
export function FollowSnippet({ text: about, handle = null }: { text: string; handle?: number | null }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [shell, setShell] = useState<SnippetShellItem>("bash");
  const [copied, setCopied] = useState(false);
  const [adding, setAdding] = useState(false);
  const [added, setAdded] = useState<Added>({ kind: "none" });
  const info = useFollowSnippet(shell);
  const text = info?.snippet ?? "";
  return (
    <div className="files-snippet">
      <p className="files-snippet-text">{about}</p>
      <div className="files-snippet-bar">
        <label htmlFor={`${id}-shell`}>{t("files.snippetShell")}</label>
        <ShellChoice id={`${id}-shell`} shell={shell} onShell={(each) => {
          setShell(each);
          setCopied(false);
        }} />
        <button
          type="button"
          className="button"
          disabled={info === null}
          onClick={() => {
            void navigator.clipboard.writeText(text).then(
              () => setCopied(true),
              () => setCopied(false),
            );
          }}
        >
          {t("files.snippetCopy")}
        </button>
        {handle !== null && (
          <button type="button" className="button" onClick={() => setAdding(true)}>
            {t("files.snippetAdd")}
          </button>
        )}
        <span role="status">{copied ? t("files.snippetCopied") : ""}</span>
      </div>
      <pre className="files-snippet-code" aria-label={t("files.snippetLabel", { shell })}>
        {text}
      </pre>
      <AddedText added={added} />
      {adding && handle !== null && (
        <AddToStartupDialog
          handle={handle}
          initial={shell}
          onCancel={() => setAdding(false)}
          onDone={(done) => {
            setAdding(false);
            setAdded(done);
          }}
        />
      )}
    </div>
  );
}

/** The shells a snippet is given for, as a choice. */
function ShellChoice({ id, shell, onShell }: { id: string; shell: SnippetShellItem; onShell: (shell: SnippetShellItem) => void }) {
  return (
    <select id={id} className="input" value={shell} onChange={(event) => onShell(event.target.value as SnippetShellItem)}>
      {SNIPPET_SHELLS.map((each) => (
        <option key={each} value={each}>
          {each}
        </option>
      ))}
    </select>
  );
}

/** The result of adding the snippet, inline where it was asked for. */
function AddedText({ added }: { added: Added }) {
  const { t } = useTranslation("shell");
  switch (added.kind) {
    case "none":
      return null;
    case "added":
      return (
        <p className="files-snippet-text" role="status">
          {t("files.snippetAdded", { file: added.file })}
        </p>
      );
    case "alreadyThere":
      return (
        <p className="files-snippet-text" role="status">
          {t("files.snippetAlreadyThere", { file: added.file })}
        </p>
      );
    default: {
      const unknown: never = added;
      return unknown;
    }
  }
}

/** The confirmation of "Add to my startup file" (SSH-279): the shell (which the person can
 *  switch), the file it writes and the exact text it appends, and that it takes effect in the
 *  next shell. Add asks the core, which reads the file, appends the text unless its markers are
 *  there, and writes it back; an error stays in the dialog, above its buttons. */
function AddToStartupDialog({
  handle,
  initial,
  onCancel,
  onDone,
}: {
  handle: number;
  initial: SnippetShellItem;
  onCancel: () => void;
  onDone: (added: Added) => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [shell, setShell] = useState<SnippetShellItem>(initial);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const info = useFollowSnippet(shell);
  const add = (file: string) => {
    setBusy(true);
    setProblem(null);
    void commands.filesAddToStartupFile(handle, shell).then((result) => {
      setBusy(false);
      if (result.status === "error") {
        setProblem(errorText(t, "addToStartupFile", result.error));
        return;
      }
      switch (result.data) {
        case "added":
          onDone({ kind: "added", file });
          break;
        case "alreadyThere":
          onDone({ kind: "alreadyThere", file });
          break;
        default: {
          const unknown: never = result.data;
          return unknown;
        }
      }
    });
  };
  return (
    <Dialog title={t("files.snippetAddTitle")} size="md" onCancel={onCancel}>
      <div className="files-snippet-bar">
        <label htmlFor={`${id}-shell`}>{t("files.snippetShell")}</label>
        <ShellChoice id={`${id}-shell`} shell={shell} onShell={(each) => {
          setShell(each);
          setProblem(null);
        }} />
      </div>
      {info !== null && (
        <>
          <p className="dialog-text">{t("files.snippetAddBody", { file: info.file })}</p>
          <pre className="files-snippet-code" aria-label={t("files.snippetAddLabel", { file: info.file })}>
            {info.addition}
          </pre>
          <p className="dialog-text">{t("files.snippetAddNext")}</p>
        </>
      )}
      {busy && info !== null && (
        <p className="dialog-text" role="status">
          {t("files.snippetAdding", { file: info.file })}
        </p>
      )}
      {problem !== null && (
        <p className="dialog-error" role="alert">
          {problem}
        </p>
      )}
      <div className="dialog-actions">
        <button type="button" className="button" onClick={onCancel}>
          {t("dialog.cancel")}
        </button>
        <button
          type="button"
          className="button button-primary"
          data-autofocus
          disabled={info === null || busy}
          onClick={() => {
            if (info !== null) add(info.file);
          }}
        >
          {t("files.snippetAddConfirm")}
        </button>
      </div>
    </Dialog>
  );
}

/** Whether an entry can be downloaded: a file or a folder whose name the server's bytes spell
 *  as text. A link or a device is left, as a folder's tree leaves them. */
function canDownload(entry: Entry): boolean {
  return entry.readable && (entry.kind === "file" || entry.kind === "folder");
}

/** Something is already where a transfer goes: replace it, always or only when the new one is
 *  newer, save the new one under another name, continue it from what is there, or skip what
 *  exists. Cancel, which has the focus, queues nothing. */
export function ExistsDialog({
  title,
  text,
  onCancel,
  onChoose,
}: {
  title: string;
  text: string;
  onCancel: () => void;
  onChoose: (exists: WhenExistsItem) => void;
}) {
  const { t } = useTranslation("shell");
  return (
    <Dialog title={title} size="lg" onCancel={onCancel}>
      <p className="dialog-text">{text}</p>
      <div className="dialog-actions">
        <button type="button" className="button" data-autofocus onClick={onCancel}>
          {t("dialog.cancel")}
        </button>
        <button type="button" className="button" onClick={() => onChoose("skip")}>
          {t("files.existsSkip")}
        </button>
        <button type="button" className="button" onClick={() => onChoose("resume")}>
          {t("files.existsResume")}
        </button>
        <button type="button" className="button" onClick={() => onChoose("rename")}>
          {t("files.existsRename")}
        </button>
        <button type="button" className="button" onClick={() => onChoose("newerOnly")}>
          {t("files.existsNewerOnly")}
        </button>
        <button type="button" className="button button-primary" onClick={() => onChoose("replace")}>
          {t("files.existsReplace")}
        </button>
      </div>
    </Dialog>
  );
}

/** The dialog of a change: a new folder's name, a new name, a deletion asked, or permissions. */
function AskDialog({
  ask,
  path,
  handle,
  onCancel,
  onDone,
}: {
  ask: ChangeAsk;
  path: string;
  handle: number;
  onCancel: () => void;
  onDone: (run: () => Promise<{ status: "ok" } | { status: "error"; error: CommandError }>) => Promise<void>;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const initial =
    ask.kind === "rename"
      ? ask.entry.name
      : ask.kind === "permissions"
        ? (ask.entry.permissions ?? 0o644).toString(8).padStart(3, "0")
        : "";
  const [text, setText] = useState(initial);
  const [error, setError] = useState<string | null>(null);

  if (ask.kind === "delete") {
    const folder = ask.entry.kind === "folder";
    return (
      <Dialog title={folder ? t("files.deleteFolderTitle") : t("files.deleteFileTitle")} size="sm" onCancel={onCancel}>
        <p className="dialog-text">
          {t(folder ? "files.deleteFolderBody" : "files.deleteFileBody", { name: ask.entry.name, path })}
        </p>
        <div className="dialog-actions">
          <button type="button" className="button" data-autofocus onClick={onCancel}>
            {t("dialog.cancel")}
          </button>
          <button
            type="button"
            className="button button-danger"
            onClick={() => void onDone(() => commands.filesDelete(handle, joined(path, ask.entry.name), folder))}
          >
            {t("files.deleteConfirm")}
          </button>
        </div>
      </Dialog>
    );
  }

  const submit = (event: FormEvent) => {
    event.preventDefault();
    switch (ask.kind) {
      case "newFolder":
      case "rename": {
        const name = text.trim();
        if (!validName(name)) {
          setError(t("files.nameInvalid"));
          return;
        }
        if (ask.kind === "newFolder") void onDone(() => commands.filesMakeFolder(handle, joined(path, name)));
        else void onDone(() => commands.filesRename(handle, joined(path, ask.entry.name), joined(path, name)));
        return;
      }
      case "permissions": {
        const mode = parseMode(text);
        if (mode === null) {
          setError(t("files.modeInvalid"));
          return;
        }
        void onDone(() => commands.filesSetPermissions(handle, joined(path, ask.entry.name), mode));
        return;
      }
      default: {
        const unknown: never = ask;
        return unknown;
      }
    }
  };
  const title = ask.kind === "newFolder" ? t("files.newFolderTitle") : ask.kind === "rename" ? t("files.renameTitle") : t("files.permissionsTitle", { name: ask.entry.name });
  const label = ask.kind === "permissions" ? t("files.mode") : t("files.newName");
  const mode = ask.kind === "permissions" ? parseMode(text) : null;
  return (
    <Dialog title={title} size="sm" onCancel={onCancel}>
      <form className="form" noValidate onSubmit={submit}>
        <div className="field">
          <label htmlFor={`${id}-text`}>{label}</label>
          <input
            id={`${id}-text`}
            className={ask.kind === "permissions" ? "input input-code" : "input"}
            data-autofocus
            spellCheck={false}
            autoComplete="off"
            value={text}
            aria-invalid={error ? true : undefined}
            onChange={(event) => {
              setText(event.target.value);
              setError(null);
            }}
          />
          {error ? (
            <p className="field-error">
              <Icon name="error" />
              {error}
            </p>
          ) : (
            ask.kind === "permissions" && <p className="field-help input-code">{mode === null ? t("files.modeHelp") : permissionsText(mode)}</p>
          )}
        </div>
        <div className="dialog-actions">
          <button type="button" className="button" onClick={onCancel}>
            {t("dialog.cancel")}
          </button>
          <button type="submit" className="button button-primary">
            {ask.kind === "newFolder" ? t("files.create") : ask.kind === "rename" ? t("files.renameConfirm") : t("files.setPermissions")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
