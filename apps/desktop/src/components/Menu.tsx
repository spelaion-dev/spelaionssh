import { useEffect, useLayoutEffect, useRef } from "react";

/** One item of a menu; destructive ones come last and read in red. */
export type MenuItem = {
  readonly id: string;
  readonly label: string;
  readonly danger?: boolean;
  readonly disabled?: boolean;
  /** A second line, quieter: why it is disabled, for one. */
  readonly detail?: string;
  readonly onSelect: () => void;
};

/** A context menu at a point of the window (docs/ui-guidelines.md, "Menus"), kept inside it.
 *  The arrows move between items, Enter or a click chooses one, and Escape, a click outside or
 *  the focus leaving closes it, giving the focus back to where it was. */
export function Menu({
  x,
  y,
  label,
  items,
  onClose,
}: {
  x: number;
  y: number;
  label: string;
  items: readonly MenuItem[];
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const returnTo = useRef<Element | null>(null);

  // Placed where it was asked for, moved back inside the window when it would leave it.
  useLayoutEffect(() => {
    const menu = ref.current;
    if (!menu) return;
    const { width, height } = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(0, Math.min(x, window.innerWidth - width))}px`;
    menu.style.top = `${Math.max(0, Math.min(y, window.innerHeight - height))}px`;
  }, [x, y]);

  useEffect(() => {
    returnTo.current = document.activeElement;
    ref.current?.querySelector<HTMLElement>('[role="menuitem"]:not([aria-disabled="true"])')?.focus();
    const outside = (event: PointerEvent) => {
      if (!ref.current?.contains(event.target as Node)) onClose();
    };
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("blur", onClose);
    return () => {
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("blur", onClose);
      if (returnTo.current instanceof HTMLElement && returnTo.current.isConnected) returnTo.current.focus();
    };
  }, [onClose]);

  const move = (step: number) => {
    const enabled = [...(ref.current?.querySelectorAll<HTMLElement>('[role="menuitem"]:not([aria-disabled="true"])') ?? [])];
    if (enabled.length === 0) return;
    const at = enabled.indexOf(document.activeElement as HTMLElement);
    enabled[(at + step + enabled.length) % enabled.length]?.focus();
  };

  return (
    <div
      ref={ref}
      className="menu"
      role="menu"
      aria-label={label}
      onKeyDown={(event) => {
        if (event.key === "Escape" || event.key === "Tab") {
          event.preventDefault();
          onClose();
        } else if (event.key === "ArrowDown") {
          event.preventDefault();
          move(1);
        } else if (event.key === "ArrowUp") {
          event.preventDefault();
          move(-1);
        }
      }}
      onContextMenu={(event) => event.preventDefault()}
    >
      {items.map((item) => (
        <button
          key={item.id}
          type="button"
          role="menuitem"
          className={[item.danger ? "menu-item menu-item-danger" : "menu-item", item.detail === undefined ? "" : "menu-item-detailed"].join(" ").trim()}
          aria-disabled={item.disabled === true}
          tabIndex={-1}
          onClick={() => {
            if (item.disabled) return;
            onClose();
            item.onSelect();
          }}
        >
          {item.detail === undefined ? (
            item.label
          ) : (
            <>
              <span>{item.label}</span>
              <span className="menu-item-detail">{item.detail}</span>
            </>
          )}
        </button>
      ))}
    </div>
  );
}
