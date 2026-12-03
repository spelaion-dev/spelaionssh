import { type KeyboardEvent, type ReactNode, useEffect, useId, useRef } from "react";
import { Icon } from "./Icons";

/** A modal dialog (docs/ui-guidelines.md, "Dialogs"): the native `<dialog>`, which keeps the
 *  focus inside it and closes on Escape, here as `onCancel`. Its title is a `--text-lg`
 *  heading; the element marked `data-autofocus` gets the focus when it opens (the safe choice
 *  of a destructive confirmation), else its first field. With `closeLabel` it is a panel, as
 *  Settings is: a header with the title and a close button, and its content edge to edge. The
 *  texts arrive translated. */
export function Dialog({
  title,
  size,
  closeLabel,
  onCancel,
  onKeyDown,
  children,
}: {
  title: string;
  size: "sm" | "md" | "lg";
  closeLabel?: string;
  onCancel: () => void;
  onKeyDown?: (event: KeyboardEvent<HTMLDialogElement>) => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (!dialog.open) dialog.showModal();
    dialog.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    return () => dialog.close();
  }, []);
  const sizeClass = size === "sm" ? "dialog-sm" : size === "md" ? "dialog-md" : "dialog-lg";
  return (
    <dialog
      ref={ref}
      className={closeLabel ? `dialog dialog-panel ${sizeClass}` : `dialog ${sizeClass}`}
      aria-labelledby={titleId}
      onCancel={(event) => {
        event.preventDefault();
        onCancel();
      }}
      onKeyDown={onKeyDown}
    >
      {closeLabel ? (
        <div className="dialog-header">
          <h2 id={titleId} className="dialog-title">
            {title}
          </h2>
          <button type="button" className="icon-button" aria-label={closeLabel} title={closeLabel} onClick={onCancel}>
            <Icon name="close" />
          </button>
        </div>
      ) : (
        <h2 id={titleId} className="dialog-title">
          {title}
        </h2>
      )}
      {children}
    </dialog>
  );
}
