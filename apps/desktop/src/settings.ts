// The settings' logic that needs no window (SSH-48): which control a refused setting belongs
// to, and what a number typed in the page is. The configuration reads, checks and saves the
// file; every window applies what it saved when it hears `settingsChanged`.
import type { FileProblemItem, SettingsItem_Serialize, SettingsLimits } from "./bindings";

export type Settings = SettingsItem_Serialize;

/** The categories of the Settings dialog, in its list's order. */
export const SETTINGS_CATEGORIES = ["appearance", "terminal", "scrolling", "mouse", "tabs", "connections", "files", "tools", "snippets", "keys", "values", "knownHosts", "schemes", "highlight", "shortcuts", "updates"] as const;
export type SettingsCategory = (typeof SETTINGS_CATEGORIES)[number];

/** The settings' fields a person types (the rest are chosen from a list or ticked). */
export type TypedField =
  | "fontFamily"
  | "fontSize"
  | "scrollback"
  | "termType"
  | "windowTitle"
  | "keepaliveInterval"
  | "lockUnusedKeysAfter"
  | "openAskAbove"
  | "logDirectory"
  | "logFileName"
  | "x11Display"
  | "xServerProgram"
  | "xServerArgs"
  | "editor"
  | "localShellProgram"
  | "localShellArgs";

/** The control of a setting the configuration refused, by its place in the file. */
export function fieldOf(place: string): keyof Settings | null {
  switch (place) {
    case "appearance.theme":
      return "theme";
    case "appearance.interface_size":
      return "interfaceSize";
    case "appearance.sidebar":
      return "sidebar";
    case "terminal.font_family":
      return "fontFamily";
    case "terminal.font_size":
      return "fontSize";
    case "terminal.scrollback":
      return "scrollback";
    case "terminal.type":
      return "termType";
    case "terminal.scheme":
      return "scheme";
    case "terminal.highlight_rules":
      return "highlightRules";
    case "tabs.window_title":
      return "windowTitle";
    case "connection.keepalive_interval":
      return "keepaliveInterval";
    case "connection.lock_unused_keys_after":
      return "lockUnusedKeysAfter";
    case "opening.ask_above":
      return "openAskAbove";
    case "session_log.directory":
      return "logDirectory";
    case "session_log.file_name":
      return "logFileName"
    case "connection.x11_display":
      return "x11Display";
    case "x_server.program":
      return "xServerProgram";
    case "x_server.args":
      return "xServerArgs";
    case "files.editor":
      return "editor";
    case "local_shell.program":
      return "localShellProgram";
    case "local_shell.args":
      return "localShellArgs";
    default:
      return null;
  }
}

/** The range a typed number must be in, for its translation. */
export type NumberProblem = { readonly min: number; readonly max: number };

/** A whole number from `min` to `max`, as typed; or the range it must be in. */
export function wholeNumber(text: string, min: number, max: number): { readonly value: number } | { readonly problem: NumberProblem } {
  const trimmed = text.trim();
  const value = /^\d+$/.test(trimmed) ? Number(trimmed) : Number.NaN;
  if (!Number.isSafeInteger(value) || value < min || value > max) return { problem: { min, max } };
  return { value };
}

/** The range of each typed number, from the configuration's limits. */
export function numberRange(
  field: "fontSize" | "scrollback" | "keepaliveInterval" | "lockUnusedKeysAfter" | "openAskAbove",
  limits: SettingsLimits,
): { min: number; max: number } {
  switch (field) {
    case "fontSize":
      return { min: limits.fontSizeMin, max: limits.fontSizeMax };
    case "scrollback":
      return { min: 0, max: limits.maxScrollback };
    case "keepaliveInterval":
      return { min: 0, max: limits.maxKeepaliveInterval };
    case "lockUnusedKeysAfter":
      return { min: 0, max: limits.maxLockUnusedKeysAfter };
    case "openAskAbove":
      return { min: limits.openAskAboveMin, max: limits.openAskAboveMax };
    default: {
      const unknown: never = field;
      return unknown;
    }
  }
}

/** `settings` with one field changed. */
export function withField<K extends keyof Settings>(settings: Settings, field: K, value: Settings[K]): Settings {
  return { ...settings, [field]: value };
}

/** An X server's arguments as one line: each separated by a space, one with a space or a quote
 *  written in double quotes (SSH-133). */
export function argumentsText(args: readonly string[]): string {
  return args.map((arg) => (arg === "" || /[\s"]/.test(arg) ? `"${arg.replaceAll('"', '\\"')}"` : arg)).join(" ");
}

/** The arguments of a line written as `argumentsText` writes it: split at spaces, except inside
 *  double quotes, where `\"` is a quote. No shell ever reads them. */
export function argumentsOf(text: string): string[] {
  const args: string[] = [];
  let current = "";
  let quoted = false;
  let started = false;
  for (let i = 0; i < text.length; i++) {
    const c = text.charAt(i);
    if (quoted) {
      if (c === "\\" && text[i + 1] === '"') {
        current += '"';
        i++;
      } else if (c === '"') {
        quoted = false;
      } else {
        current += c;
      }
    } else if (c === '"') {
      quoted = true;
      started = true;
    } else if (/\s/.test(c)) {
      if (started) args.push(current);
      current = "";
      started = false;
    } else {
      current += c;
      started = true;
    }
  }
  if (started) args.push(current);
  return args;
}

/** What a window's settings are now, and the problem of the file they were read from. */
export type SettingsNow = { readonly settings: Settings; readonly problem: FileProblemItem | null };

/**
 * Keeps a window on the settings saved last. It read them before it listened (`main.tsx`), so a
 * save in between would be missed: once `listen` has registered, they are read again. A save
 * after that comes as an event, applied as it comes.
 *
 * The read is dropped when an event was heard while it was on its way. Its reply and the event
 * travel apart (an event is script the core runs in the page, a command's reply comes back over
 * the IPC protocol), so the reply of a read that took the file before a save can arrive after
 * that save's event, and would put the old settings back for good.
 *
 * `listen` resolves to what stops it. Returns what stops following.
 */
export function followSettings(
  listen: (heard: (now: SettingsNow) => void) => Promise<() => void>,
  read: () => Promise<SettingsNow | null>,
  apply: (now: SettingsNow) => void,
): () => void {
  let live = true;
  let heard = 0;
  const listening = listen((now) => {
    if (!live) return;
    heard += 1;
    apply(now);
  });
  void listening.then(async () => {
    const before = heard;
    const now = await read();
    if (live && now !== null && heard === before) apply(now);
  });
  return () => {
    live = false;
    void listening.then((stop) => stop());
  };
}
