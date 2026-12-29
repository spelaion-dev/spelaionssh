// The page's side of the app's signed updates (SSH-76), the parts that need no window. The core
// side (`src-tauri/src/update.rs`) looks for an update, verifies it and installs it; the page
// only asks, shows what it answered, and passes on the person's choice.
import type { CommandError, LifeItem, UpdateCheckItem } from "./bindings";

/** What this window knows of updates. */
export type UpdateState =
  | { readonly kind: "unknown" }
  | { readonly kind: "checking" }
  | { readonly kind: "checked"; readonly result: UpdateCheckItem }
  | { readonly kind: "failed"; readonly text: string };

/** An update that can be installed, as the last check offered it. */
export type Offer = Extract<UpdateCheckItem, { kind: "available" }>;

/** The update the window may offer, when the last check found one. */
export function offered(state: UpdateState): Offer | null {
  switch (state.kind) {
    case "unknown":
    case "checking":
    case "failed":
      return null;
    case "checked":
      return state.result.kind === "available" ? state.result : null;
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** The steps of installing one, in the update dialog. */
export type InstallStep =
  | { readonly kind: "counting" }
  /** The question: `live` is every session it closes, which the answer names; `again` when one of
   *  them was opened after the person had answered it. */
  | { readonly kind: "confirm"; readonly live: readonly LifeItem[]; readonly again: boolean }
  | { readonly kind: "downloading"; readonly received: number; readonly total: number | null }
  | { readonly kind: "installing" }
  | { readonly kind: "refused"; readonly text: string }
  | { readonly kind: "failed"; readonly text: string };

/** The step after the core did not install it: the question again when a session is live that the
 *  person was not told of, else why, in `text`. */
export function notInstalled(error: CommandError, text: string): InstallStep {
  switch (error.kind) {
    case "liveSessions":
      return { kind: "confirm", live: error.live, again: true };
    case "updateRefused":
      return { kind: "refused", text };
    default:
      return { kind: "failed", text };
  }
}

/** Whether the dialog may be closed now: not while the update is downloading or installing. */
export function closable(step: InstallStep): boolean {
  switch (step.kind) {
    case "counting":
    case "confirm":
    case "refused":
    case "failed":
      return true;
    case "downloading":
    case "installing":
      return false;
    default: {
      const unknown: never = step;
      return unknown;
    }
  }
}

/** How much has arrived, in whole percent, when the size is known. */
export function percent(received: number, total: number | null): number | null {
  if (total === null || total <= 0) return null;
  return Math.min(100, Math.floor((received / total) * 100));
}

/** Bytes as megabytes with one decimal, as the progress text shows them. */
export function megabytes(bytes: number): string {
  return (bytes / 1_000_000).toFixed(1);
}

/** Whether this window looks for an update when it starts: the main window only, once, when
 *  the settings say so. */
export function checksOnStart(windowLabel: string, checkOnStart: boolean): boolean {
  return windowLabel === "main" && checkOnStart;
}
