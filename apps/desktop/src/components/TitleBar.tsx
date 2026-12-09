import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { menuItemsOf, type MenuNode } from "../atHand";
import type { ImportSourceItem } from "../bindings";
import type { Connection } from "../connections";
import { IMPORT_SOURCES, sourceKey } from "../importFrom";
import { shownKeys } from "../keymap";
import { platformOf } from "../paste";
import { rovingStop, rovingTarget } from "../roving";
import { Icon } from "./Icons";
import { Menu } from "./Menu";

const PLATFORM = platformOf(navigator.userAgent);

/** The bar's controls, left to right; the window's own three only where the system's are not. */
type Item = "servers" | "search" | "add" | "addMore" | "minimize" | "maximize" | "close";
const ITEMS: readonly Item[] = ["servers", "search", "add", "addMore", ...(PLATFORM === "macos" ? [] : (["minimize", "maximize", "close"] as const))];

/** A menu of the bar, open under the control that opened it. */
type Opened = {
  readonly kind: "servers" | "add";
  readonly x: number;
  readonly y: number;
};

/** The window's own title bar (SSH-235): the window has no system title bar on Windows and
 *  Linux, so the page draws it, with minimise, maximise or restore and close at the right; on
 *  macOS the system's traffic lights stay, laid over its left end. It carries the Servers menu
 *  (the pinned servers, the recent ones and the tree, `serversMenu`), the search, which opens
 *  the palette, and New connection with the side panel's arrow. Its empty space moves the
 *  window, and a double click there maximises or restores it. A toolbar with one tab stop:
 *  ← → Home End move within it. */
export function TitleBar({
  servers,
  serversRequest,
  onOpenServer,
  onSearch,
  onNewConnection,
  onImport,
  onQuickConnect,
  onClose,
}: {
  /** The Servers menu, as `serversMenu` lays it out. */
  servers: readonly MenuNode[];
  /** Raised by the palette's "Servers menu": each new value opens the menu. */
  serversRequest: number;
  onOpenServer: (connection: Connection) => void;
  onSearch: () => void;
  onNewConnection: () => void;
  onImport: (source: ImportSourceItem) => void;
  onQuickConnect: () => void;
  /** The window's close, which asks first as the system's close does. */
  onClose: () => void;
}) {
  const { t } = useTranslation("shell");
  const [opened, setOpened] = useState<Opened | null>(null);
  const [maximized, setMaximized] = useState(false);
  const [focused, setFocused] = useState<Item | null>(null);
  const serversButton = useRef<HTMLButtonElement>(null);

  const openUnder = (kind: Opened["kind"], button: HTMLElement) => {
    const box = button.getBoundingClientRect();
    setOpened({ kind, x: box.left, y: box.bottom });
  };
  useEffect(() => {
    if (serversRequest > 0 && serversButton.current) openUnder("servers", serversButton.current);
  }, [serversRequest]);

  // Maximise or restore, as the window is now: it changes by a double click or the system too.
  useEffect(() => {
    if (PLATFORM === "macos") return;
    const current = getCurrentWindow();
    const read = () => void current.isMaximized().then(setMaximized, () => undefined);
    read();
    const listening = current.onResized(read);
    return () => {
      void listening.then((unlisten) => unlisten());
    };
  }, []);

  const stop = rovingStop(ITEMS, focused, null);
  const tabStop = (item: Item) => ({
    tabIndex: item === stop ? 0 : -1,
    "data-item": item,
    onFocus: () => setFocused(item),
  });
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const buttons = [...event.currentTarget.querySelectorAll<HTMLButtonElement>("button[data-item]")];
    const at = buttons.findIndex((button) => button === document.activeElement);
    if (at < 0) return;
    const to = rovingTarget(event.key, at, buttons.length, "horizontal");
    if (to === null) return;
    event.preventDefault();
    buttons[to]?.focus();
  };

  const serversLabel = t("atHand.menu");
  const search = t("titleBar.search");
  const paletteKeys = shownKeys("command_palette");
  const add = t("connections.new");
  const moreWays = t("connections.moreWays");
  const sizeLabel = maximized ? t("titleBar.restore") : t("titleBar.maximize");
  return (
    <div className="title-bar" data-platform={PLATFORM} role="toolbar" aria-label={t("titleBar.label")} onKeyDown={onKeyDown} data-tauri-drag-region>
      <div className="title-bar-start" data-tauri-drag-region>
        <button
          ref={serversButton}
          type="button"
          className="title-bar-button"
          aria-haspopup="menu"
          aria-expanded={opened?.kind === "servers"}
          {...tabStop("servers")}
          onClick={(event) => openUnder("servers", event.currentTarget)}
        >
          {serversLabel}
          <Icon name="chevronOpen" />
        </button>
      </div>
      <div className="title-bar-middle" data-tauri-drag-region>
        <button
          type="button"
          className="title-bar-search"
          title={paletteKeys === "" ? search : t("withShortcut", { label: search, shortcut: paletteKeys })}
          {...tabStop("search")}
          onClick={onSearch}
        >
          <Icon name="search" />
          <span className="title-bar-search-text">{search}</span>
          {paletteKeys !== "" && <kbd className="title-bar-keys">{paletteKeys}</kbd>}
        </button>
      </div>
      <div className="title-bar-end" data-tauri-drag-region>
        <div className="split-button add-connection">
          <button type="button" className="button button-primary" aria-label={add} title={add} {...tabStop("add")} onClick={onNewConnection}>
            <Icon name="add" />
          </button>
          <button
            type="button"
            className="button button-primary"
            aria-label={moreWays}
            title={moreWays}
            aria-haspopup="menu"
            aria-expanded={opened?.kind === "add"}
            {...tabStop("addMore")}
            onClick={(event) => openUnder("add", event.currentTarget)}
          >
            <Icon name="chevronOpen" />
          </button>
        </div>
        {PLATFORM !== "macos" && (
          <div className="window-controls">
            <button
              type="button"
              className="window-control"
              aria-label={t("titleBar.minimize")}
              title={t("titleBar.minimize")}
              {...tabStop("minimize")}
              onClick={() => void getCurrentWindow().minimize()}
            >
              <Icon name="windowMinimize" />
            </button>
            <button
              type="button"
              className="window-control"
              aria-label={sizeLabel}
              title={sizeLabel}
              {...tabStop("maximize")}
              onClick={() => void getCurrentWindow().toggleMaximize()}
            >
              <Icon name={maximized ? "windowRestore" : "windowMaximize"} />
            </button>
            <button
              type="button"
              className="window-control window-control-close"
              aria-label={t("titleBar.close")}
              title={t("titleBar.close")}
              {...tabStop("close")}
              onClick={onClose}
            >
              <Icon name="close" />
            </button>
          </div>
        )}
      </div>
      {opened?.kind === "servers" && (
        <Menu x={opened.x} y={opened.y} label={serversLabel} items={menuItemsOf(servers, onOpenServer)} onClose={() => setOpened(null)} />
      )}
      {opened?.kind === "add" && (
        <Menu
          x={opened.x}
          y={opened.y}
          label={moreWays}
          items={[
            ...IMPORT_SOURCES.map((source) => ({ id: `import-${source}`, label: t(sourceKey(source, "menu")), onSelect: () => onImport(source) })),
            { id: "quick", label: t("quick.label"), onSelect: onQuickConnect },
          ]}
          onClose={() => setOpened(null)}
        />
      )}
    </div>
  );
}
