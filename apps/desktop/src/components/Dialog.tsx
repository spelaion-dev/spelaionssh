import { type ReactNode, useEffect, useId, useRef } from "react";

/** A modal dialog (docs/ui-guidelines.md, "Dialogs"): the native `<dialog>`, which keeps the
 *  focus inside it and closes on Escape, here as `onCancel`. Its title is a `--text-lg`
 *  heading; the element marked `data-autofocus` gets the focus when it opens (the safe choice
 *  of a destructive confirmation), else its first field. The texts arrive translated. */
export function Dialog({
  title,
  size,
  onCancel,
  children,
}: {
  title: string;
  size: "sm" | "md";
  onCancel: () => void;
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
  return (
    <dialog
      ref={ref}
      className={size === "sm" ? "dialog dialog-sm" : "dialog dialog-md"}
      aria-labelledby={titleId}
      onCancel={(event) => {
        event.preventDefault();
        onCancel();
      }}
    >
      <h2 id={titleId} className="dialog-title">
        {title}
      </h2>
      {children}
    </dialog>
  );
}
