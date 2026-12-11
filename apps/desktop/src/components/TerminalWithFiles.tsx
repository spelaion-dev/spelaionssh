import { type ComponentProps, useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { useTranslation } from "react-i18next";
import type { ConnectionKey, FilesInside } from "../connections";
import {
  draggedWidth,
  filesSizes,
  minPanelWidth,
  panelWidth,
  pixels,
  type Room,
  steppedWidth,
  widthSeparator,
} from "../filesPanel";
import { entryOf } from "../regions";
import { type BesideTerminal, FileExplorer } from "./FileExplorer";
import { Splitter } from "./Splitter";
import { TerminalDrop } from "./TerminalDrop";
import { type PathAction, TerminalView } from "./TerminalView";

/** What the tab split's tokens say, in pixels: the splitter's width, the minimums and the
 *  panel's default width (SSH-266). */
type Measures = {
  readonly total: number;
  readonly splitter: number;
  readonly minTerminal: number;
  readonly minList: number;
  readonly defaultWidth: number;
};

/** A session's terminal and, beside it, its server's files when they are shown (SSH-53): what
 *  the terminal tells the explorer goes through here (SSH-58, FILE-7). The directory its shell
 *  last reported, whether the explorer follows it, and a path chosen in the terminal's menu are
 *  states of this page alone, kept while the tab is open, the explorer shown or not. A splitter
 *  between them resizes the panel (SSH-266); its width is the window's, kept with its layout. */
export function TerminalWithFiles({
  files,
  onShowTransfers,
  ...terminal
}: Omit<ComponentProps<typeof TerminalView>, "onDirectory" | "onPath"> & {
  /** Shows the transfers panel: what a drop of files on the terminal queued (SSH-150). */
  onShowTransfers: () => void;
  /** The server's files, `null` when it has none (Telnet, a quick connection, this machine's
   *  container). */
  files: {
    readonly connection: ConnectionKey;
    readonly name: string;
    /** The container or pod whose files these are (SSH-97, SSH-105); `null` for the server's. */
    readonly inside: FilesInside | null;
    /** The files panel is shown beside the terminal. */
    readonly shown: boolean;
    /** Shows it. */
    readonly onShow: () => void;
    /** Hides it, as the tab's menu's "Hide files" does (SSH-277). */
    readonly onHide: () => void;
  } | null;
}) {
  const { t } = useTranslation("shell");
  const [directory, setDirectory] = useState<string | null>(null);
  const [follow, setFollow] = useState(false);
  const [asked, setAsked] = useState<BesideTerminal["asked"]>(null);
  const [explorerFolder, setExplorerFolder] = useState<string | null>(null);
  const [twoLists, setTwoLists] = useState(false);
  const [measures, setMeasures] = useState<Measures | null>(null);
  /** The width while the splitter is dragged; the window's sizes take it when it is let go. */
  const [dragging, setDragging] = useState<number | null>(null);
  const pressedAt = useRef(0);
  const moving = useRef<number | null>(null);
  const sizes = useSyncExternalStore(filesSizes.subscribe, filesSizes.get);
  const split = useRef<HTMLDivElement>(null);
  const nextAsk = useRef(1);
  const onPath = (action: PathAction, text: string) => {
    setAsked({ id: nextAsk.current++, action, text });
    if (files && !files.shown) files.onShow();
  };
  // The panel's own close (SSH-277): when the focus was in it, it goes back to the terminal.
  const onHide = () => {
    if (!files) return;
    const element = split.current;
    const hadFocus = element?.querySelector(".files")?.contains(document.activeElement) === true;
    files.onHide();
    if (!hadFocus || !element) return;
    requestAnimationFrame(() => {
      const xterm = element.querySelector(".xterm");
      if (xterm) entryOf(xterm)?.focus();
    });
  };
  // Each path asked for is acted on once: a files panel closed and shown again does not repeat it.
  const onAnswered = useCallback((id: number) => setAsked((now) => (now?.id === id ? null : now)), []);

  useEffect(() => {
    const element = split.current;
    if (!element) return;
    const measure = () => {
      const style = getComputedStyle(element);
      setMeasures({
        total: element.clientWidth,
        splitter: pixels(style.getPropertyValue("--space-sm")),
        minTerminal: pixels(style.getPropertyValue("--terminal-min-w")),
        minList: pixels(style.getPropertyValue("--files-list-min-w")),
        defaultWidth: pixels(style.getPropertyValue("--files-panel-w")),
      });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const shown = files?.shown === true;
  const room: Room | null = measures && {
    total: measures.total,
    splitter: measures.splitter,
    minTerminal: measures.minTerminal,
    minPanel: minPanelWidth(measures.minList, measures.splitter, twoLists),
    defaultWidth: measures.defaultWidth,
  };
  const width = room ? (dragging ?? panelWidth(sizes, room)) : null;
  const keep = (next: number | null) => filesSizes.set({ ...filesSizes.get(), width: next });

  return (
    <div className="tab-split" ref={split}>
      <TerminalView {...terminal} onDirectory={setDirectory} onPath={files ? onPath : null} />
      {/* Files dropped from the system's file manager on the terminal go up where the shell is. */}
      <TerminalDrop
        split={split}
        files={files ? { connection: files.connection, name: files.name, inside: files.inside } : null}
        directory={directory}
        explorerFolder={shown ? explorerFolder : null}
        guardedType={terminal.guardedType}
        onShowTransfers={onShowTransfers}
      />
      {shown && room && width !== null && (
        <Splitter
          direction="row"
          className="files-splitter"
          label={t("files.splitter")}
          value={widthSeparator(width, room)}
          onStart={() => {
            pressedAt.current = width;
            moving.current = null;
          }}
          onMove={(moved) => {
            moving.current = draggedWidth(pressedAt.current, moved, room);
            setDragging(moving.current);
          }}
          onEnd={() => {
            if (moving.current !== null) keep(moving.current);
            moving.current = null;
            setDragging(null);
          }}
          onStep={(step) => keep(steppedWidth(width, step, room))}
          onReset={() => keep(null)}
        />
      )}
      {/* Beside the terminal, on the session's connection when it can be (ADR-021). */}
      {files?.shown && (
        <FileExplorer
          connection={files.connection}
          name={files.name}
          inside={files.inside}
          width={width}
          terminal={{ directory, follow, onFollow: setFollow, asked, onAnswered, onFolder: setExplorerFolder, onTwoLists: setTwoLists, onHide }}
        />
      )}
    </div>
  );
}
