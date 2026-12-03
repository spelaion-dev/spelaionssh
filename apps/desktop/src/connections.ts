// The connections' logic that needs no window (SSH-21): the list's order, the dialog's form and
// what it saves, the tabs a connection opens, and the text of a command's error. Every file is
// read and written by the configuration, through the commands of `bindings.ts`: nothing here
// decides what a file may say, only what the person typed.
import type {
  AuthMethodItem,
  CommandError,
  ConnectionFields_Deserialize,
  ConnectionFields_Serialize,
  ConnectionItem_Serialize,
  ConnectionKeyItem_Serialize,
  ProtocolItem,
} from "./bindings";

export type Connection = ConnectionItem_Serialize;
export type ConnectionKey = ConnectionKeyItem_Serialize;

export function sameKey(a: ConnectionKey, b: ConnectionKey): boolean {
  return a.folder === b.folder && a.id === b.id;
}

/** A text that tells keys apart, for React's `key` and the elements' ids. */
export function keyText(key: ConnectionKey): string {
  return `${key.folder ?? ""}\u0000${key.id}`;
}

/** The name shown: the server's, or its id when its file does not load. */
export function displayName(connection: Connection): string {
  const listing = connection.listing;
  switch (listing.kind) {
    case "server":
      return listing.name;
    case "broken":
      return connection.key.id;
    default: {
      const unknown: never = listing;
      return unknown;
    }
  }
}

/** The list's order: by name as the reader's language sorts it, then by id. */
export function sortedForList(connections: readonly Connection[], locale: string): Connection[] {
  const collator = new Intl.Collator(locale, { sensitivity: "base", numeric: true });
  return [...connections].sort(
    (a, b) => collator.compare(displayName(a), displayName(b)) || collator.compare(a.key.id, b.key.id),
  );
}

