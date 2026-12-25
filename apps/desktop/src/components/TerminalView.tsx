import type { EnvironmentNameItem, HighlightRuleItem, ToneItem } from "../bindings";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { TerminalColors } from "../schemes";
import { countedKey } from "../counted";
import { environmentName } from "../environment";
import type { Finish } from "../finish";
import { pastePreview } from "../paste";
import type { Settings } from "../settings";
import { TerminalController } from "../terminal";
import { textAsPath } from "../terminalPath";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";
import { Menu } from "./Menu";

/** A terminal on the page, a view of session `session` (SSH-20). It stays mounted while its
 *  tab is open, on screen or not: a hidden one keeps parsing and acknowledging without
 *  drawing, so its tab shows its latest screen at once. The output never reaches React. Its
 *  menu and the question before pasting several lines are its own (SSH-24). */
export function TerminalView({
  session,
  colors,
  highlight,
  visible,
  focused,
  settings,
  label,
  guardedType,
  groupSize,
  tint,
  searchAsked,
  watching,
  inView,
  onFinished,
  onTitle,
  onDirectory,
  onPath,
}: {
  session: number;
  /** Its color scheme's colors (SSH-49); `null` for the app's own of its theme. */
  colors: TerminalColors | null;
  /** The highlighting rules it uses (TERM-14). */
  highlight: readonly HighlightRuleItem[];
  visible: boolean;
  /** Its tab's focused pane (SSH-40): it takes the keys when it is shown. */
  focused: boolean;
  settings: Settings;
  /** What assistive technology calls it, and the paste question: the session's name. */
  label: string;
  /** The name of the server's environment type when it is guarded (asks first), else `null`. */
  guardedType: EnvironmentNameItem | null;
  /** How many sessions its input group has, when it is in one (ADR-009): a paste of several
   *  lines goes to every one, and its question names how many. */
  groupSize: number | null;
  /** The environment type's tone its background takes, when the settings say so (SSH-131). */
  tint: ToneItem | null;
  /** Counts the times the palette asked this terminal to search (SSH-49): each opens the search
   *  bar, or puts the keys back in it. */
  searchAsked: number;
  /** The person asked to be told when what runs in it ends (SSH-307). */
  watching: boolean;
  /** The person has it in front of them. */
  inView: boolean;
  /** What runs in it was seen to end, while `watching`. */
  onFinished: (how: Finish) => void;
  /** The program set the terminal's title: text from the server, as it came. */
  onTitle: (title: string) => void;
  /** The shell reported its directory (OSC 7, SSH-58). */
  onDirectory: (directory: string) => void;
  /** "Open in files" or "Download" chosen for the path selected (SSH-58, FILE-7); `null` when
   *  the server has no files (Telnet), and the menu offers neither. */
  onPath: ((action: PathAction, path: string) => void) | null;
}) {
  const { t } = useTranslation("shell");
  const host = useRef<HTMLDivElement>(null);
  const controller = useRef<TerminalController | null>(null);
  const initial = useRef(settings);
  const titleHandler = useRef(onTitle);
  titleHandler.current = onTitle;
  const directoryHandler = useRef(onDirectory);
  directoryHandler.current = onDirectory;
  const finishedHandler = useRef(onFinished);
  finishedHandler.current = onFinished;
  /** The menu, with the text selected when it opened. */
  const [menu, setMenu] = useState<{ readonly x: number; readonly y: number; readonly selection: string } | null>(null);
  const [question, setQuestion] = useState<{ readonly text: string; readonly paste: () => void } | null>(null);
  // Search in the scrollback (SSH-49): open or not, what is looked for, and how it went.
  const [searching, setSearching] = useState(false);
  const [term, setTerm] = useState("");
  const [caseSensitive, setCaseSensitive] = useState(false);
  const [found, setFound] = useState<boolean | null>(null);
  const searchField = useRef<HTMLInputElement>(null);
  const find = (backwards: boolean, text = term, sensitive = caseSensitive) => {
    const result = controller.current?.find(text, backwards, sensitive) ?? false;
    setFound(text === "" ? null : result);
  };
  const closeSearch = () => {
    setSearching(false);
    setFound(null);
    controller.current?.endSearch();
  };
  useEffect(() => {
    if (searching) searchField.current?.focus();
  }, [searching]);
  useEffect(() => {
    if (searchAsked === 0) return;
    setSearching(true);
    searchField.current?.focus();
  }, [searchAsked]);

  useEffect(() => {
    const element = host.current;
    if (!element) return;
    const terminal = new TerminalController(element, session, initial.current, {
      // The core's state reaches the tab through `sessionEvent`; this view does not keep it.
      onState: () => undefined,
      onGone: () => undefined,
      onTitle: (title) => titleHandler.current(title),
      onPasteQuestion: (text, paste) => setQuestion({ text, paste }),
      onMenu: (x, y) => setMenu({ x, y, selection: terminal.selection() }),
      onSearch: () => {
        setSearching(true);
        searchField.current?.focus();
      },
      onDirectory: (directory) => directoryHandler.current(directory),
      onFinished: (how) => finishedHandler.current(how),
    });
    controller.current = terminal;
    return () => {
      terminal.dispose();
      controller.current = null;
    };
  }, [session]);

  useEffect(() => {
    controller.current?.setVisible(visible, focused);
  }, [visible, focused]);

  // `session` is listed so a new terminal gets them too.
  useEffect(() => {
    controller.current?.setInView(inView);
  }, [inView, session]);
  useEffect(() => {
    controller.current?.setWatching(watching);
  }, [watching, session]);

  useEffect(() => {
    controller.current?.applySettings(settings);
  }, [settings]);

  useEffect(() => {
    controller.current?.setTint(tint);
  }, [tint, session]);
  // Its scheme, at once and whenever it changes: a scheme edited applies to what is open.
  // `session` is listed so a new terminal gets it too.
  useEffect(() => {
    controller.current?.setScheme(colors);
  }, [colors, session]);
  useEffect(() => {
    controller.current?.setHighlight(highlight);
  }, [highlight, session]);

  const closeQuestion = () => {
    setQuestion(null);
    controller.current?.focus();
  };

  return (
    <>
      {/* One box for the terminal and its search bar: what holds them is a row, with the files
          beside them, and the bar goes over the terminal alone (SSH-407). */}
      <div className="terminal-column">
        {searching && visible && (
          <search className="terminal-search">
            <input
              ref={searchField}
              className="input terminal-search-input"
              type="search"
              aria-label={t("search.label")}
              placeholder={t("search.label")}
              value={term}
              aria-invalid={found === false ? true : undefined}
              onChange={(event) => {
                setTerm(event.target.value);
                find(true, event.target.value);
              }}
              onKeyDown={(event) => {
                if (event.key === "Enter") {
                  event.preventDefault();
                  find(!event.shiftKey);
                } else if (event.key === "Escape") {
                  event.preventDefault();
                  closeSearch();
                }
              }}
            />
            <label className="check-field terminal-search-case">
              <input
                type="checkbox"
                className="checkbox"
                checked={caseSensitive}
                onChange={(event) => {
                  setCaseSensitive(event.target.checked);
                  find(true, term, event.target.checked);
                }}
              />
              <span>{t("search.matchCase")}</span>
            </label>
            <span className="terminal-search-result" role="status">
              {found === false ? t("search.none") : ""}
            </span>
            <div className="terminal-search-buttons">
              <button type="button" className="icon-button" aria-label={t("search.previous")} title={t("search.previous")} onClick={() => find(true)}>
                <Icon name="moveUp" />
              </button>
              <button type="button" className="icon-button" aria-label={t("search.next")} title={t("search.next")} onClick={() => find(false)}>
                <Icon name="moveDown" />
              </button>
              <button type="button" className="icon-button" aria-label={t("search.close")} title={t("search.close")} onClick={closeSearch}>
                <Icon name="close" />
              </button>
            </div>
          </search>
        )}
        <div ref={host} className="terminal-host" role="group" aria-label={label} hidden={!visible} />
      </div>
      {menu && (
        <Menu
          x={menu.x}
          y={menu.y}
          label={t("terminalMenu.label", { name: label })}
          items={[
            { id: "copy", label: t("terminalMenu.copy"), disabled: menu.selection === "", onSelect: () => void controller.current?.copy() },
            { id: "paste", label: t("terminalMenu.paste"), onSelect: () => void controller.current?.pasteFromClipboard() },
            { id: "selectAll", label: t("terminalMenu.selectAll"), onSelect: () => controller.current?.selectAll() },
            // The selection as a path, for the file client only (SSH-58): never typed or run.
            ...(onPath
              ? [
                  { id: "openInFiles", label: t("terminalMenu.openInFiles"), disabled: textAsPath(menu.selection) === null, onSelect: () => onPath("open", menu.selection) },
                  { id: "download", label: t("terminalMenu.download"), disabled: textAsPath(menu.selection) === null, onSelect: () => onPath("download", menu.selection) },
                ]
              : []),
            // Searching the scrollback arrives with SSH-49.
            { id: "search", label: t("terminalMenu.search"), onSelect: () => setSearching(true) },
            { id: "clear", label: t("terminalMenu.clear"), onSelect: () => controller.current?.clear() },
          ]}
          onClose={() => setMenu(null)}
        />
      )}
      {question && (
        <PasteQuestion
          text={question.text}
          name={label}
          guardedType={guardedType}
          groupSize={groupSize}
          onCancel={closeQuestion}
          onPaste={() => {
            question.paste();
            closeQuestion();
          }}
        />
      )}
    </>
  );
}

