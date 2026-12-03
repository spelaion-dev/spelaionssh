import { type PointerEvent as ReactPointerEvent, type ReactNode, useRef } from "react";
import { useTranslation } from "react-i18next";
import { type Layout, MIN_SHARE } from "../panes";

/** A split tab's panes (SSH-40), laid out as its layout says, with a divider between each two
 *  that drags to resize them (the keyboard does it too: Alt+Shift+arrows). `pane` draws one
 *  pane; `onSizes` is told a split's new sizes, by its path of child indexes. A zoomed tab
 *  draws only its focused pane, over the whole tab, and keeps the others' place and size. */
export function Panes({
  layout,
  zoomed,
  focused,
  pane,
  onSizes,
}: {
  layout: Layout;
  zoomed: boolean;
  focused: number;
  pane: (id: number, shown: boolean) => ReactNode;
  onSizes: (path: readonly number[], sizes: readonly number[]) => void;
}) {
  return (
    <div className="panes">
      <Node layout={layout} path={[]} zoomed={zoomed} focused={focused} pane={pane} onSizes={onSizes} />
    </div>
  );
}

function Node({
  layout,
  path,
  zoomed,
  focused,
  pane,
  onSizes,
}: {
  layout: Layout;
  path: readonly number[];
  zoomed: boolean;
  focused: number;
  pane: (id: number, shown: boolean) => ReactNode;
  onSizes: (path: readonly number[], sizes: readonly number[]) => void;
}) {
  const { t } = useTranslation("shell");
  const box = useRef<HTMLDivElement>(null);
  if (layout.kind === "pane") {
    const shown = !zoomed || layout.id === focused;
    const zoomedHere = zoomed && layout.id === focused;
    return (
      <div
        className={zoomedHere ? "pane pane-zoomed" : "pane"}
        data-focused={layout.id === focused ? true : undefined}
        hidden={!shown}
      >
        {pane(layout.id, shown)}
      </div>
    );
  }

  const drag = (index: number, event: ReactPointerEvent<HTMLDivElement>) => {
    const element = box.current;
    if (!element) return;
    event.preventDefault();
    const handle = event.currentTarget;
    handle.setPointerCapture(event.pointerId);
    const bounds = element.getBoundingClientRect();
    const total = layout.direction === "row" ? bounds.width : bounds.height;
    const start = layout.direction === "row" ? event.clientX : event.clientY;
    const before = layout.sizes.slice();
    const move = (moving: PointerEvent) => {
      const now = layout.direction === "row" ? moving.clientX : moving.clientY;
      const delta = total > 0 ? (now - start) / total : 0;
      const sizes = before.slice();
      const a = (before[index] ?? 0) + delta;
      const b = (before[index + 1] ?? 0) - delta;
      if (a < MIN_SHARE || b < MIN_SHARE) return;
      sizes[index] = a;
      sizes[index + 1] = b;
      onSizes(path, sizes);
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  };

  return (
    <div ref={box} className={`pane-split pane-split-${layout.direction}`}>
      {layout.children.map((child, index) => {
        // Its share of the split, as the layout says: data, not a size of the design.
        const share = layout.sizes[index];
        return (
        // The children of a split are its places: index is their identity.
        <div key={index} className="pane-slot" style={{ flexGrow: share }}>
          <Node
            layout={child}
            path={[...path, index]}
            zoomed={zoomed}
            focused={focused}
            pane={pane}
            onSizes={onSizes}
          />
          {index < layout.children.length - 1 && !zoomed && (
            <div
              className="pane-divider"
              role="separator"
              aria-orientation={layout.direction === "row" ? "vertical" : "horizontal"}
              aria-label={t("panes.divider")}
              onPointerDown={(event) => drag(index, event)}
            />
          )}
        </div>
        );
      })}
    </div>
  );
}
