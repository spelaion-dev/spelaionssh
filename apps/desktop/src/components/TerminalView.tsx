import type { ToneItem } from "../bindings";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { pastePreview } from "../paste";
import type { Settings } from "../settings";
import { TerminalController } from "../terminal";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";
import { Menu } from "./Menu";

/** A terminal on the page, a view of session `session` (SSH-20). It stays mounted while its
 *  tab is open, on screen or not: a hidden one keeps parsing and acknowledging without
 *  drawing, so its tab shows its latest screen at once. The output never reaches React. Its
 *  menu and the question before pasting several lines are its own (SSH-24). */
export function TerminalView({
  session,
  visible,
  focused,
  settings,
  label,
  guardedType,
  tint,
  onTitle,
}: {
  session: number;
  visible: boolean;
  /** Its tab's focused pane (SSH-40): it takes the keys when it is shown. */
  focused: boolean;
  settings: Settings;
  /** What assistive technology calls it, and the paste question: the session's name. */
  label: string;
  /** The name of the server's environment type when it is guarded (asks first), else `null`. */
  guardedType: string | null;
  /** The environment type's tone its background takes, when the settings say so (SSH-131). */
  tint: ToneItem | null;
  /** The program set the terminal's title: text from the server, as it came. */
  onTitle: (title: string) => void;
}) {
  const { t } = useTranslation("shell");
  const host = useRef<HTMLDivElement>(null);
  const controller = useRef<TerminalController | null>(null);
  const initial = useRef(settings);
  const titleHandler = useRef(onTitle);
  titleHandler.current = onTitle;
  const [menu, setMenu] = useState<{ readonly x: number; readonly y: number; readonly selection: boolean } | null>(null);
  const [question, setQuestion] = useState<{ readonly text: string; readonly paste: () => void } | null>(null);

  useEffect(() => {
    const element = host.current;
    if (!element) return;
    const terminal = new TerminalController(element, session, initial.current, {
      // The core's state reaches the tab through `sessionEvent`; this view does not keep it.
      onState: () => undefined,
      onGone: () => undefined,
      onTitle: (title) => titleHandler.current(title),
      onPasteQuestion: (text, paste) => setQuestion({ text, paste }),
      onMenu: (x, y) => setMenu({ x, y, selection: terminal.hasSelection() }),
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

  useEffect(() => {
    controller.current?.applySettings(settings);
  }, [settings]);

  useEffect(() => {
    controller.current?.setTint(tint);
  }, [tint, session]);

  const closeQuestion = () => {
    setQuestion(null);
    controller.current?.focus();
  };

  return (
    <>
      <div ref={host} className="terminal-host" role="group" aria-label={label} hidden={!visible} />
      {menu && (
        <Menu
          x={menu.x}
          y={menu.y}
          label={t("terminalMenu.label", { name: label })}
          items={[
            { id: "copy", label: t("terminalMenu.copy"), disabled: !menu.selection, onSelect: () => void controller.current?.copy() },
            { id: "paste", label: t("terminalMenu.paste"), onSelect: () => void controller.current?.pasteFromClipboard() },
            { id: "selectAll", label: t("terminalMenu.selectAll"), onSelect: () => controller.current?.selectAll() },
            // Searching the scrollback arrives with SSH-49.
            { id: "search", label: t("terminalMenu.search"), disabled: true, onSelect: () => undefined },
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

/** "Paste N lines?": the lines as they will be sent, and Cancel with the focus. On a guarded
 *  server it says so. */
function PasteQuestion({
  text,
  name,
  guardedType,
  onCancel,
  onPaste,
}: {
  text: string;
  name: string;
  guardedType: string | null;
  onCancel: () => void;
  onPaste: () => void;
}) {
  const { t } = useTranslation("shell");
  const preview = pastePreview(text);
  return (
    <Dialog title={t("pasteQuestion.title", { count: String(preview.count) })} size="md" onCancel={onCancel}>
      <p className="dialog-text">{t("pasteQuestion.body", { name })}</p>
      {guardedType !== null && (
        <p className="dialog-warning paste-warning" role="alert">
          <Icon name="error" />
          <span>{t("pasteQuestion.guarded", { name, type: guardedType })}</span>
        </p>
      )}
      <pre className="paste-preview" aria-label={t("pasteQuestion.preview")}>
        {preview.lines.join("\n")}
      </pre>
      {preview.more > 0 && <p className="field-help">{t("pasteQuestion.more", { count: String(preview.more) })}</p>}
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
