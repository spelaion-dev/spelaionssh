import { Fragment, useEffect, useLayoutEffect, useRef, useState } from "react";
import { type PointerAt, pointerMoved } from "../pointer.ts";
import { Icon } from "./Icons";

/** One item of a menu; destructive ones come last and read in red. An item either does
 *  something, or holds a submenu that opens beside it (the title bar's Servers menu, SSH-235). */
export type MenuItem = {
  readonly id: string;
  readonly label: string;
  readonly danger?: boolean;
  readonly disabled?: boolean;
  /** A second line, quieter: why it is disabled, for one. */
  readonly detail?: string;
  /** A line above it, keeping it apart from the items before. */
  readonly separatorBefore?: boolean;
} & ({ readonly onSelect: () => void; readonly items?: undefined } | { readonly items: readonly MenuItem[]; readonly onSelect?: undefined });

/** The menu's own items that can be chosen, not its submenu's. */
const OWN_ENABLED = ':scope > [role="menuitem"]:not([aria-disabled="true"])';

/** A context menu at a point of the window (docs/ui-guidelines.md, "Menus"), kept inside it: one
 *  taller than the window scrolls, and the arrows bring the focused item into sight (SSH-355).
 *  The arrows move between items, Enter or a click chooses one, and Escape, a click outside or
 *  the focus leaving closes it, giving the focus back to where it was. A submenu opens beside
 *  its item on a click, → or the pointer moving onto it; ← or Escape closes it alone, as
 *  scrolling the menu it opened from does, and choosing in it closes every menu (`onDone`, which
 *  only a submenu is given). */
export function Menu({
  x,
  y,
  label,
  items,
  onClose,
  onDone,
}: {
  x: number;
  y: number;
  label: string;
  items: readonly MenuItem[];
  onClose: () => void;
  onDone?: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const returnTo = useRef<Element | null>(null);
  const [sub, setSub] = useState<{ readonly id: string; readonly x: number; readonly y: number; readonly scrolled: number } | null>(null);
  const pointer = useRef<PointerAt | null>(null);
  const done = onDone ?? onClose;
  const openSub = (id: string, button: HTMLElement) => {
    const box = button.getBoundingClientRect();
    setSub({ id, x: box.right, y: box.top, scrolled: ref.current?.scrollTop ?? 0 });
  };

  // Placed where it was asked for, moved back inside the window when it would leave it.
  useLayoutEffect(() => {
    const menu = ref.current;
    if (!menu) return;
    const { width, height } = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(0, Math.min(x, window.innerWidth - width))}px`;
    menu.style.top = `${Math.max(0, Math.min(y, window.innerHeight - height))}px`;
  }, [x, y]);

  // Once, while it is open: a parent drawn again (a submenu's) does not move the focus back.
  const submenu = onDone !== undefined;
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useEffect(() => {
    returnTo.current = document.activeElement;
    ref.current?.querySelector<HTMLElement>(OWN_ENABLED)?.focus();
    const close = () => closeRef.current();
    const outside = (event: PointerEvent) => {
      if (!ref.current?.contains(event.target as Node)) close();
    };
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("blur", close);
      // Back on its item, a submenu never scrolls the menu under it, whose scroll may have closed it.
      if (returnTo.current instanceof HTMLElement && returnTo.current.isConnected) returnTo.current.focus({ preventScroll: submenu });
    };
  }, [submenu]);

  const move = (step: number) => {
    setSub(null);
    const enabled = [...(ref.current?.querySelectorAll<HTMLElement>(OWN_ENABLED) ?? [])];
    if (enabled.length === 0) return;
    const at = enabled.indexOf(document.activeElement as HTMLElement);
    const next = enabled[(at + step + enabled.length) % enabled.length];
    next?.focus({ preventScroll: true });
    next?.scrollIntoView({ block: "nearest" });
  };

  return (
    <div
      ref={ref}
      className="menu"
      role="menu"
      aria-label={label}
      onKeyDown={(event) => {
        // A submenu's keys are its own.
        if ((event.target as Element).closest('[role="menu"]') !== event.currentTarget) return;
        if (event.key === "Tab") {
          event.preventDefault();
          done();
        } else if (event.key === "Escape" || (event.key === "ArrowLeft" && submenu)) {
          event.preventDefault();
          onClose();
        } else if (event.key === "ArrowRight" && event.target instanceof HTMLElement && event.target.dataset.submenu !== undefined) {
          event.preventDefault();
          openSub(event.target.dataset.submenu, event.target);
        } else if (event.key === "ArrowDown") {
          event.preventDefault();
          move(1);
        } else if (event.key === "ArrowUp") {
          event.preventDefault();
          move(-1);
        }
      }}
      onContextMenu={(event) => event.preventDefault()}
      onScroll={(event) => {
        // A scroll is told at the next frame: one from before the submenu opened leaves it open.
        if (sub !== null && event.currentTarget.scrollTop !== sub.scrolled) setSub(null);
      }}
    >
      {items.map((item) => (
        <Fragment key={item.id}>
          {item.separatorBefore && <div role="separator" className="menu-separator" />}
          <button
            type="button"
            role="menuitem"
            className={[item.danger ? "menu-item menu-item-danger" : "menu-item", item.detail === undefined ? "" : "menu-item-detailed"].join(" ").trim()}
            aria-disabled={item.disabled === true}
            aria-haspopup={item.items === undefined ? undefined : "menu"}
            aria-expanded={item.items === undefined ? undefined : sub?.id === item.id}
            data-submenu={item.items === undefined ? undefined : item.id}
            tabIndex={-1}
            onMouseMove={(event) => {
              // An item that scrolls under a resting pointer opens nothing.
              const { screenX, screenY } = event;
              const moved = pointerMoved(pointer.current, { screenX, screenY });
              pointer.current = { screenX, screenY };
              if (!moved) return;
              if (item.items === undefined || item.disabled) setSub(null);
              else if (sub?.id !== item.id) openSub(item.id, event.currentTarget);
            }}
            onClick={(event) => {
              if (item.disabled) return;
              if (item.items !== undefined) {
                openSub(item.id, event.currentTarget);
                return;
              }
              done();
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
            {item.items !== undefined && (
              <span className="menu-item-more" aria-hidden="true">
                <Icon name="chevronClosed" />
              </span>
            )}
          </button>
          {item.items !== undefined && sub?.id === item.id && (
            <Menu x={sub.x} y={sub.y} label={item.label} items={item.items} onClose={() => setSub(null)} onDone={done} />
          )}
        </Fragment>
      ))}
    </div>
  );
}
