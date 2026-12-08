// Dragging files in the explorer (SSH-54, FILE-3), the logic that needs no window: between the
// local pane and a server's files, and from the system's file manager. A drag is the pointer's
// own (the app's other drags are too), so the webview's file drops stay Tauri's, with their
// paths, on every system.

/** Which side of the explorer: this machine's pane, or the server's (or container's) files. */
export type Side = "local" | "remote";

/** What is dragged: one entry of a side's folder. */
export type DragSource = { readonly side: Side; readonly folder: string; readonly name: string };

/** Where a drop lands: a side's folder, or a folder row in it (`name`). */
export type DropTarget = { readonly side: Side; readonly folder: string; readonly name: string | null };

/** What a drop does: a local entry dropped on the server's side is uploaded, a server's entry
 *  dropped on the local pane is downloaded there; anything else does nothing. */
export type DragAction = "upload" | "download" | null;

export function dragAction(from: Side, to: Side): DragAction {
  if (from === "local" && to === "remote") return "upload";
  if (from === "remote" && to === "local") return "download";
  return null;
}

/** How far the pointer moves, in pixels, before a press becomes a drag: less is a click. */
export const DRAG_THRESHOLD = 4;

export function startsDrag(dx: number, dy: number): boolean {
  return Math.hypot(dx, dy) >= DRAG_THRESHOLD;
}

/** The drop target an element is in, read from the `data-drop`, `data-folder` and `data-name`
 *  attributes of the nearest element that has them: a folder's row before its pane. */
export function dropTargetOf(element: { closest(selector: string): { getAttribute(name: string): string | null } | null } | null): DropTarget | null {
  const holder = element?.closest("[data-drop]") ?? null;
  if (!holder) return null;
  const side = holder.getAttribute("data-drop");
  const folder = holder.getAttribute("data-folder");
  if ((side !== "local" && side !== "remote") || folder === null) return null;
  return { side, folder, name: holder.getAttribute("data-name") };
}

/** A position the webview gives in physical pixels, in the page's CSS pixels. */
export function cssPoint(position: { readonly x: number; readonly y: number }, ratio: number): { readonly x: number; readonly y: number } {
  const scale = ratio > 0 ? ratio : 1;
  return { x: position.x / scale, y: position.y / scale };
}