/** What the terminal's menu asks of the explorer for the path selected (SSH-58). */
export type PathAction = "open" | "download";

/** "Paste N lines?": the lines as they will be sent, and Cancel with the focus. On a guarded
 *  server it says so. */
function PasteQuestion({
  text,
  name,
  guardedType,
  groupSize,
  onCancel,
  onPaste,
}: {
  text: string;
  name: string;
  guardedType: EnvironmentNameItem | null;
  groupSize: number | null;
  onCancel: () => void;
  onPaste: () => void;
}) {
  const { t } = useTranslation("shell");
  const preview = pastePreview(text);
  return (
    <Dialog title={t("pasteQuestion.title", { count: String(preview.count) })} size="md" onCancel={onCancel}>
      <p className="dialog-text">{t("pasteQuestion.body", { name })}</p>
      {groupSize !== null && (
        <p className="dialog-warning paste-warning" role="alert">
          <Icon name="inputGroup" />
          <span>{t("pasteQuestion.group", { count: String(groupSize) })}</span>
        </p>
      )}
      {guardedType !== null && (
        <p className="dialog-warning paste-warning" role="alert">
          <Icon name="error" />
          <span>{t("pasteQuestion.guarded", { name, type: environmentName(t, guardedType) })}</span>
        </p>
      )}
      <pre className="paste-preview" aria-label={t("pasteQuestion.preview")}>
        {preview.lines.join("\n")}
      </pre>
      {preview.more > 0 && <p className="field-help">{t(countedKey("pasteQuestion.more", preview.more), { count: String(preview.more) })}</p>}
      <div className="dialog-actions">
        <button type="button" className="button" data-autofocus onClick={onCancel}>
          {t("dialog.cancel")}
        </button>
        <button type="button" className={guardedType !== null ? "button button-danger" : "button button-primary"} onClick={onPaste}>
          {t("pasteQuestion.confirm", { count: String(preview.count) })}
        </button>
      </div>
    </Dialog>
  );
}
