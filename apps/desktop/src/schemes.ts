// Color schemes on the page (SSH-49, TERM-4): which scheme a session uses, and the terminal's
// colors from it. The configuration reads and writes every scheme; nothing here decides what a
// scheme may hold, only which one applies and how xterm.js takes it.
import type { SchemeColors, SchemeItem } from "./bindings";

/** The default that follows the app's theme. */
export const SYSTEM_SCHEME = "system";

/** The 16 colors' names, in the order a scheme keeps them. */
export const ANSI_NAMES = [
  "black",
  "red",
  "green",
  "yellow",
  "blue",
  "magenta",
  "cyan",
  "white",
  "brightBlack",
  "brightRed",
  "brightGreen",
  "brightYellow",
  "brightBlue",
  "brightMagenta",
  "brightCyan",
  "brightWhite",
] as const;

/** What xterm.js takes as its theme. */
export type TerminalColors = { readonly [key: string]: string };

/** xterm.js's theme of a scheme. */
export function terminalColors(colors: SchemeColors): TerminalColors {
  const theme: Record<string, string> = {
    background: colors.background,
    foreground: colors.foreground,
    cursor: colors.cursor,
    cursorAccent: colors.background,
    selectionBackground: colors.selection,
  };
  ANSI_NAMES.forEach((name, index) => {
    const color = colors.ansi[index];
    if (color) theme[name] = color;
  });
  return theme;
}

/** The scheme a session uses: `null` for the app's own of its theme. `missing` is the name the
 *  files gave that the person does not have: their default is used, and the tab says so. */
export type SchemeChoice = { readonly scheme: SchemeItem | null; readonly missing: string | null };

/** The scheme of `wanted` (what the files name), else of `fallback` (the settings' default). */
export function chooseScheme(schemes: readonly SchemeItem[], wanted: string | null, fallback: string): SchemeChoice {
  const find = (id: string) => schemes.find((scheme) => scheme.id === id) ?? null;
  const byDefault = () => (fallback === SYSTEM_SCHEME ? null : find(fallback));
  if (wanted === null) return { scheme: byDefault(), missing: null };
  if (wanted === SYSTEM_SCHEME) return { scheme: null, missing: null };
  const found = find(wanted);
  return found ? { scheme: found, missing: null } : { scheme: byDefault(), missing: wanted };
}

/** A copy of `scheme` for the person to change: a free id and its name marked as a copy. */
export function duplicateOf(scheme: SchemeItem, taken: readonly string[], copyName: string): { id: string; colors: SchemeColors } {
  const base = scheme.id.replace(/-copy(-\d+)?$/, "");
  let id = `${base}-copy`;
  for (let n = 2; taken.includes(id); n++) id = `${base}-copy-${n}`;
  return { id, colors: { ...scheme.colors, ansi: [...scheme.colors.ansi], name: copyName } };
}

/** Whether `text` is a color a scheme takes: `#rrggbb` or `#rrggbbaa`. */
export function isColor(text: string): boolean {
  return /^#([0-9a-f]{6}|[0-9a-f]{8})$/i.test(text);
}
