import { type RefObject, useEffect, useState } from "react";
import { fittingColumns, pixels } from "../filesPanel";

/** The columns after the name, in order, by the tokens that size them. */
const COLUMN_TOKENS = ["--files-col-size", "--files-col-date", "--files-col-mode"] as const;

/** How many of a list's `count` columns after the name fit in `list`'s width (SSH-266), as its
 *  tokens size them, followed as the list is resized: the rest are hidden from the right. */
export function useFittingColumns(list: RefObject<HTMLElement | null>, count: number): number {
  const [fitting, setFitting] = useState(count);
  useEffect(() => {
    const element = list.current;
    if (!element) return;
    const measure = () => {
      const style = getComputedStyle(element);
      const token = (name: string) => pixels(style.getPropertyValue(name));
      // A row's padding on each side, and its inset from the list's edges (`.files-row`).
      const chrome = 2 * (token("--space-md") + token("--space-xs"));
      const widths = COLUMN_TOKENS.slice(0, count).map(token);
      setFitting(fittingColumns(element.clientWidth, widths, token("--files-name-min-w"), token("--space-md"), chrome));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [list, count]);
  return fitting;
}
