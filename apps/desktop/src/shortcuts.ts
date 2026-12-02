// The app's keys, in one place (docs/ui-guidelines.md, "Shortcuts"). A text that mentions a key
// interpolates it (`{{shortcut}}`): keys are never written in a translation.

/** A shortcut: Ctrl (Cmd on macOS) and one key. */
export type Shortcut = { readonly key: string };

export const SHORTCUTS = {
  /** Hide the side panel, or bring it back. */
  toggleSidePanel: { key: "B" },
} as const satisfies Record<string, Shortcut>;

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
