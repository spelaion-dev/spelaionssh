import { type FormEvent, type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { type BarForm, barForm, pixels } from "../filesPanel";
import { Icon, type IconName } from "./Icons";
import { Menu, type MenuItem } from "./Menu";

/** The controls of a path bar, the ones that stay beside its menu's button longest first. */
const STAYING = ["hide", "up", "hidden", "follow", "new-folder", "local-toggle", "compare"] as const;
type ControlId = (typeof STAYING)[number];

/** A control of a path bar, the same in the bar and in its menu. A `tickBox` shows its text where
 *  the bar has room for it; the others are always icon buttons, their label a name and a tooltip. */
export type BarControl = { readonly id: ControlId; readonly icon: IconName; readonly label: string } & (
  | { readonly kind: "tickBox" | "switch"; readonly on: boolean; readonly onChange: (on: boolean) => void }
  /** `lacks` says why it cannot be chosen, when there is a reason to give. */
  | { readonly kind: "action"; readonly tooltip?: string; readonly disabled?: boolean; readonly lacks?: string | null; readonly onSelect: () => void }
);

/** The button of the bar's menu, among its controls. */
const MORE = "more";

const sameForm = (one: BarForm, other: BarForm) =>
  one.kind === other.kind && (one.kind !== "menu" || other.kind !== "menu" || one.stay === other.stay);

/** What the bar has room for. A tick box's text is measured while it shows, and kept in `texts`; one
 *  not measured yet asks for the form that shows it, which is measured before it is painted. */
function fittingForm(bar: HTMLElement, controls: readonly BarControl[], texts: Map<string, number>): BarForm {
  for (const box of bar.querySelectorAll<HTMLElement>("label[data-bar-control]")) texts.set(box.textContent, box.getBoundingClientRect().width);
  const boxes: number[] = [];
  for (const control of controls) {
    if (control.kind !== "tickBox") continue;
    const text = texts.get(control.label);
    if (text === undefined) return { kind: "texts" };
    boxes.push(text);
  }
  const style = getComputedStyle(bar);
  const path = bar.querySelector(".files-path");
  const field = path === null ? null : getComputedStyle(path);
  return barForm({
    width: bar.getBoundingClientRect().width - pixels(style.paddingLeft) - pixels(style.paddingRight),
    texts: boxes,
    buttons: controls.length - boxes.length,
    icon: bar.querySelector(".icon-button")?.getBoundingClientRect().width ?? 0,
    gap: pixels(style.columnGap),
    chrome: field === null ? 0 : [field.paddingLeft, field.paddingRight, field.borderLeftWidth, field.borderRightWidth].reduce((sum, part) => sum + pixels(part), 0),
    path: pixels(style.getPropertyValue("--files-path-min-w")),
  });
}

/** The bar over a list of files (docs/ui-guidelines.md, "Checkboxes and options"): its path field
 *  (`children`) and its `controls`, "up" before the field and the others after it, in their order.
 *  Every control is within reach at any width: where their texts do not fit the tick boxes are icon
 *  buttons (SSH-380), and where those do not either, what is left out is in a menu, its button before
 *  "hide" (SSH-385). The focus stays on a control that changes, and passes to the menu's button when
 *  the control goes to the menu. */
export function FilesBar({ controls, onSubmit, children }: { controls: readonly BarControl[]; onSubmit: () => void; children: ReactNode }) {
  const { t } = useTranslation("shell");
  const bar = useRef<HTMLFormElement>(null);
  const [form, setForm] = useState<BarForm>({ kind: "texts" });
  const [menu, setMenu] = useState<{ readonly x: number; readonly y: number } | null>(null);
  const texts = useRef(new Map<string, number>());
  /** The control that had the focus when the form changed. */
  const focused = useRef<string | null>(null);
  /** The control whose focus the menu's button has, until the person moves it. */
  const cameFrom = useRef<string | null>(null);

  const staying = new Set<ControlId>(
    form.kind === "menu" ? STAYING.filter((id) => controls.some((control) => control.id === id)).slice(0, form.stay) : STAYING,
  );
  const inMenu = controls.filter((control) => !staying.has(control.id));

  const find = (id: string | null) => {
    const element = id === null ? null : bar.current?.querySelector<HTMLElement>(`[data-bar-control="${id}"]`);
    return (element instanceof HTMLLabelElement ? element.control : element) ?? null;
  };
  const measure = () => {
    const element = bar.current;
    // Not drawn, it has no width: it stays as it was.
    if (!element || element.getBoundingClientRect().width === 0) return;
    const next = fittingForm(element, controls, texts.current);
    if (sameForm(next, form)) return;
    const active = document.activeElement;
    if (element.contains(active)) focused.current = active?.closest<HTMLElement>("[data-bar-control]")?.dataset.barControl ?? null;
    // The menu goes with its button, and leaves the focus in the bar; a menu that stays keeps it.
    else if (menu !== null && next.kind !== "menu" && active?.closest(".menu")) focused.current = MORE;
    if (next.kind !== "menu") setMenu(null);
    setForm(next);
  };
  const measureRef = useRef(measure);
  measureRef.current = measure;
  const names = controls.map((control) => `${control.id}:${control.label}`).join("|");
  useLayoutEffect(() => {
    const was = focused.current;
    focused.current = null;
    if (was !== null) {
      const wanted = was === MORE ? (cameFrom.current ?? MORE) : was;
      const button = find(MORE);
      const target = find(wanted) ?? button ?? bar.current?.querySelector<HTMLElement>("button") ?? null;
      target?.focus({ preventScroll: true });
      cameFrom.current = target === button && wanted !== MORE ? wanted : null;
    }
    measureRef.current();
  }, [form, names]);
  useEffect(() => {
    // The path field takes the room the others leave: its width tells of any change in them.
    const element = bar.current;
    const path = element?.querySelector(".files-path");
    if (!element || !path) return;
    const observer = new ResizeObserver(() => measureRef.current());
    observer.observe(element);
    observer.observe(path);
    return () => observer.disconnect();
  }, []);

  const drawn = (control: BarControl) => {
    if (!staying.has(control.id)) return null;
    const { id, icon, label } = control;
    switch (control.kind) {
      case "tickBox":
        if (form.kind === "texts") {
          return (
            <label key={id} className={`check-field files-${id}`} data-bar-control={id}>
              <input type="checkbox" className="checkbox" checked={control.on} onChange={(event) => control.onChange(event.target.checked)} />
              <span>{label}</span>
            </label>
          );
        }
        return <BarSwitch key={id} control={control} />;
      case "switch":
        return <BarSwitch key={id} control={control} />;
      case "action":
        return (
          <button
            key={id}
            type="button"
            className={`icon-button files-${id}`}
            data-bar-control={id}
            aria-label={label}
            title={control.lacks ?? control.tooltip ?? label}
            disabled={control.disabled === true}
            onClick={control.onSelect}
          >
            <Icon name={icon} />
          </button>
        );
      default: {
        const unknown: never = control;
        return unknown;
      }
    }
  };
  const after = controls.filter((control) => control.id !== "up" && control.id !== "hide");

  return (
    <>
      <form
        ref={bar}
        className="files-bar"
        data-narrow={form.kind === "texts" ? undefined : ""}
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          onSubmit();
        }}
      >
        {controls.filter((control) => control.id === "up").map(drawn)}
        {children}
        {after.map(drawn)}
        {form.kind === "menu" && (
          <button
            type="button"
            className="icon-button files-more"
            data-bar-control={MORE}
            aria-label={t("files.more")}
            title={t("files.more")}
            aria-haspopup="menu"
            aria-expanded={menu !== null}
            onBlur={() => {
              cameFrom.current = null;
            }}
            onClick={(event) => {
              const box = event.currentTarget.getBoundingClientRect();
              setMenu({ x: box.left, y: box.bottom });
            }}
          >
            <Icon name="more" />
          </button>
        )}
        {controls.filter((control) => control.id === "hide").map(drawn)}
      </form>
      {form.kind === "menu" && menu !== null && (
        <Menu
          x={menu.x}
          y={menu.y}
          label={t("files.more")}
          // The focus is back in the bar before the item acts, so what it does to the bar or the
          // panel finds it there.
          items={menuItems(inMenu, () => find(MORE)?.focus({ preventScroll: true }))}
          onClose={() => setMenu(null)}
        />
      )}
    </>
  );
}

