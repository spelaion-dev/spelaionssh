import { Fragment, useEffect, useLayoutEffect, useRef, useState } from "react";
import { type PointerAt, pointerMoved } from "../pointer.ts";
import { Icon } from "./Icons";

/** One item of a menu, its `id` its own whatever the others are: the focus and an open submenu
 *  follow it when the items change. Destructive ones come last and read in red. An item either does
 *  something, or holds a submenu that opens beside it (the title bar's Servers menu, SSH-235). */
export type MenuItem = {
  readonly id: string;
  readonly label: string;
  readonly danger?: boolean;
  readonly disabled?: boolean;
  /** Of an option, whether it is on: a mark before its label says so, and a screen reader. */
  readonly checked?: boolean;
  /** A second line, quieter: why it is disabled, for one. */
  readonly detail?: string;
  /** A line above it, keeping it apart from the items before. */
  readonly separatorBefore?: boolean;
} & ({ readonly onSelect: () => void; readonly items?: undefined } | { readonly items: readonly MenuItem[]; readonly onSelect?: undefined });

/** The menu's own items that can be chosen, not its submenu's. */
const OWN_ENABLED = ':scope > [role^="menuitem"]:not([aria-disabled="true"])';

/** What stays where it is when the items change: an item, and how far it is below the menu's top. */
type Anchor = { readonly item: HTMLElement; readonly below: number };

/** Whether `item` is whole in the part of `menu` that shows, a pixel of rounding aside. */
function inSight(menu: HTMLElement, item: HTMLElement): boolean {
  const view = menu.getBoundingClientRect();
  const box = item.getBoundingClientRect();
  return box.top >= view.top - 1 && box.bottom <= view.bottom + 1;
}

/** A context menu at a point of the window (docs/ui-guidelines.md, "Menus"), kept inside it: one
 *  taller than the window scrolls, and the arrows bring the focused item into sight (SSH-355).
 *  The arrows move between items, Enter or a click chooses one, and Escape, a click outside or
 *  the focus leaving closes it, giving the focus back to where it was. A submenu opens beside
 *  its item on a click, → or the pointer moving onto it; ← or Escape closes it alone, as
 *  scrolling the menu it opened from does, and choosing in it closes every menu (`onDone`, which
 *  only a submenu is given). Its items can change while it is open, and the window's size: it
 *  stays inside the window, and the focused item keeps the focus and its place (SSH-376). */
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
  const submenu = onDone !== undefined;
  const openSub = (id: string, button: HTMLElement) => {
    const box = button.getBoundingClientRect();
    setSub({ id, x: box.right, y: box.top, scrolled: ref.current?.scrollTop ?? 0 });
  };

  const own = () => [...(ref.current?.querySelectorAll<HTMLElement>(':scope > [role^="menuitem"]') ?? [])];
  // The item the keyboard is on: the focused one, or the one whose submenu has the focus.
  const onItem = () => own().find((item) => item === document.activeElement || (sub !== null && item.dataset.submenu === sub.id));
  const anchor = useRef<Anchor | null>(null);
  // The item the keyboard is on while it shows, else the first that shows: the menu was scrolled.
  const keepAnchor = () => {
    const menu = ref.current;
    if (!menu) return;
    const on = onItem();
    const item = on !== undefined && inSight(menu, on) ? on : own().find((each) => inSight(menu, each));
    anchor.current = item ? { item, below: item.getBoundingClientRect().top - menu.getBoundingClientRect().top } : null;
  };
  // The place, among the items that can be chosen, of the last one focused; none was yet.
  const lastAt = useRef<number | null>(null);

  // After every draw, as the items may have changed, and when the window's size does.
  const place = () => {
    const menu = ref.current;
    if (!menu) return;
    // Where it was asked for, moved back inside the window when it would leave it.
    const { width, height } = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(0, Math.min(x, window.innerWidth - width))}px`;
    menu.style.top = `${Math.max(0, Math.min(y, window.innerHeight - height))}px`;
    const focused = document.activeElement;
    if (returnTo.current !== null && (focused === null || focused === document.body || focused === returnTo.current)) {
      // The focused item is gone: the menu has the focus, never another item, which an Enter on
      // its way would choose. With nothing to choose until now, the first item has it.
      if (lastAt.current !== null) menu.focus({ preventScroll: true });
      else menu.querySelector<HTMLElement>(OWN_ENABLED)?.focus({ preventScroll: true });
    }
    const kept = anchor.current;
    if (kept?.item.isConnected) {
      const moved = kept.item.getBoundingClientRect().top - menu.getBoundingClientRect().top - kept.below;
      if (Math.abs(moved) >= 1) menu.scrollTop += moved;
      if (kept.item === onItem() && !inSight(menu, kept.item)) kept.item.scrollIntoView({ block: "nearest" });
    }
    keepAnchor();
    // Its submenu beside its item, wherever that is now.
    if (sub !== null) {
      const button = own().find((item) => item.dataset.submenu === sub.id);
      if (!button) setSub(null);
      else {
        const box = button.getBoundingClientRect();
        if (box.right !== sub.x || box.top !== sub.y || menu.scrollTop !== sub.scrolled) openSub(sub.id, button);
      }
    }
  };
  const placeRef = useRef(place);
  placeRef.current = place;
  useLayoutEffect(() => placeRef.current());
  useEffect(() => {
    const resized = () => placeRef.current();
    window.addEventListener("resize", resized);
    return () => window.removeEventListener("resize", resized);
  }, []);

  // Once, while it is open: a parent drawn again (a submenu's) does not move the focus back.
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
    // The focused item is gone: ↓ goes to the one now at its place, ↑ to the one before.
    const from = at >= 0 ? at : (lastAt.current ?? 0) - (step > 0 ? 1 : 0);
    const next = enabled[(((from + step) % enabled.length) + enabled.length) % enabled.length];
    next?.focus({ preventScroll: true });
    next?.scrollIntoView({ block: "nearest" });
    keepAnchor();
  };

  return (
    <div
      ref={ref}
      className="menu"
      role="menu"
      aria-label={label}
      tabIndex={-1}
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
      onFocus={(event) => {
        // A submenu's items are its own.
        const at = [...event.currentTarget.querySelectorAll(OWN_ENABLED)].indexOf(event.target);
        if (at < 0) return;
        lastAt.current = at;
        keepAnchor();
      }}
      onScroll={(event) => {
        keepAnchor();
        // A scroll is told at the next frame: one from before the submenu opened leaves it open.
        if (sub !== null && event.currentTarget.scrollTop !== sub.scrolled) setSub(null);
      }}
    >
      {items.map((item) => (
        <Fragment key={item.id}>
          {item.separatorBefore && <div role="separator" className="menu-separator" />}
          <button
            type="button"
            role={item.checked === undefined ? "menuitem" : "menuitemcheckbox"}
            aria-checked={item.checked}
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
            {item.checked !== undefined && <span className="menu-item-check">{item.checked && <Icon name="check" />}</span>}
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
