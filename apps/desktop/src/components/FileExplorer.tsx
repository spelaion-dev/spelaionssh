import { type FormEvent, type KeyboardEvent, useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { CommandError, ContainerEngineItem, EditStateItem, FileActionItem, UnavailableItem, WhenExistsItem } from "../bindings";
import { commands, events } from "../bindings";
import type { ConnectionKey } from "../connections";
import { errorText } from "../errorText";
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
import { resolvedPath, SNIPPET_SHELLS, type SnippetShell, snippet, textAsPath } from "../terminalPath";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";
import { Menu, type MenuItem } from "./Menu";
import type { PathAction } from "./TerminalView";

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
  /** Something is already where a download goes: replace it, continue it, or skip. */
  | { readonly kind: "exists"; readonly remote: string; readonly name: string; readonly local: string };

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
};

/** The questions that change files on the server. */
type ChangeAsk = Exclude<Ask, { readonly kind: "exists" }>;

/** A server's files (SSH-53, FILE-2, ADR-010): a path bar, columns to sort by, hidden files,
 *  a selection moved by the keys, a context menu, new folder, rename, delete (asked) and
 *  permissions. It opens its own SFTP channel on the server's connection through the core, and
 *  closes it when it goes; a file's contents never pass through the page. Only the rows in view
  *  are drawn, so a folder of 50,000 entries scrolls as one of fifty. Given a `container`, the
 *  files are that container's, reached through its host's engine (SSH-97, CONT-5): what its
 *  image has no program for is turned off, and the explorer says why. */
