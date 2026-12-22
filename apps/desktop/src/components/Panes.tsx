import { type ReactNode, useRef } from "react";
import { useTranslation } from "react-i18next";
import { pixels } from "../filesPanel";
import { type Box, cssLength, type Layout, MIN_SHARE, type Place, placed } from "../panes";
import { Splitter } from "./Splitter";

/** A tab's panes (SSH-40), split or not, where its layout places them, with a divider between
 *  each two that drags to resize them (the keyboard does it too: Alt+Shift+arrows). `pane` draws
 *  one pane; `onSizes` is told a split's new sizes, by its path of child indexes. A zoomed tab
 *  draws only its focused pane, over the whole tab, and keeps the others' place and size.
 *
 *  The panes are one flat list, each known by its id: a split opened or closed around a pane
 *  leaves its element and its terminal's view as they are (SSH-290). A tab that is not split
 *  is drawn the same way, so its first split and its last close do too. */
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
  const { t } = useTranslation("shell");
  const box = useRef<HTMLDivElement>(null);
  /** The length in pixels of the split whose divider is dragged, and its sizes at the start. */
  const pressed = useRef<{ total: number; before: readonly number[] } | null>(null);
  const split = layout.kind === "split";

  const start = (divider: Divider) => {
    const element = box.current;
    if (!element) return;
    const bounds = element.getBoundingClientRect();
    const gap = pixels(getComputedStyle(element).getPropertyValue("--space-sm"));
    const tab = divider.direction === "row" ? bounds.width : bounds.height;
    pressed.current = { total: divider.along.share * tab + divider.along.gaps * gap, before: divider.sizes };
  };
  const move = ({ path, index }: Divider, moved: number) => {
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
    <div ref={box} className="panes">
      {placed(layout).map((place) => {
        switch (place.kind) {
          case "pane": {
            const here = place.id === focused;
            const shown = !zoomed || here;
            const over = zoomed && here;
            return (
              <div
                key={place.key}
                className={over ? "pane pane-zoomed" : "pane"}
                // Only a split says which of its panes has the focus.
                data-focused={split && here ? true : undefined}
                hidden={!shown}
                style={over ? undefined : placeStyle(place.box)}
              >
                {pane(place.id, shown)}
              </div>
            );
          }
          case "divider":
            return zoomed ? null : (
              <Splitter
                key={place.key}
                direction={place.direction}
                className="pane-divider"
                style={placeStyle(place.box)}
                label={t("panes.divider")}
                onStart={() => start(place)}
                onMove={(moved) => move(place, moved)}
                onEnd={() => {
                  pressed.current = null;
                }}
              />
            );
          default: {
            const unknown: never = place;
            return unknown;
          }
        }
      })}
    </div>
  );
}

type Divider = Extract<Place, { kind: "divider" }>;

/** Its place in the tab, as the layout says: data, not a size of the design. */
function placeStyle({ x, y, w, h }: Box) {
  return { left: cssLength(x), top: cssLength(y), width: cssLength(w), height: cssLength(h) };
}