/** Where the selection goes for a key pressed in the list, or `null` for a key it ignores. */
export function movedSelection(key: string, index: number, count: number): number | null {
  if (count === 0) return null;
  switch (key) {
    case "ArrowDown":
      return Math.min(index + 1, count - 1);
    case "ArrowUp":
      return Math.max(index - 1, 0);
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}

/** The port a protocol uses when the file says none. */
export function defaultPort(protocol: ProtocolItem): number {
  switch (protocol) {
    case "ssh":
      return 22;
    case "telnet":
      return 23;
    default: {
      const unknown: never = protocol;
      return unknown;
    }
  }
}

/** The dialog's authentication choice: the default, one method, or the several the file lists
 *  (kept as they are until another choice is made). */
export type AuthChoice = "default" | AuthMethodItem | "asFile";

/** What the dialog's fields hold, as typed. */
export type Form = {
  readonly name: string;
  readonly protocol: ProtocolItem;
  readonly host: string;
  readonly port: string;
  readonly user: string;
  readonly auth: AuthChoice;
  readonly identityFile: string;
};

export const EMPTY_FORM: Form = {
  name: "",
  protocol: "ssh",
  host: "",
  port: "",
  user: "",
  auth: "default",
  identityFile: "",
};

/** The form for a connection's own values. */
export function formOf(fields: ConnectionFields_Serialize): Form {
  const auth = fields.auth;
  return {
    name: fields.name,
    protocol: fields.protocol,
    host: fields.host,
    port: fields.port === null ? "" : String(fields.port),
    user: fields.user ?? "",
    auth: auth === null || auth.length === 0 ? "default" : auth.length === 1 && auth[0] ? auth[0] : "asFile",
    identityFile: fields.identityFile ?? "",
  };
}

/** A field the person must change before saving. */
export type FormProblem = { readonly field: "host" | "port" };

/** What the form saves, or the first field to change. `fileAuth` is the methods the file
 *  listed, kept for "asFile". A Telnet server has no user, authentication or key: the
 *  device asks, and the person answers. */
export function fieldsOf(
  form: Form,
  fileAuth: readonly AuthMethodItem[] | null,
): { readonly ok: ConnectionFields_Deserialize } | { readonly problem: FormProblem } {
  if (form.host.trim() === "") return { problem: { field: "host" } };
  const portText = form.port.trim();
  let port: number | null = null;
  if (portText !== "") {
    port = /^\d+$/.test(portText) ? Number(portText) : Number.NaN;
    if (!Number.isInteger(port) || port < 1 || port > 65535) return { problem: { field: "port" } };
  }
  const ssh = form.protocol === "ssh";
  return {
    ok: {
      name: form.name.trim(),
      protocol: form.protocol,
      host: form.host.trim(),
      port,
      user: ssh ? said(form.user) : null,
      auth: ssh ? authOf(form.auth, fileAuth) : null,
      identityFile: ssh ? said(form.identityFile) : null,
    },
  };
}

function said(text: string): string | null {
  const trimmed = text.trim();
  return trimmed === "" ? null : trimmed;
}

function authOf(choice: AuthChoice, fileAuth: readonly AuthMethodItem[] | null): AuthMethodItem[] | null {
  switch (choice) {
    case "default":
      return null;
    case "asFile":
      return fileAuth === null ? null : [...fileAuth];
    case "agent":
    case "key":
    case "password":
    case "keyboardInteractive":
      return [choice];
    default: {
      const unknown: never = choice;
      return unknown;
    }
  }
}

/** What a connection's tab holds: the session the core is opening for it, or why the
 *  configuration refused to open it. */
export type TabSession =
  | { readonly kind: "opening" }
  | { readonly kind: "open"; readonly session: number }
  | { readonly kind: "refused"; readonly message: string };

/** One open tab: a connection's session. Its id is the window's, given when the tab opens and
 *  never reused. */
export type Tab = {
  readonly kind: "connection";
  readonly id: number;
  readonly key: ConnectionKey;
  /** The connection's name, from its file. */
  readonly name: string;
  readonly host: string;
  /** The user the connection logs in as, from its file or folders; `null` when none says. */
  readonly user: string | null;
  /** The name of its environment type when that type is guarded (asks before a paste of
   *  several lines, among others), else `null`. */
  readonly guardedType: string | null;
  readonly session: TabSession;
  /** A name the person gave the tab: it always wins. */
  readonly customName: string | null;
  /** The title the server last set (the terminal's title sequence), already made a plain,
   *  short label; shown only when the settings say so. */
  readonly remoteTitle: string | null;
};

export type Tabs = { readonly tabs: readonly Tab[]; readonly active: number | null };

export const NO_TABS: Tabs = { tabs: [], active: null };

/** Opening a connection adds a tab after the others, as tab `id`, and makes it the active one;
 *  opening it again opens another, with a session of its own. */
export function opened(tabs: Tabs, connection: Connection, id: number): Tabs {
  const listing = connection.listing;
  const tab: Tab = {
    kind: "connection",
    id,
    key: connection.key,
    name: displayName(connection),
    host: listing.kind === "server" ? listing.host : "",
    user: listing.kind === "server" ? (listing.user ?? null) : null,
    guardedType:
      listing.kind === "server" && listing.environment?.kind === "type" && listing.environment.guarded
        ? listing.environment.name
        : null,
    session: { kind: "opening" },
    customName: null,
    remoteTitle: null,
  };
  return { tabs: [...tabs.tabs, tab], active: id };
}

/** The core opened the session of tab `id`, or the configuration refused it. */
export function withSession(tabs: Tabs, id: number, session: TabSession): Tabs {
  return {
    ...tabs,
    tabs: tabs.tabs.map((tab) => (tab.id === id ? { ...tab, session } : tab)),
  };
}

/** The session of a tab, when it has one. */
export function sessionOf(tab: Tab): number | null {
  return tab.session.kind === "open" ? tab.session.session : null;
}

/** Closing a tab; when it was the active one, the tab after it becomes active, else the one
 *  before. */
export function closed(tabs: Tabs, id: number): Tabs {
  const index = tabs.tabs.findIndex((tab) => tab.id === id);
  if (index < 0) return tabs;
  const rest = tabs.tabs.filter((tab) => tab.id !== id);
  const active =
    tabs.active === id ? (rest[index] ?? rest[index - 1] ?? null)?.id ?? null : tabs.active;
  return { ...tabs, tabs: rest, active };
}

/** The translation keys and values for a command's error: `errors.couldNot` with the action
 *  and this detail. A `detail` from the configuration is shown as it is, never reworded. */
export function errorDetail(
  error: CommandError,
): { readonly key: string; readonly values: Readonly<Record<string, string>> } {
  switch (error.kind) {
    case "internal":
      return { key: "errors.internal", values: { command: error.command } };
    case "noPersonalFolder":
      return { key: "errors.noPersonalFolder", values: {} };
    case "notFound":
      return { key: "errors.notFound", values: {} };
    case "notPersonal":
      return { key: "errors.notPersonal", values: {} };
    case "unreadable":
      return { key: "errors.unreadable", values: { detail: error.detail } };
    case "promptGone":
      return { key: "errors.promptGone", values: {} };
    case "promptCancelled":
      return { key: "errors.promptCancelled", values: {} };
    case "notSaved":
    case "notDeleted":
    case "notMoved":
    case "notOpened":
    case "invalidSetting":
      return { key: "errors.asGiven", values: { detail: error.detail } };
    default: {
      const unknown: never = error;
      return unknown;
    }
  }
}