export function FileExplorer({
  connection,
  name,
  container = null,
  terminal = null,
}: {
  connection: ConnectionKey;
  name: string;
  container?: { readonly engine: ContainerEngineItem; readonly name: string } | null;
  /** The terminal it is beside, when it is beside one (SSH-58). */
  terminal?: BesideTerminal | null;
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
  const id = useId();

  // Its own channel, for as long as it is open.
  useEffect(() => {
    let handle: number | null = null;
    let gone = false;
    setOpened({ kind: "opening" });
    setProblem(null);
    const opening = container === null ? commands.filesOpen(connection) : commands.filesOpenContainer(connection, container.engine, container.name);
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
    // The container by its engine and name: a new object with the same ones is the same files.
  }, [connection, container?.engine, container?.name, attempt]);

  const handle = opened.kind === "open" ? opened.handle : null;
  /** The program the container's image lacks for `action`, or `null` when it can be done. */
  const lacking = (action: FileActionItem): string | null =>
    (opened.kind === "open" ? opened.unavailable.find((item) => item.action === action)?.program : undefined) ?? null;
  /** Editing downloads the file, and uploads it on each save. */
  const lackingForEdit = lacking("download") ?? lacking("upload");
  const lackingPrograms = opened.kind === "open" ? [...new Set(opened.unavailable.map((item) => item.program))] : [];
  const reload = useCallback(
    async (folder: string) => {
      if (handle === null) return;
      setListing(true);
      const result = await commands.filesList(handle, folder);
      setListing(false);
      if (result.status === "ok") {
        setEntries(result.data);
        setListed(folder);
        setProblem(null);
        setQueued(null);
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
    await downloadPath(joined(path, entry.name), entry.name);
  };
  const downloadPath = async (remote: string, name: string) => {
    if (handle === null || lacking("download") !== null) return;
    const place = await commands.downloadPlace(remote);
    if (place.status === "error") {
      setProblem(errorText(t, "download", place.error));
      return;
    }
    if (place.data.exists) setAsk({ kind: "exists", remote, name, local: place.data.local });
    else await queue(remote, name, "replace", place.data.local);
  };
  const queue = async (remote: string, name: string, exists: WhenExistsItem, local: string) => {
    if (handle === null) return;
    setAsk(null);
    const result = await commands.transferDownload(handle, remote, exists);
    if (result.status === "error") setProblem(errorText(t, "download", result.error));
    else {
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
        else await downloadPath(found.path, fileName);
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
  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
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
    } else if (event.key === "." && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      setShowHidden((now) => !now);
    }
  };

  const menuItems = (entry: Entry | null): MenuItem[] => [
    ...(entry
      ? [
          { id: "open", label: t("files.open"), disabled: !entry.readable || entry.kind === "file" || entry.kind === "other", onSelect: () => void open(entry) },
          { id: "edit", label: t("files.edit"), disabled: !entry.readable || entry.kind !== "file" || lackingForEdit !== null, onSelect: () => void edit(entry) },
          { id: "download", label: t("files.download"), disabled: !canDownload(entry) || lacking("download") !== null, onSelect: () => void download(entry) },
          { id: "rename", label: t("files.rename"), disabled: !entry.readable || lacking("rename") !== null, onSelect: () => setAsk({ kind: "rename", entry }) },
          {
            id: "permissions",
            label: t("files.permissions"),
            disabled: !entry.readable || lacking("permissions") !== null,
            onSelect: () => setAsk({ kind: "permissions", entry }),
          },
        ]
      : []),
    { id: "newFolder", label: t("files.newFolder"), disabled: lacking("makeFolder") !== null, onSelect: () => setAsk({ kind: "newFolder" }) },
    { id: "refresh", label: t("files.refresh"), onSelect: () => void reload(path) },
    ...(entry
      ? [{ id: "delete", label: t("files.delete"), danger: true, disabled: !entry.readable || lacking("delete") !== null, onSelect: () => setAsk({ kind: "delete", entry }) }]
      : []),
  ];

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
    <section className="files" aria-label={t("files.label", { name })}>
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
      </form>
      {lackingPrograms.length > 0 && (
        <p className="files-note" role="note">
          <Icon name="info" />
          <span>{t("files.containerLacks", { programs: lackingPrograms.join(", ") })}</span>
        </p>
      )}
      {terminal?.follow && terminal.directory === null && <FollowSnippet />}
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
      <div className="files-header" role="presentation">
        {header("name", t("files.name"))}
        {header("size", t("files.size"))}
        {header("modified", t("files.modified"))}
        {header("permissions", t("files.permissionsColumn"))}
      </div>
      <div
        ref={list}
        className="files-list"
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
            return (
              <div
                key={entry.name}
                id={`${id}-row-${index}`}
                data-row={index}
                role="option"
                aria-selected={index === selected}
                className={index === selected ? "files-row files-row-selected" : "files-row"}
                style={{ top: index * ROW_HEIGHT }}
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
      {ask && handle !== null && ask.kind === "exists" && (
        <ExistsDialog name={ask.name} local={ask.local} onCancel={() => setAsk(null)} onChoose={(exists) => void queue(ask.remote, ask.name, exists, ask.local)} />
      )}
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

/** Following the terminal, before its shell has said where it is: what to add to the shell's
 *  startup file so that it does (OSC 7), for the shell the person picks, and a button that
 *  copies it. Nothing is sent to the shell: the person adds it. */
function FollowSnippet() {
  const { t } = useTranslation("shell");
  const id = useId();
  const [shell, setShell] = useState<SnippetShell>("bash");
  const [copied, setCopied] = useState(false);
  const text = snippet(shell);
  return (
    <div className="files-snippet">
      <p className="files-snippet-text">{t("files.followWaiting")}</p>
      <div className="files-snippet-bar">
        <label htmlFor={`${id}-shell`}>{t("files.snippetShell")}</label>
        <select
          id={`${id}-shell`}
          className="input"
          value={shell}
          onChange={(event) => {
            setShell(event.target.value as SnippetShell);
            setCopied(false);
          }}
        >
          {SNIPPET_SHELLS.map((each) => (
            <option key={each} value={each}>
              {each}
            </option>
          ))}
        </select>
        <button
          type="button"
          className="button"
          onClick={() => {
            void navigator.clipboard.writeText(text).then(
              () => setCopied(true),
              () => setCopied(false),
            );
          }}
        >
          {t("files.snippetCopy")}
        </button>
        <span role="status">{copied ? t("files.snippetCopied") : ""}</span>
      </div>
      <pre className="files-snippet-code" aria-label={t("files.snippetLabel", { shell })}>
        {text}
      </pre>
    </div>
  );
}

/** Whether an entry can be downloaded: a file or a folder whose name the server's bytes spell
 *  as text. A link or a device is left, as a folder's tree leaves them. */
function canDownload(entry: Entry): boolean {
  return entry.readable && (entry.kind === "file" || entry.kind === "folder");
}

/** Something is already where a download goes: replace it, continue it from what is there, or
 *  skip what exists. Cancel, which has the focus, queues nothing. */
function ExistsDialog({
  name,
  local,
  onCancel,
  onChoose,
}: {
  name: string;
  local: string;
  onCancel: () => void;
  onChoose: (exists: WhenExistsItem) => void;
}) {
  const { t } = useTranslation("shell");
  return (
    <Dialog title={t("files.existsTitle")} size="md" onCancel={onCancel}>
      <p className="dialog-text">{t("files.existsBody", { name, local })}</p>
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
