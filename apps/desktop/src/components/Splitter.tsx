import type { CSSProperties, KeyboardEvent, PointerEvent as ReactPointerEvent } from "react";
import type { SeparatorValue } from "../filesPanel";

/** The app's one splitter (SSH-40, SSH-266): the gap between two things laid side by side
 *  (`row`, a vertical bar) or one above the other (`column`), transparent until the pointer is
 *  on it, dragged to resize them. `onMove` is told how many pixels it has moved since it was
 *  pressed. Given `onStep`, it takes the focus and the arrow keys along its axis move it; given
 *  `onReset`, a double click puts back the default; given `value`, it says where it stands. */
export function Splitter({
  direction,
  label,
  className,
  style,
  value,
  onStart,
  onMove,
  onEnd,
  onStep,
  onReset,
}: {
  direction: "row" | "column";
  label: string;
  /** More classes, after `splitter`. */
  className?: string;
  /** Where it is, when a layout places it. */
  style?: CSSProperties;
  value?: SeparatorValue;
  onStart?: () => void;
  onMove: (moved: number) => void;
  onEnd?: () => void;
  /** An arrow key: `-1` left or up, `1` right or down. */
  onStep?: (step: -1 | 1) => void;
  onReset?: () => void;
}) {
  const down = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    try {
      event.currentTarget.setPointerCapture(event.pointerId);
    } catch {
      // A pointer the system does not know (a synthetic one) has nothing to capture: the
      // window's listeners below follow it all the same.
    }
    const start = direction === "row" ? event.clientX : event.clientY;
    onStart?.();
    const move = (moving: PointerEvent) => onMove((direction === "row" ? moving.clientX : moving.clientY) - start);
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
      onEnd?.();
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  };
  const key = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!onStep || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const back = direction === "row" ? "ArrowLeft" : "ArrowUp";
    const forward = direction === "row" ? "ArrowRight" : "ArrowDown";
    if (event.key !== back && event.key !== forward) return;
    event.preventDefault();
    event.stopPropagation();
    onStep(event.key === back ? -1 : 1);
  };
  return (
    <div
      className={`splitter splitter-${direction}${className ? ` ${className}` : ""}`}
      style={style}
      role="separator"
      aria-orientation={direction === "row" ? "vertical" : "horizontal"}
      aria-label={label}
      aria-valuenow={value?.now}
      aria-valuemin={value?.min}
      aria-valuemax={value?.max}
      tabIndex={onStep ? 0 : undefined}
      onPointerDown={down}
      onKeyDown={onStep ? key : undefined}
      onDoubleClick={onReset}
    />
  );
}
