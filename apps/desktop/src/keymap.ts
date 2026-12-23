// The app's commands and their keys (SSH-47, WORK-7): every command the palette offers, the
// key each has by default, the person's own keys from the settings (`[shortcuts]`), and which
// keys a focused terminal keeps for the shell. Keys are written `Ctrl+Shift+P` (Ctrl stands for
// Cmd on macOS), the same as the configuration checks them.

/** A command of the app, by the id `[shortcuts]` names it with. */
export type CommandId =
  | "command_palette"
  | "toggle_side_panel"
  | "transfers_panel"
  | "forwards_panel"
  | "local_containers"
  | "kubernetes_panel"
  | "agents_panel"
  | "full_screen"
  | "new_window"
  | "move_to_new_window"
  | "open_settings"
  | "new_connection"
  | "quick_connect"
  | "filter_connections"
  | "servers_menu"
  | "open_team_folder"
  | "network_profiles"
  | "import_openssh"
  | "import_putty"
  | "import_winsshterm"
  | "close_tab"
  | "next_tab"
  | "previous_tab"
  | "rename_tab"
  | "duplicate_tab"
  | "reconnect_tab"
  | "tell_when_done"
  | "split_right"
  | "split_down"
  | "close_pane"
  | "zoom_pane"
  | "tile_panes"
  | "search_scrollback"
  | "toggle_files"
  | "containers"
  | "pods"
  | "keys_page"
  | "known_hosts"
  | "new_local_shell"
  | "local_shell_beside"
  | "group_tab"
  | "leave_group"
  | "next_region"
  | "previous_region"
  | "command_bar"
  | "gather_tabs"
  | "spread_panes"
  | "run_commands";

/** A command: its id and its key by default (`""` for none, offered in the palette only). */
export type CommandSpec = { readonly id: CommandId; readonly keys: string };

/** Every command, in the palette's order when nothing is typed. */
export const COMMANDS: readonly CommandSpec[] = [
  { id: "command_palette", keys: "Ctrl+Shift+P" },
  { id: "toggle_side_panel", keys: "Ctrl+B" },
  { id: "transfers_panel", keys: "" },
  { id: "forwards_panel", keys: "" },
  { id: "local_containers", keys: "" },
  { id: "kubernetes_panel", keys: "" },
  { id: "agents_panel", keys: "Ctrl+Shift+Y" },
  { id: "full_screen", keys: "F11" },
  { id: "new_window", keys: "Ctrl+Shift+N" },
  { id: "move_to_new_window", keys: "Ctrl+Shift+M" },
  { id: "open_settings", keys: "Ctrl+," },
  { id: "new_connection", keys: "" },
  { id: "quick_connect", keys: "" },
  { id: "filter_connections", keys: "Ctrl+Shift+E" },
  // Not F6: a focused terminal's programs keep the plain function keys (SSH-209).
  { id: "next_region", keys: "Ctrl+F6" },
  { id: "previous_region", keys: "Ctrl+Shift+F6" },
  { id: "servers_menu", keys: "" },
  { id: "open_team_folder", keys: "" },
  { id: "network_profiles", keys: "" },
  { id: "import_openssh", keys: "" },
  { id: "import_putty", keys: "" },
  { id: "import_winsshterm", keys: "" },
  { id: "close_tab", keys: "Ctrl+W" },
  { id: "next_tab", keys: "Ctrl+PageDown" },
  { id: "previous_tab", keys: "Ctrl+PageUp" },
  { id: "rename_tab", keys: "" },
  { id: "duplicate_tab", keys: "" },
  { id: "reconnect_tab", keys: "" },
  { id: "tell_when_done", keys: "" },
  { id: "split_right", keys: "" },
  { id: "split_down", keys: "" },
  { id: "close_pane", keys: "" },
  { id: "zoom_pane", keys: "" },
  { id: "tile_panes", keys: "" },
  { id: "search_scrollback", keys: "" },
  { id: "toggle_files", keys: "" },
  { id: "containers", keys: "" },
  { id: "pods", keys: "" },
  { id: "keys_page", keys: "" },
  { id: "known_hosts", keys: "" },
  { id: "new_local_shell", keys: "" },
  { id: "local_shell_beside", keys: "" },
  { id: "group_tab", keys: "" },
  { id: "leave_group", keys: "" },
  { id: "command_bar", keys: "" },
  { id: "gather_tabs", keys: "" },
  { id: "spread_panes", keys: "" },
  { id: "run_commands", keys: "" },
];

/** The panes' own keys (SSH-40, as Windows Terminal has them), which work whatever the
 *  keyboard's layout and are not changed here: the palette shows them for their commands. */
export const FIXED_KEYS: Readonly<Partial<Record<CommandId, string>>> = {
  split_right: "Shift+Alt+=",
  split_down: "Shift+Alt+-",
  close_pane: "Ctrl+Shift+W",
  zoom_pane: "Ctrl+Shift+Enter",
  // The terminal's own search (SSH-49): Ctrl+Shift+F, ⌘F on macOS (`searchesOnKey`).
  search_scrollback: "Ctrl+Shift+F",
  containers: "Ctrl+Shift+K",
};

