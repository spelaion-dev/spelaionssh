import { type FormEvent, type KeyboardEvent, type PointerEvent, useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "../bindings";
import { errorText } from "../errorText";
import { type Entry, dateText, movedSelection, rowWindow, sizeText, sorted, visible } from "../explorer";
import type { DragSource } from "../fileDrag";
import { BarToggle, useNarrowBar } from "./filesBar";
import { useFittingColumns } from "./fittingColumns";
import { Icon } from "./Icons";
import { Menu } from "./Menu";
import { useTypeAhead } from "./typeAhead";

/** The height of a row, as `--row-h` draws it. */
const ROW_HEIGHT = 26;

/** This machine's files beside a server's (SSH-54, FILE-3): a path bar, its folders opened
 *  with Enter or a double click, Backspace up, hidden files, and its rows dragged onto the
 *  server's side to upload them, or uploaded into its folder from their menu (SSH-357). A server's entry dropped on it downloads into the folder it
 *  shows, or into the folder row it is dropped on. The core lists the folder; nothing of a
 *  file is read here. Only the rows in view are drawn. */
export function LocalPane({
  reload,
  share,
  dropFolder,
  onDragStart,
  onFolder,
  uploadsTo,
  cannotUpload,
  onUpload,
}: {
  /** Changes when what the pane shows may have changed (a download into it ended). */
  reload: number;
  /** Its share of the room beside the server's list (SSH-266). */
  share: number;
  /** The folder row a drag is over, by name, highlighted; `""` for the pane's own folder. */
  dropFolder: string | null;
  /** A row was pressed: the explorer decides whether it becomes a drag. */
  onDragStart: (source: DragSource, entry: Entry, event: PointerEvent) => void;
  /** The folder it shows, which the explorer compares with the server's (FILE-11). */
  onFolder: (path: string) => void;
  /** The server's folder a row's menu uploads into: the one its side shows. */
  uploadsTo: string;
  cannotUpload: boolean;
  onUpload: (source: DragSource) => void;
}) {
  const { t, i18n } = useTranslation("shell");
  const id = useId();
  const [path, setPath] = useState<string | null>(null);
  const [typed, setTyped] = useState("");
  const [entries, setEntries] = useState<readonly Entry[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [showHidden, setShowHidden] = useState(false);
  const [selected, setSelected] = useState(0);
  const [scrollTop, setScrollTop] = useState(0);
  const [height, setHeight] = useState(400);
  const [menu, setMenu] = useState<{ readonly entry: Entry; readonly folder: string; readonly x: number; readonly y: number } | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const columns = useFittingColumns(list, 2);
  const { bar, narrow } = useNarrowBar(i18n.language);

  useEffect(() => {
    void commands.localHome().then((result) => {
      if (result.status === "ok") go(result.data);
      else setProblem(errorText(t, "listFiles", result.error));
    });
    // Once, when the pane opens.
  }, []);

  const go = (folder: string) => {
    setPath(folder);
    setTyped(folder);
  };
  const load = useCallback(
    async (folder: string) => {
      const result = await commands.localList(folder);
      if (result.status === "ok") {
        setEntries(result.data);
        setProblem(null);
      } else {
        setProblem(errorText(t, "listFiles", result.error));
      }
    },
    [t],
  );
  useEffect(() => {
    if (path === null) return;
    onFolder(path);
    void load(path);
    setSelected(0);
    setScrollTop(0);
    list.current?.scrollTo({ top: 0 });
  }, [path, load]);
  useEffect(() => {
    if (path !== null && reload > 0) void load(path);
  }, [reload]);

  useEffect(() => {
    const element = list.current;
    if (!element) return;
    const observer = new ResizeObserver(() => setHeight(element.clientHeight));
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const rows = useMemo(
    () => sorted(visible(entries ?? [], showHidden), { column: "name", descending: false }, i18n.language),
    [entries, showHidden, i18n.language],
  );
  const drawn = rowWindow(rows.length, ROW_HEIGHT, scrollTop, height);
  const current = rows[selected];

  const open = async (entry: Entry) => {
    if (path === null || !entry.readable || entry.kind !== "folder") return;
    const joined = await commands.localJoin(path, entry.name);
    if (joined.status === "ok") go(joined.data);
  };
  const up = async () => {
    if (path === null) return;
    const above = await commands.localUp(path);
    if (above.status === "ok") go(above.data);
  };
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
    const moved = movedSelection(event.key, selected, rows.length, Math.max(1, Math.floor(height / ROW_HEIGHT) - 1));
    if (moved !== null) {
      event.preventDefault();
      select(moved);
    } else if (event.key === "Enter" && current) {
      event.preventDefault();
      void open(current);
    } else if (event.key === "Backspace") {
      event.preventDefault();
      void up();
    } else if (event.key === "F5" && path !== null) {
      event.preventDefault();
      void load(path);
    } else if ((event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey)) && current && path !== null) {
      event.preventDefault();
      const row = list.current?.querySelector(`[data-row="${selected}"]`)?.getBoundingClientRect();
      setMenu({ entry: current, folder: path, x: row ? row.left + 24 : 0, y: row ? row.bottom : 0 });
    }
  };

  return (
    // Its share of the room beside the server's list: data, not a size of the design.
    <section className="files files-local" aria-label={t("files.localLabel")} data-columns={columns} style={{ flexGrow: share }}>
      <form
        ref={bar}
        className="files-bar"
        data-narrow={narrow ? "" : undefined}
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          if (typed.trim() !== "") go(typed.trim());
        }}
      >
        <button type="button" className="icon-button" aria-label={t("files.up")} title={t("files.up")} onClick={() => void up()}>
          <Icon name="moveUp" />
        </button>
        <input
          className="input input-code files-path"
          aria-label={t("files.localPath")}
          value={typed}
          spellCheck={false}
          onChange={(event) => setTyped(event.target.value)}
        />
        <BarToggle which="hidden" icon="show" label={t("files.hidden")} on={showHidden} narrow={narrow} onChange={setShowHidden} />
      </form>
      {problem !== null && (
        <div className="files-problem" role="alert">
          <Icon name="error" />
          <span>{problem}</span>
        </div>
      )}
      <div className="files-header files-header-local" role="presentation">
        <span className="files-header-cell">{t("files.name")}</span>
        <span className="files-header-cell">{t("files.size")}</span>
        <span className="files-header-cell">{t("files.modified")}</span>
      </div>
      <div
        ref={list}
        className={dropFolder === "" ? "files-list files-drop-target" : "files-list"}
        role="listbox"
        tabIndex={0}
        aria-label={t("files.entries", { path: path ?? "" })}
        aria-activedescendant={current ? `${id}-row-${selected}` : undefined}
        data-drop="local"
        data-folder={path ?? undefined}
        onKeyDown={onKey}
        onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}
      >
        {entries !== null && rows.length === 0 && <p className="files-empty">{entries.length > 0 ? t("files.onlyHidden") : t("files.empty")}</p>}
        <div className="files-rows" style={{ height: rows.length * ROW_HEIGHT }}>
          {rows.slice(drawn.first, drawn.last).map((entry, offset) => {
            const index = drawn.first + offset;
            const folder = entry.kind === "folder" && entry.readable;
            const classes = ["files-row", "files-row-local"];
            if (index === selected) classes.push("files-row-selected");
            if (folder && dropFolder === entry.name) classes.push("files-drop-target");
            return (
              <div
                key={entry.name}
                id={`${id}-row-${index}`}
                data-row={index}
                role="option"
                aria-selected={index === selected}
                className={classes.join(" ")}
                style={{ top: index * ROW_HEIGHT }}
                {...(folder && path !== null ? { "data-drop": "local", "data-folder": path, "data-name": entry.name } : {})}
                onClick={() => select(index)}
                onDoubleClick={() => void open(entry)}
                onContextMenu={(event) => {
                  event.preventDefault();
                  if (path === null) return;
                  select(index);
                  setMenu({ entry, folder: path, x: event.clientX, y: event.clientY });
                }}
                onPointerDown={(event) => {
                  if (event.button !== 0 || path === null || !entry.readable) return;
                  select(index);
                  onDragStart({ side: "local", folder: path, name: entry.name }, entry, event);
                }}
              >
                <span className="files-name">
                  <Icon name={entry.kind === "folder" ? "folder" : entry.kind === "link" ? "link" : "file"} />
                  <span>{entry.name}</span>
                </span>
                <span className="files-size">{entry.kind === "folder" ? "" : sizeText(entry.size, i18n.language)}</span>
                <span className="files-date">{dateText(entry.modified, i18n.language)}</span>
              </div>
            );
          })}
        </div>
      </div>
      {menu && (
        <Menu
          x={menu.x}
          y={menu.y}
          label={t("files.actions", { name: menu.entry.name })}
          items={[
            {
              id: "upload",
              label: t("files.uploadTo", { folder: uploadsTo }),
              disabled: cannotUpload || !menu.entry.readable,
              onSelect: () => onUpload({ side: "local", folder: menu.folder, name: menu.entry.name }),
            },
          ]}
          onClose={() => setMenu(null)}
        />
      )}
    </section>
  );
}
