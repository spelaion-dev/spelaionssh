import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";
import { barHoldsTexts, pixels } from "../filesPanel";
import { Icon, type IconName } from "./Icons";

/** The width of each tick box with its text, by that text: known while it shows as an icon. */
type TextWidths = Map<string, number>;

const TOGGLE = "[data-bar-toggle]";
const nameOf = (toggle: Element) => toggle.getAttribute("aria-label") ?? toggle.textContent;
const focusable = (toggle: Element | null | undefined) =>
  toggle instanceof HTMLButtonElement ? toggle : toggle?.querySelector("input");

/** Whether `bar` holds its controls with its tick boxes' texts, `null` when that cannot be told:
 *  the bar is not drawn, or a tick box is an icon whose text was not measured yet. */
function holdsTexts(bar: HTMLElement, widths: TextWidths): boolean | null {
  const width = bar.getBoundingClientRect().width;
  if (width === 0) return bar.hasAttribute("data-narrow") ? false : null;
  const controls: number[] = [];
  let chrome = 0;
  for (const control of bar.children) {
    const own = control.getBoundingClientRect().width;
    if (control.matches(".files-path")) {
      const style = getComputedStyle(control);
      chrome = [style.paddingLeft, style.paddingRight, style.borderLeftWidth, style.borderRightWidth].reduce((sum, part) => sum + pixels(part), 0);
    } else if (!control.matches(TOGGLE)) {
      controls.push(own);
    } else if (control instanceof HTMLButtonElement) {
      const text = widths.get(nameOf(control));
      if (text === undefined) return null;
      controls.push(text);
    } else {
      widths.set(nameOf(control), own);
      controls.push(own);
    }
  }
  const style = getComputedStyle(bar);
  return barHoldsTexts(width - pixels(style.paddingLeft) - pixels(style.paddingRight), controls, pixels(style.columnGap), chrome);
}

/** Whether a file list's path bar is too narrow for its tick boxes' texts, so they show as icon
 *  buttons (SSH-380), followed as the bar, its other controls and its `language` change. The
 *  focus stays on a tick box that becomes a button, and the other way round. */
export function useNarrowBar(language: string): { readonly bar: RefObject<HTMLFormElement | null>; readonly narrow: boolean } {
  const bar = useRef<HTMLFormElement>(null);
  const [narrow, setNarrow] = useState(false);
  const widths = useRef<TextWidths>(new Map());
  const focused = useRef<string | null>(null);
  const measure = () => {
    const element = bar.current;
    if (!element) return;
    // With a text not measured yet the tick boxes show, are measured before they are painted, and
    // go back to icons if they do not fit.
    const next = holdsTexts(element, widths.current) === false;
    if (next === element.hasAttribute("data-narrow")) return;
    focused.current = document.activeElement?.closest(TOGGLE)?.getAttribute("data-bar-toggle") ?? null;
    if (!element.contains(document.activeElement)) focused.current = null;
    setNarrow(next);
  };
  useLayoutEffect(() => {
    if (focused.current !== null) focusable(bar.current?.querySelector(`[data-bar-toggle="${focused.current}"]`))?.focus({ preventScroll: true });
    focused.current = null;
    measure();
  }, [narrow, language]);
  useEffect(() => {
    // The path field takes the room the others leave: its width tells of any change in them.
    const path = bar.current?.querySelector(".files-path");
    if (!path) return;
    const observer = new ResizeObserver(measure);
    observer.observe(path);
    return () => observer.disconnect();
  }, []);
  return { bar, narrow };
}

/** An option of a path bar that is on or off: a tick box with its text, or an icon button with it
 *  as its name and tooltip where the bar is `narrow`. */
export function BarToggle({
  which,
  icon,
  label,
  on,
  narrow,
  onChange,
}: {
  which: "hidden" | "follow";
  icon: IconName;
  label: string;
  on: boolean;
  narrow: boolean;
  onChange: (on: boolean) => void;
}) {
  if (narrow) {
    return (
      <button type="button" className={`icon-button files-${which}`} data-bar-toggle={which} aria-pressed={on} aria-label={label} title={label} onClick={() => onChange(!on)}>
        <Icon name={icon} />
      </button>
    );
  }
  return (
    <label className={`check-field files-${which}`} data-bar-toggle={which}>
      <input type="checkbox" className="checkbox" checked={on} onChange={(event) => onChange(event.target.checked)} />
      <span>{label}</span>
    </label>
  );
}
