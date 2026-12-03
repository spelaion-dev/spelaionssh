// Copy and paste in the terminal, the parts that need no window (SSH-24, TERM-3): which keys
// copy, when a paste asks first, and what the question shows.

/** The longest a pasted line is shown in the question, in characters. */
export const PREVIEW_LINE_MAX = 200;
/** The most lines the question shows; the rest are counted. */
export const PREVIEW_LINES = 12;

/** Whether pasting `text` asks first: it holds a line break, so a shell may run what it holds
 *  line by line. A paste from the mouse asks the same as one from the keys. */
export function asksBeforePasting(text: string): boolean {
  return /[\r\n]/.test(text);
}

/** The lines of a paste, as the question shows them: each cut to `PREVIEW_LINE_MAX`, at most
 *  `PREVIEW_LINES`, and how many more there are. A last empty line (the text ends with a line
 *  break) is not one. */
export function pastePreview(text: string): { readonly lines: readonly string[]; readonly count: number; readonly more: number } {
  const all = text.split(/\r\n|\r|\n/);
  if (all.length > 1 && all[all.length - 1] === "") all.pop();
  const cut = (line: string) => {
    const chars = [...line];
    return chars.length > PREVIEW_LINE_MAX ? `${chars.slice(0, PREVIEW_LINE_MAX - 1).join("")}…` : line;
  };
  const lines = all.slice(0, PREVIEW_LINES).map(cut);
  return { lines, count: all.length, more: Math.max(0, all.length - PREVIEW_LINES) };
}

export type Platform = "windows" | "macos" | "linux";

export function platformOf(userAgent: string): Platform {
  if (/Windows/.test(userAgent)) return "windows";
  if (/Mac OS X|Macintosh/.test(userAgent)) return "macos";
  return "linux";
}

/** What a key press does with the clipboard in a terminal, as each system has it: Ctrl+Shift+C
 *  copies everywhere; on Windows Ctrl+C copies while text is selected (else it is the
 *  terminal's ^C), as Windows Terminal does; on macOS ⌘C. Pasting needs no key of its own: the
 *  system's paste (Ctrl+V, Ctrl+Shift+V, ⌘V) reaches the terminal as a paste, and is asked
 *  about there. */
/** Whether a key opens the terminal's search (SSH-49): Ctrl+Shift+F, ⌘F on macOS. Ctrl+F alone
 *  stays the terminal's: shells and editors use it. */
export function searchesOnKey(
  key: { readonly key: string; readonly ctrlKey: boolean; readonly shiftKey: boolean; readonly altKey: boolean; readonly metaKey: boolean },
  platform: Platform,
): boolean {
  if (key.altKey || key.key.toLowerCase() !== "f") return false;
  switch (platform) {
    case "macos":
      return key.metaKey && !key.ctrlKey;
    case "windows":
    case "linux":
      return key.ctrlKey && key.shiftKey && !key.metaKey;
    default: {
      const unknown: never = platform;
      return unknown;
    }
  }
}

export function copiesOnKey(
  key: { readonly key: string; readonly ctrlKey: boolean; readonly shiftKey: boolean; readonly altKey: boolean; readonly metaKey: boolean },
  platform: Platform,
  hasSelection: boolean,
): boolean {
  if (key.altKey || key.key.toLowerCase() !== "c") return false;
  switch (platform) {
    case "macos":
      return key.metaKey && !key.ctrlKey && hasSelection;
    case "windows":
      return key.ctrlKey && !key.metaKey && (key.shiftKey || hasSelection);
    case "linux":
      return key.ctrlKey && key.shiftKey && !key.metaKey;
    default: {
      const unknown: never = platform;
      return unknown;
    }
  }
}