/** A command's fixed keys as the reader's system has them: the search is ⌘F on macOS. */
export function fixedKeys(id: CommandId, mac: boolean): string {
  if (mac && id === "search_scrollback") return "Ctrl+F";
  return FIXED_KEYS[id] ?? "";
}

/** Keys taken by other parts of the app, which no command may have: the panes' (split, close,
 *  zoom, the containers beside one, and the arrows that focus, resize and swap) and the
 *  terminal's search. The windows' (SSH-41) are commands now, whose keys can be changed. */
export const RESERVED: readonly string[] = [
  "Shift+Alt++",
  "Shift+Alt+=",
  "Shift+Alt+_",
  "Shift+Alt+-",
  "Ctrl+Shift+W",
  "Ctrl+Shift+Enter",
  "Ctrl+Shift+K",
  "Alt+ArrowLeft",
  "Alt+ArrowRight",
  "Alt+ArrowUp",
  "Alt+ArrowDown",
  "Shift+Alt+ArrowLeft",
  "Shift+Alt+ArrowRight",
  "Shift+Alt+ArrowUp",
  "Shift+Alt+ArrowDown",
  "Ctrl+Alt+ArrowLeft",
  "Ctrl+Alt+ArrowRight",
  "Ctrl+Alt+ArrowUp",
  "Ctrl+Alt+ArrowDown",
  "Ctrl+Shift+F",
];

const NAMED = new Set([
  "Enter", "Escape", "Tab", "Backspace", "Delete", "Insert", "Home", "End", "PageUp", "PageDown",
  "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Space", "F1", "F2", "F3", "F4", "F5", "F6",
  "F7", "F8", "F9", "F10", "F11", "F12",
]);

function isFunctionKey(key: string): boolean {
  return /^F([1-9]|1[0-2])$/.test(key);
}

/** The keys of a key press, as `[shortcuts]` writes them; `null` for a modifier alone or a key
 *  no shortcut can have. Letters are upper case; Space is named. */
export function keysOf(event: Pick<KeyboardEvent, "ctrlKey" | "metaKey" | "shiftKey" | "altKey" | "key">): string | null {
  if (["Control", "Shift", "Alt", "Meta", "OS", "AltGraph", "Dead", "Unidentified"].includes(event.key)) return null;
  const key = event.key === " " ? "Space" : event.key.length === 1 ? event.key.toUpperCase() : event.key;
  if (key.length !== 1 && !NAMED.has(key)) return null;
  const parts = [event.ctrlKey || event.metaKey ? "Ctrl" : null, event.shiftKey ? "Shift" : null, event.altKey ? "Alt" : null];
  return [...parts.filter((part) => part !== null), key].join("+");
}

/** Whether `keys` can be a shortcut: `""`, or Ctrl, Shift and Alt each once then one key, and
 *  never what a person types (no Ctrl or Alt) unless it is a function key. The configuration
 *  checks the same. */
export function isShortcut(keys: string): boolean {
  if (keys === "") return true;
  const parts = keys.endsWith("++") ? [...keys.slice(0, -2).split("+").filter((p) => p !== ""), "+"] : keys.split("+");
  const key = parts[parts.length - 1] ?? "";
  const modifiers = parts.slice(0, -1);
  if (new Set(modifiers).size !== modifiers.length || modifiers.some((m) => !["Ctrl", "Shift", "Alt"].includes(m))) return false;
  if (!(key.length === 1 && key.trim() !== "") && !NAMED.has(key)) return false;
  return modifiers.includes("Ctrl") || modifiers.includes("Alt") || isFunctionKey(key);
}

/** The keys as the reader's system writes them: `⌘` for Ctrl on macOS. */
export function keysText(keys: string, mac: boolean): string {
  if (keys === "") return "";
  return mac ? keys.replace(/^Ctrl\+/, "⌘") : keys;
}

/** Each command's keys now: its own from the settings when they are a shortcut, else its
 *  default. */
export function bindings(overrides: Readonly<Record<string, string | undefined>>): ReadonlyMap<CommandId, string> {
  return new Map(
    COMMANDS.map((command) => {
      const own = overrides[command.id];
      return [command.id, own !== undefined && isShortcut(own) ? own : command.keys];
    }),
  );
}

/** The command a key press runs, if any. */
export function commandFor(keys: string | null, current: ReadonlyMap<CommandId, string>): CommandId | null {
  if (keys === null || keys === "") return null;
  for (const [id, own] of current) if (own === keys) return id;
  return null;
}

/** Whether a focused terminal keeps these keys for the program in it: Ctrl and a letter, a
 *  digit or a sign a shell reads (Ctrl+C, Ctrl+R, Ctrl+], Ctrl+_), Ctrl with a key that moves
 *  (Home, PageUp, the arrows), and Alt with a key (a shell's Alt+B and Alt+F). A command with
 *  such keys acts only outside a terminal; Ctrl+Shift, function keys and Ctrl+, act everywhere. */
