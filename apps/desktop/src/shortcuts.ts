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
