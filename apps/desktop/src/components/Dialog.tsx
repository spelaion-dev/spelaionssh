import { type KeyboardEvent, type ReactNode, useEffect, useId, useLayoutEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { dialogCloses, dialogOpens, focusToGiveBack } from "../approvalsPlace";
import { Icon } from "./Icons";

/** A modal dialog (docs/ui-guidelines.md, "Dialogs and confirmations"; SpelaionDB's ADR-100,
 *  point 4): the native `<dialog>`, which keeps the focus inside it and closes on Escape, here as
 *  `onCancel`. Every dialog has the same frame: a header with the title (`--text-lg`), an
 *  optional muted sentence and a close button that does what Escape does; the body; and its
 *  `.dialog-actions` drawn as the footer bar under a `--line`. The element marked
 *  `data-autofocus` gets the focus when it opens (the safe choice of a destructive
 *  confirmation), else its first field: the close button comes last in the DOM, drawn at the top
 *  right, so it is never the first. With `closeLabel` it is a panel, as Settings is: a header
 *  with the title and its own close button, and its content edge to edge. With `tabbed` its
 *  body is a tab strip over a panel that scrolls (the connection editor, SSH-269): the dialog
 *  keeps its height whatever the tab, and the footer stays at the bottom. While it is in front,
 *  the agents' calls waiting for approval are drawn in it (approvalsPlace.ts, SSH-351). The
 *  texts arrive translated. */
export function Dialog({
  title,
  description,
  size,
  closeLabel,
  tabbed = false,
  onCancel,
  onKeyDown,
  children,
}: {
  title: string;
  /** One muted sentence under the title, when the dialog has one. */
  description?: string;
  size: "sm" | "md" | "lg";
  closeLabel?: string;
  /** Its body is tabs whose panel scrolls: it keeps its height (SSH-269). */
  tabbed?: boolean;
  onCancel: () => void;
  onKeyDown?: (event: KeyboardEvent<HTMLDialogElement>) => void;
  children: ReactNode;
}) {
  const { t } = useTranslation("shell");
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const descriptionId = useId();
  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    // What had the focus before: a terminal, the button that opened it. React removes the
    // dialog before this effect's cleanup runs, so the browser cannot give the focus back
    // itself, and it would be left on the page's body (SSH-79).
    const before = focusToGiveBack(document.activeElement);
    dialogOpens(dialog);
    if (!dialog.open) dialog.showModal();
    dialog.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    return () => {
      dialog.close();
      restoreFocus(before);
    };
  }, []);
  // A layout effect's cleanup runs before React removes the dialog, which would take the cards
  // with it.
  useLayoutEffect(() => {
    const dialog = ref.current;
    return () => {
      if (dialog) dialogCloses(dialog);
    };
  }, []);
  const sizeClass = size === "sm" ? "dialog-sm" : size === "md" ? "dialog-md" : "dialog-lg";
  const close = t("dialog.close");
  const frameClass = tabbed ? `dialog dialog-frame dialog-tabbed ${sizeClass}` : `dialog dialog-frame ${sizeClass}`;
  return (
    <dialog
      ref={ref}
      className={closeLabel ? `dialog dialog-panel ${sizeClass}` : frameClass}
      aria-labelledby={titleId}
      aria-describedby={description ? descriptionId : undefined}
      onCancel={(event) => {
        // The browser cancels only the dialog in front, but React tells the ones it is drawn in
        // too: Settings, when a dialog of its pages is cancelled (SSH-367).
        if (event.target !== event.currentTarget) return;
        event.preventDefault();
        onCancel();
      }}
      onKeyDown={(event) => {
        // React hands on the keys of a dialog drawn in this one too: they are not this one's.
        if (event.target instanceof Element && event.target.closest("dialog") !== event.currentTarget) return;
        onKeyDown?.(event);
      }}
    >
      {closeLabel ? (
        <>
          <div className="dialog-header">
            <h2 id={titleId} className="dialog-title">
              {title}
            </h2>
            <button type="button" className="icon-button" aria-label={closeLabel} title={closeLabel} onClick={onCancel}>
              <Icon name="close" />
            </button>
          </div>
          {children}
        </>
      ) : (
        <>
          <div className="dialog-head">
            <h2 id={titleId} className="dialog-title">
              {title}
            </h2>
            {description && (
              <p id={descriptionId} className="dialog-description">
                {description}
              </p>
            )}
          </div>
          <div className="dialog-body">{children}</div>
          <button type="button" className="icon-button dialog-close" aria-label={close} title={close} onClick={onCancel}>
            <Icon name="close" />
          </button>
        </>
      )}
    </dialog>
  );
}

/** Gives the focus back to `before` once a dialog has gone, when nothing else took it: a command
 *  the dialog ran may have focused something on purpose (the filter, another dialog). */
function restoreFocus(before: Element | null) {
  const now = document.activeElement;
  const lost = now === null || now === document.body || !now.isConnected;
  if (lost && before instanceof HTMLElement && before.isConnected) before.focus();
}

/** A group of a dialog's body: what belongs together, divided from the next group by a
 *  `--line`, never boxed. */
export function DialogGroup({ children }: { children: ReactNode }) {
  return <div className="dialog-group">{children}</div>;
}