/** An option of the bar as an icon button. */
function BarSwitch({ control }: { control: Extract<BarControl, { kind: "tickBox" | "switch" }> }) {
  const { id, icon, label, on, onChange } = control;
  return (
    <button type="button" className={`icon-button files-${id}`} data-bar-control={id} aria-pressed={on} aria-label={label} title={label} onClick={() => onChange(!on)}>
      <Icon name={icon} />
    </button>
  );
}

/** The menu of what does not fit: what acts on the folder, then the options, ticked when on, then
 *  "hide", each group apart. `before` runs before an item acts. */
function menuItems(controls: readonly BarControl[], before: () => void): readonly MenuItem[] {
  const item = (control: BarControl): MenuItem => {
    const { id, label } = control;
    if (control.kind === "action") {
      const { disabled, lacks, onSelect } = control;
      return { id, label, disabled: disabled === true, ...(typeof lacks === "string" ? { detail: lacks } : {}), onSelect: () => (before(), onSelect()) };
    }
    const { on, onChange } = control;
    return { id, label, checked: on, onSelect: () => (before(), onChange(!on)) };
  };
  const groups = [
    controls.filter((control) => control.kind === "action" && control.id !== "hide"),
    controls.filter((control) => control.kind !== "action"),
    controls.filter((control) => control.id === "hide"),
  ];
  return groups
    .filter((group) => group.length > 0)
    .flatMap((group, at) => group.map((control, place) => ({ ...item(control), separatorBefore: at > 0 && place === 0 })));
}
