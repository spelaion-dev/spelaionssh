// The app's keys, in one place (docs/ui-guidelines.md, "Shortcuts"). A text that mentions a key
// interpolates it (`{{shortcut}}`): keys are never written in a translation.

/** A shortcut: Ctrl (Cmd on macOS) and one key. */
export type Shortcut = { readonly key: string };

export const SHORTCUTS = {
  /** Hide the side panel, or bring it back. */
  toggleSidePanel: { key: "B" },
  /** Open the settings. */
  openSettings: { key: "," },
  /** Close the tab in front (asking first when its session is live); in the Settings dialog,
   *  close it. */
  closeTab: { key: "W" },
  /** The next tab, and the one before. */
  nextTab: { key: "PageDown" },
  previousTab: { key: "PageUp" },
} as const satisfies Record<string, Shortcut>;

/** The keys of a focused list of the side panel (the connections), by `e.key`, with no Ctrl. */
export const LIST_KEYS = {
  /** Open the selected connection in a tab. */
  open: "Enter",
  /** Edit the selected connection. */
  edit: "F2",
  /** Delete the selected connection, after its confirmation. */
  delete: "Delete",
  /** Open the selected connection's menu: the menu key, or Shift+F10. */
  menu: "ContextMenu",
  menuWithShift: "F10",
} as const;

const isMac = /Mac|iPhone|iPad/.test(navigator.platform);

/** The keys as the reader's system writes them: `Ctrl+B`, or `⌘B` on macOS. */
export function shortcutText(shortcut: Shortcut): string {
  return isMac ? `⌘${shortcut.key}` : `Ctrl+${shortcut.key}`;
}

/** Whether a key press is the shortcut: Ctrl or Cmd, no Shift or Alt (Ctrl+Alt is AltGr on
 *  Windows), and the key by `e.key`. */
export function matches(event: KeyboardEvent, shortcut: Shortcut): boolean {
  return (
    (event.ctrlKey || event.metaKey) &&
    !event.shiftKey &&
    !event.altKey &&
    event.key.toLowerCase() === shortcut.key.toLowerCase()
  );
}

/** What a pane key does (SSH-40). */
export type PaneAction =
  | { readonly kind: "split"; readonly direction: "row" | "column" }
  | { readonly kind: "close" }
  | { readonly kind: "zoom" }
  | { readonly kind: "focus"; readonly side: "left" | "right" | "up" | "down" }
  | { readonly kind: "resize"; readonly side: "left" | "right" | "up" | "down" }
  | { readonly kind: "swap"; readonly side: "left" | "right" | "up" | "down" }
  /** The host's containers beside the focused pane, or not (SSH-95). */
  | { readonly kind: "containers" };

/** A pane key: its modifiers (Ctrl stands for Cmd on macOS), and `e.key`. */
export type PaneKey = {
  readonly ctrl: boolean;
  readonly alt: boolean;
  readonly shift: boolean;
  readonly key: string;
  readonly action: PaneAction;
};

const ARROWS = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" } as const;

/** The split panes' keys, as Windows Terminal has them. They act in a focused terminal too: the
 *  terminal lets them through instead of sending them. */
export const PANE_KEYS: readonly PaneKey[] = [
  { ctrl: false, alt: true, shift: true, key: "+", action: { kind: "split", direction: "row" } },
  { ctrl: false, alt: true, shift: true, key: "=", action: { kind: "split", direction: "row" } },
  { ctrl: false, alt: true, shift: true, key: "_", action: { kind: "split", direction: "column" } },
  { ctrl: false, alt: true, shift: true, key: "-", action: { kind: "split", direction: "column" } },
  { ctrl: true, alt: false, shift: true, key: "W", action: { kind: "close" } },
  { ctrl: true, alt: false, shift: true, key: "Enter", action: { kind: "zoom" } },
  { ctrl: true, alt: false, shift: true, key: "K", action: { kind: "containers" } },
  ...Object.entries(ARROWS).flatMap(([key, side]): PaneKey[] => [
    { ctrl: false, alt: true, shift: false, key, action: { kind: "focus", side } },
    { ctrl: false, alt: true, shift: true, key, action: { kind: "resize", side } },
    { ctrl: true, alt: true, shift: false, key, action: { kind: "swap", side } },
  ]),
];

/** The pane action of a key press, or `null`. */
export function paneKey(event: Pick<KeyboardEvent, "ctrlKey" | "metaKey" | "altKey" | "shiftKey" | "key">): PaneAction | null {
  const ctrl = event.ctrlKey || event.metaKey;
  const found = PANE_KEYS.find(
    (candidate) =>
      candidate.ctrl === ctrl &&
      candidate.alt === event.altKey &&
      candidate.shift === event.shiftKey &&
      candidate.key.toLowerCase() === event.key.toLowerCase(),
  );
  return found?.action ?? null;
}

/** A pane key as the reader's system writes it: `Alt+Shift+-`, `Ctrl+Shift+Enter`. */
export function paneKeyText(key: PaneKey): string {
  const parts = [key.ctrl ? (isMac ? "⌘" : "Ctrl") : null, key.shift ? "Shift" : null, key.alt ? (isMac ? "⌥" : "Alt") : null];
  return [...parts.filter((part) => part !== null), key.key.replace("Arrow", "")].join("+");
}
