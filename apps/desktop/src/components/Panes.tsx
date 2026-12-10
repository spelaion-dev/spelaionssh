import { type ReactNode, useRef } from "react";
import { useTranslation } from "react-i18next";
import { type Layout, MIN_SHARE } from "../panes";
import { Splitter } from "./Splitter";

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
  /** What a drag started from: the split's length in pixels and its sizes then. */
  const pressed = useRef<{ total: number; before: readonly number[] } | null>(null);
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

  const start = () => {
    const element = box.current;
    if (!element) return;
    const bounds = element.getBoundingClientRect();
    pressed.current = { total: layout.direction === "row" ? bounds.width : bounds.height, before: layout.sizes.slice() };
  };
  const move = (index: number, moved: number) => {
    const from = pressed.current;
    if (!from) return;
    const delta = from.total > 0 ? moved / from.total : 0;
    const sizes = from.before.slice();
    const a = (from.before[index] ?? 0) + delta;
    const b = (from.before[index + 1] ?? 0) - delta;
    if (a < MIN_SHARE || b < MIN_SHARE) return;
    sizes[index] = a;
    sizes[index + 1] = b;
    onSizes(path, sizes);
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
            <Splitter
              direction={layout.direction}
              className="pane-divider"
              label={t("panes.divider")}
              onStart={start}
              onMove={(moved) => move(index, moved)}
              onEnd={() => {
                pressed.current = null;
              }}
            />
          )}
        </div>
        );
      })}
    </div>
  );
}