export function isShellKey(keys: string): boolean {
  const parts = keys.split("+");
  const key = parts[parts.length - 1] ?? "";
  const ctrl = parts.includes("Ctrl");
  const shift = parts.includes("Shift");
  const alt = parts.includes("Alt");
  if (isFunctionKey(key)) return false;
  if (ctrl && !shift && !alt) return /^[A-Z0-9@[\]\\^_/ ]$/.test(key) || ["Space", "Home", "End", "PageUp", "PageDown", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Backspace", "Delete"].includes(key);
  if (alt && !ctrl && !shift) return true;
  return false;
}

/** The command that already has `keys`, other than `id`, or a reserved use: what changing
 *  `id` to `keys` would collide with. */
export function conflictOf(id: CommandId, keys: string, current: ReadonlyMap<CommandId, string>): CommandId | "reserved" | null {
  if (keys === "") return null;
  if (RESERVED.includes(keys)) return "reserved";
  for (const [other, own] of current) if (other !== id && own === keys) return other;
  return null;
}

/** What `[shortcuts]` says once `id` has `keys`: only the commands whose keys differ from
 *  their default. */
export function overridesWith(current: ReadonlyMap<CommandId, string>, id: CommandId, keys: string): Record<string, string> {
  const result: Record<string, string> = {};
  for (const command of COMMANDS) {
    const own = command.id === id ? keys : (current.get(command.id) ?? command.keys);
    if (own !== command.keys) result[command.id] = own;
  }
  return result;
}

/** The commands whose titles hold every word typed, in the palette's order. */
export function filtered(query: string, titleOf: (id: CommandId) => string): CommandSpec[] {
  const words = query.toLocaleLowerCase().split(/\s+/).filter((word) => word !== "");
  return COMMANDS.filter((command) => {
    const title = titleOf(command.id).toLocaleLowerCase();
    return words.every((word) => title.includes(word));
  });
}

/** The keys in force, as the settings last said: what a terminal lets through and what a
 *  button's tooltip names. */
let inForce: ReadonlyMap<CommandId, string> = bindings({});

export function setKeysInForce(current: ReadonlyMap<CommandId, string>): void {
  inForce = current;
}

/** The snippets' keys in force (SSH-73): a terminal lets them through as it does a command's. */
let snippetKeys: ReadonlySet<string> = new Set();

export function setSnippetKeysInForce(keys: Iterable<string>): void {
  snippetKeys = new Set(keys);
}

/** A command's keys now: its own, else its default, else a pane's fixed keys; `""` for none. */
export function keysNow(id: CommandId): string {
  const own = inForce.get(id) ?? "";
  return own !== "" ? own : fixedKeys(id, onMac());
}

/** Whether a key press in a focused terminal is the app's: a command's keys that are not the
 *  shell's. The terminal lets it through instead of sending it. */
export function isAppKeyInTerminal(event: Pick<KeyboardEvent, "ctrlKey" | "metaKey" | "shiftKey" | "altKey" | "key">): boolean {
  const keys = keysOf(event);
  return keys !== null && (commandFor(keys, inForce) !== null || snippetKeys.has(keys)) && !isShellKey(keys);
}

/** Whether the reader's system is macOS, where Ctrl is written ⌘. */
export function onMac(): boolean {
  return typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform ?? "");
}

/** A command's keys now, as the reader's system writes them; `""` for none. */
export function shownKeys(id: CommandId): string {
  return keysText(keysNow(id), onMac());
}

/** The commands that act on the tab in front: offered only while there is one. */
export function needsTab(id: CommandId): boolean {
  switch (id) {
    case "close_tab":
    case "next_tab":
    case "previous_tab":
    case "rename_tab":
    case "duplicate_tab":
    case "reconnect_tab":
    case "tell_when_done":
    case "split_right":
    case "split_down":
    case "close_pane":
    case "zoom_pane":
    case "tile_panes":
    case "search_scrollback":
    case "toggle_files":
    case "containers":
    case "move_to_new_window":
    case "local_shell_beside":
    case "pods":
    case "group_tab":
    case "leave_group":
    case "gather_tabs":
    case "spread_panes":
      return true;
    case "command_palette":
    case "toggle_side_panel":
    case "transfers_panel":
    case "forwards_panel":
    case "local_containers":
    case "kubernetes_panel":
    case "agents_panel":
    case "full_screen":
    case "new_window":
    case "open_settings":
    case "new_connection":
    case "quick_connect":
    case "filter_connections":
    case "servers_menu":
    case "open_team_folder":
    case "network_profiles":
    case "import_openssh":
    case "import_putty":
    case "import_winsshterm":
    case "keys_page":
    case "known_hosts":
    case "new_local_shell":
    case "next_region":
    case "previous_region":
    case "command_bar":
    case "run_commands":
      return false;
    default: {
      const unknown: never = id;
      return unknown;
    }
  }
}
