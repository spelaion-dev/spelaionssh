// The connections' logic that needs no window (SSH-21): the list's order, the dialog's form and
// what it saves, the tabs a connection opens, and the text of a command's error. Every file is
// read and written by the configuration, through the commands of `bindings.ts`: nothing here
// decides what a file may say, only what the person typed.
import type { ContainerTab } from "./containers";
import type { Environment } from "./environment";
import type { PodTab } from "./pods";
import type {
  AuthMethodItem,
  CommandError,
  ConnectionFields_Deserialize,
  ConnectionFields_Serialize,
  ConnectionItem_Serialize,
  CheckStepItem,
  ConnectionKeyItem_Serialize,
  EnvironmentNameItem,
  FilesProtocolItem,
  ProtocolItem,
  QuickItem_Serialize,
  RefusalItem,
} from "./bindings";
import {
  type Direction,
  focusedOf,
  followers,
  type Group,
  type Groups,
  leaderOf,
  paneIds,
  removeFromLayout,
  splitLayout,
} from "./panes.ts";
import { argumentsOf, argumentsText } from "./settings.ts";
import { problemSaid } from "./problems.ts";
import { idProblemSaid, reasonSaid, settingProblemSaid } from "./reasons.ts";
import { failureText, type StateText } from "./sessionState.ts";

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
    case "unreachable":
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
    case "local":
      // A local shell has no port: its field is not shown.
      return 0;
    default: {
      const unknown: never = protocol;
      return unknown;
    }
  }
}

/** The dialog's authentication choice: what the folders say (else the SSH agent), one method,
 *  or several in the order given. */
export type AuthChoice = "default" | AuthMethodItem | "several";

/** Every way to authenticate, in the order the editor first offers them. */
export const AUTH_METHODS: readonly AuthMethodItem[] = ["agent", "key", "password", "keyboardInteractive"];

/** One method of an ordered list: tried when on, in the list's order. */
export type AuthStep = { readonly method: AuthMethodItem; readonly on: boolean };

/** A switch the file may leave unsaid: then a folder's value, or the default, applies. */
export type Switch = "default" | "on" | "off";

/** Whether the server goes through a network profile: as its folders say, none whatever they
 *  say, or the profile named. */
export type TunnelChoice =
  | { readonly kind: "default" }
  | { readonly kind: "none" }
  | { readonly kind: "profile"; readonly name: string };

export type KnockRow = { readonly port: string; readonly udp: boolean };
/** One of a server's forwards, as typed (SSH-68). */
export type ForwardRow = {
  readonly kind: "local" | "remote" | "dynamic";
  readonly port: string;
  readonly toHost: string;
  readonly toPort: string;
  /** It starts with the server's sessions and stops with the last (SSH-174). */
  readonly withSession: boolean;
};
export type EnvRow = { readonly name: string; readonly value: string };
/** One of a server's tools, as chosen (ADR-018, SSH-128): a tool by its name, never a program.
 *  `scheme` is `""` for the default (`http`); `path` empty for `/`. */
export type ToolRow = {
  readonly name: string;
  readonly port: string;
  readonly open: boolean;
  readonly scheme: "" | "http" | "https";
  readonly path: string;
};

/** What the editor's fields hold, as typed. */
export type Form = {
  readonly name: string;
  readonly description: string;
  /** Separated by commas. */
  readonly tags: string;
  readonly env: string;
  readonly protocol: ProtocolItem;
  readonly host: string;
  readonly port: string;
  readonly user: string;
  readonly auth: AuthChoice;
  /** The order for "several": every method, the ones on tried in this order. */
  readonly authSteps: readonly AuthStep[];
  readonly identityFile: string;
  readonly certificate: string;
  readonly password: string;
  readonly tunnel: TunnelChoice;
  readonly knock: readonly KnockRow[];
  /** The file says `knock = []`: knock nothing whatever a folder says. Kept while no knock is
   *  added. */
  readonly knockNone: boolean;
  readonly knockPause: string;
  readonly forwards: readonly ForwardRow[];
  /** The file says `forwards = []`: none whatever a folder says. Kept while none is added. */
  readonly forwardsNone: boolean;
  readonly tools: readonly ToolRow[];
  /** The file says `tools = []`: none whatever a folder says. Kept while none is added. */
  readonly toolsNone: boolean;
  readonly connectTimeout: string;
  readonly keepaliveInterval: string;
  readonly keepaliveCount: string;
  readonly terminalType: string;
  readonly terminalEncoding: string;
  /** A color scheme's id; empty for a folder's, else the person's default (SSH-49). */
  readonly terminalScheme: string;
  /** Which of the person's highlighting rules its sessions use (TERM-14). */
  readonly terminalHighlight: HighlightChoice;
  readonly sessionCommand: string;
  /** `[session] start_directory` (SSH-120); empty for a folder's, else the home directory. */
  readonly sessionStartDirectory: string;
  readonly sessionEnv: readonly EnvRow[];
  /** `[session] login_commands` (TERM-11, SSH-73), one per line; empty for a folder's. */
  readonly sessionLoginCommands: string;
  readonly agentForwarding: Switch;
  readonly x11: Switch;
  /** `default` lets the app choose: SFTP, then commands with SCP. */
  readonly filesProtocol: FilesChoice;
  readonly filesPort: string;
  readonly filesNameEncoding: string;
  readonly sessionLog: Switch;
  /** The legacy key exchanges and ciphers (ADR-019): it weakens the connection. */
  readonly legacy: Switch;
  /** A local shell's program (SSH-108); empty for the settings' shell. */
  readonly program: string;
  /** Its arguments as one line, as `argumentsText` writes them. */
  readonly args: string;
};

/** `files.protocol` in the editor. */
export type FilesChoice = "default" | FilesProtocolItem;

export const EMPTY_FORM: Form = {
  name: "",
  description: "",
  tags: "",
  env: "",
  protocol: "ssh",
  host: "",
  port: "",
  user: "",
  auth: "default",
  authSteps: AUTH_METHODS.map((method) => ({ method, on: false })),
  identityFile: "",
  certificate: "",
  password: "",
  tunnel: { kind: "default" },
  knock: [],
  knockNone: false,
  knockPause: "",
  forwards: [],
  forwardsNone: false,
  tools: [],
  toolsNone: false,
  connectTimeout: "",
  keepaliveInterval: "",
  keepaliveCount: "",
  terminalType: "",
  terminalEncoding: "",
  terminalScheme: "",
  terminalHighlight: { kind: "default" },
  sessionCommand: "",
  sessionStartDirectory: "",
  sessionEnv: [],
  sessionLoginCommands: "",
  agentForwarding: "default",
  x11: "default",
  filesProtocol: "default",
  filesPort: "",
  filesNameEncoding: "",
  sessionLog: "default",
  legacy: "default",
  program: "",
  args: "",
};

/** The ordered list for `methods`: those first, on, in their order; the rest after, off. */
export function authStepsOf(methods: readonly AuthMethodItem[] | null): AuthStep[] {
  const listed = methods ?? [];
  return [
    ...listed.map((method) => ({ method, on: true })),
    ...AUTH_METHODS.filter((method) => !listed.includes(method)).map((method) => ({ method, on: false })),
  ];
}

/** `steps` with the one at `index` moved by `by` places (−1 up, +1 down), within the list. */
export function movedStep<T>(steps: readonly T[], index: number, by: -1 | 1): T[] {
  const to = index + by;
  const moving = steps[index];
  if (moving === undefined || to < 0 || to >= steps.length) return [...steps];
  const next = steps.filter((_, i) => i !== index);
  next.splice(to, 0, moving);
  return next;
}

const text = (value: string | null | undefined) => value ?? "";
const number = (value: number | null | undefined) => (value === null || value === undefined ? "" : String(value));
const switchOf = (value: boolean | null): Switch => (value === null ? "default" : value ? "on" : "off");

/** The form for a connection's own values. */
export function formOf(fields: ConnectionFields_Serialize): Form {
  const auth = fields.auth;
  return {
    name: fields.name,
    description: text(fields.description),
    tags: (fields.tags ?? []).join(", "),
    env: text(fields.env),
    protocol: fields.protocol,
    host: fields.host,
    port: number(fields.port),
    user: text(fields.user),
    auth: auth === null || auth.length === 0 ? "default" : auth.length === 1 && auth[0] ? auth[0] : "several",
    authSteps: authStepsOf(auth),
    identityFile: text(fields.identityFile),
    certificate: text(fields.certificate),
    password: text(fields.password),
    tunnel:
      fields.tunnel === null
        ? { kind: "default" }
        : fields.tunnel.trim() === ""
          ? { kind: "none" }
          : { kind: "profile", name: fields.tunnel.trim() },
    knock: (fields.knock ?? []).map((step) => ({ port: String(step.port), udp: step.udp })),
    knockNone: fields.knock !== null && fields.knock.length === 0,
    knockPause: number(fields.knockPauseMs),
    forwards: (fields.forwards ?? []).map((forward) => ({
      kind: forward.kind,
      port: String(forward.port),
      toHost: forward.toHost ?? "",
      toPort: forward.toPort === null ? "" : String(forward.toPort),
      withSession: forward.withSession,
    })),
    forwardsNone: fields.forwards !== undefined && fields.forwards !== null && fields.forwards.length === 0,
    tools: (fields.tools ?? []).map((tool) => ({
      name: tool.name,
      port: number(tool.port),
      open: tool.open,
      scheme: tool.scheme ?? "",
      path: text(tool.path),
    })),
    toolsNone: fields.tools !== undefined && fields.tools !== null && fields.tools.length === 0,
    connectTimeout: number(fields.connectTimeout),
    keepaliveInterval: number(fields.keepaliveInterval),
    keepaliveCount: number(fields.keepaliveCount),
    terminalType: text(fields.terminalType),
    terminalEncoding: text(fields.terminalEncoding),
    terminalScheme: text(fields.terminalScheme),
    terminalHighlight: highlightOf(fields.terminalHighlight ?? null),
    sessionCommand: text(fields.sessionCommand),
    sessionStartDirectory: text(fields.sessionStartDirectory),
    sessionEnv: (fields.sessionEnv ?? []).map((variable) => ({ name: variable.name, value: variable.value })),
    sessionLoginCommands: (fields.sessionLoginCommands ?? []).join("\n"),
    agentForwarding: switchOf(fields.agentForwarding),
    x11: switchOf(fields.x11),
    filesProtocol: fields.filesProtocol ?? "default",
    filesPort: number(fields.filesPort),
    filesNameEncoding: text(fields.filesNameEncoding),
    sessionLog: switchOf(fields.sessionLog),
    legacy: switchOf(fields.legacyAlgorithms ?? null),
    program: text(fields.program),
    args: argumentsText(fields.args ?? []),
  };
}

/** The login commands a text holds: one per line, the empty lines left out. */
export function loginCommandsOf(text: string): string[] {
  return text
    .split(/\r?\n/)
    .map((line) => line.trimEnd())
    .filter((line) => line.trim() !== "");
}

/** A field the person must change before saving, and which one of a list when it is a row. */
export type FormProblem =
  | {
      readonly field: "host" | "port" | "knockPause" | "connectTimeout" | "keepaliveInterval" | "keepaliveCount" | "filesPort";
    }
  | { readonly field: "knock"; readonly row: number }
  | { readonly field: "forward"; readonly row: number }
  | { readonly field: "tool"; readonly row: number }
  | { readonly field: "sessionEnv"; readonly row: number };

/** The text's whole number from `min` to `max`, `null` when empty, `NaN` when not one. */
function wholeNumber(value: string, min: number, max: number): number | null {
  const trimmed = value.trim();
  if (trimmed === "") return null;
  if (!/^\d+$/.test(trimmed)) return Number.NaN;
  const parsed = Number(trimmed);
  return parsed >= min && parsed <= max ? parsed : Number.NaN;
}

/** A tool's name, as the configuration takes it. */
const TOOL_NAME = /^[a-z0-9_-]{1,64}$/;

/** A page's path: what a web address holds, starting with `/` (the configuration's rule). */
const WEB_PATH = /^\/[A-Za-z0-9\-._~!$&'()*+,;=:@/?#%]{0,2047}$/;

/** An environment variable's name, as a shell takes it. */
const ENV_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;

/** What the form saves, or the first field to change. A Telnet server has no user,
 *  authentication, key or session options: the device asks, and the person answers. */
export function fieldsOf(
  form: Form,
  of: "server" | "folder" = "server",
): { readonly ok: ConnectionFields_Deserialize } | { readonly problem: FormProblem } {
  // A folder's defaults (CONN-2) have no host, and keep every field whatever their protocol: the
  // servers below may have another, and each takes only what its own has.
  const folder = of === "folder";
  if (form.protocol === "local" && !folder) return { ok: localFieldsOf(form) };
  if (form.host.trim() === "" && !folder) return { problem: { field: "host" } };
  const port = wholeNumber(form.port, 1, 65535);
  if (Number.isNaN(port)) return { problem: { field: "port" } };
  const filesPort = wholeNumber(form.filesPort, 1, 65535);
  if (Number.isNaN(filesPort)) return { problem: { field: "filesPort" } };
  const limits = [
    ["connectTimeout", 1, 600],
    ["keepaliveInterval", 0, 86400],
    ["keepaliveCount", 0, 1000],
    ["knockPause", 0, 10000],
  ] as const;
  const numbers: Partial<Record<(typeof limits)[number][0], number | null>> = {};
  for (const [field, min, max] of limits) {
    const value = wholeNumber(form[field], min, max);
    if (Number.isNaN(value)) return { problem: { field } };
    numbers[field] = value;
  }
  const knock: { port: number; udp: boolean }[] = [];
  for (const [row, step] of form.knock.entries()) {
    const knockPort = wholeNumber(step.port, 1, 65535);
    if (knockPort === null || Number.isNaN(knockPort)) return { problem: { field: "knock", row } };
    knock.push({ port: knockPort, udp: step.udp });
  }
  const forwards: { kind: ForwardRow["kind"]; port: number; toHost: string | null; toPort: number | null; withSession: boolean }[] = [];
  for (const [row, forward] of form.forwards.entries()) {
    const listen = wholeNumber(forward.port, 0, 65535);
    if (listen === null || Number.isNaN(listen)) return { problem: { field: "forward", row } };
    if (forward.kind === "dynamic") {
      forwards.push({ kind: forward.kind, port: listen, toHost: null, toPort: null, withSession: forward.withSession });
      continue;
    }
    const toPort = wholeNumber(forward.toPort, 1, 65535);
    if (forward.toHost.trim() === "" || toPort === null || Number.isNaN(toPort)) return { problem: { field: "forward", row } };
    forwards.push({ kind: forward.kind, port: listen, toHost: forward.toHost.trim(), toPort, withSession: forward.withSession });
  }
  // A tool's name and port; its path a web address's, starting with `/`. The configuration
  // checks them again, and the core decides what each tool starts.
  const tools: { name: string; port: number | null; open: boolean; scheme: "http" | "https" | null; path: string | null }[] = [];
  for (const [row, tool] of form.tools.entries()) {
    const toolPort = wholeNumber(tool.port, 1, 65535);
    const path = tool.path.trim();
    if (!TOOL_NAME.test(tool.name.trim()) || Number.isNaN(toolPort) || (path !== "" && !WEB_PATH.test(path))) {
      return { problem: { field: "tool", row } };
    }
    tools.push({ name: tool.name.trim(), port: toolPort, open: tool.open, scheme: tool.scheme === "" ? null : tool.scheme, path: path === "" ? null : path });
  }
  const env: EnvRow[] = [];
  for (const [row, variable] of form.sessionEnv.entries()) {
    if (variable.name.trim() === "" && variable.value.trim() === "") continue;
    if (!ENV_NAME.test(variable.name.trim())) return { problem: { field: "sessionEnv", row } };
    env.push(variable);
  }
  const ssh = folder || form.protocol === "ssh";
  const loginCommands = loginCommandsOf(form.sessionLoginCommands);
  const tags = form.tags
    .split(",")
    .map((tag) => tag.trim())
    .filter((tag) => tag !== "");
  return {
    ok: {
      name: form.name.trim(),
      description: said(form.description),
      tags: tags.length === 0 ? null : tags,
      env: said(form.env),
      protocol: form.protocol,
      host: form.host.trim(),
      port,
      user: ssh ? said(form.user) : null,
      auth: ssh ? authOf(form.auth, form.authSteps) : null,
      identityFile: ssh ? said(form.identityFile) : null,
      certificate: ssh ? said(form.certificate) : null,
      password: ssh ? said(form.password) : null,
      tunnel: tunnelOf(form.tunnel),
      knock: knock.length > 0 ? knock : form.knockNone ? [] : null,
      knockPauseMs: numbers.knockPause ?? null,
      // SSH only: a Telnet device has no forwards.
      forwards: ssh && forwards.length > 0 ? forwards : ssh && form.forwardsNone ? [] : null,
      tools: tools.length > 0 ? tools : form.toolsNone ? [] : null,
      connectTimeout: numbers.connectTimeout ?? null,
      keepaliveInterval: numbers.keepaliveInterval ?? null,
      keepaliveCount: numbers.keepaliveCount ?? null,
      terminalType: said(form.terminalType),
      terminalEncoding: said(form.terminalEncoding),
      terminalScheme: said(form.terminalScheme),
      terminalHighlight: highlightSaid(form.terminalHighlight),
      sessionCommand: ssh ? said(form.sessionCommand) : null,
      sessionStartDirectory: ssh ? said(form.sessionStartDirectory) : null,
      sessionEnv: ssh && env.length > 0 ? env.map((v) => ({ name: v.name.trim(), value: v.value })) : null,
      sessionLoginCommands: ssh && loginCommands.length > 0 ? loginCommands : null,
      agentForwarding: ssh ? flagOf(form.agentForwarding) : null,
      x11: ssh ? flagOf(form.x11) : null,
      filesProtocol: ssh && form.filesProtocol !== "default" ? form.filesProtocol : null,
      filesPort: ssh ? filesPort : null,
      filesNameEncoding: ssh ? said(form.filesNameEncoding) : null,
      sessionLog: ssh ? flagOf(form.sessionLog) : null,
      legacyAlgorithms: ssh ? flagOf(form.legacy) : null,
    },
  };
}

/** The highlighting rules a file names: none said (a folder's, else the ones on in the
 *  settings), none at all, or these. */
export type HighlightChoice = { readonly kind: "default" } | { readonly kind: "none" } | { readonly kind: "chosen"; readonly rules: readonly string[] };

function highlightOf(rules: readonly string[] | null): HighlightChoice {
  if (rules === null) return { kind: "default" };
  return rules.length === 0 ? { kind: "none" } : { kind: "chosen", rules };
}

function highlightSaid(choice: HighlightChoice): string[] | null {
  switch (choice.kind) {
    case "default":
      return null;
    case "none":
      return [];
    case "chosen":
      return [...choice.rules];
    default: {
      const unknown: never = choice;
      return unknown;
    }
  }
}

/** What a local shell's form saves (SSH-108): its name, tags, environment type, terminal and
 *  program; nothing only a server has. */
function localFieldsOf(form: Form): ConnectionFields_Deserialize {
  const tags = form.tags
    .split(",")
    .map((tag) => tag.trim())
    .filter((tag) => tag !== "");
  const program = said(form.program);
  const args = argumentsOf(form.args);
  return {
    name: form.name.trim(),
    description: said(form.description),
    tags: tags.length === 0 ? null : tags,
    env: said(form.env),
    protocol: "local",
    host: "",
    port: null,
    user: null,
    auth: null,
    identityFile: null,
    certificate: null,
    password: null,
    tunnel: null,
    knock: null,
    knockPauseMs: null,
    forwards: null,
    connectTimeout: null,
    keepaliveInterval: null,
    keepaliveCount: null,
    terminalType: said(form.terminalType),
    terminalEncoding: said(form.terminalEncoding),
    terminalScheme: said(form.terminalScheme),
    terminalHighlight: highlightSaid(form.terminalHighlight),
    sessionCommand: null,
    sessionEnv: null,
    sessionLoginCommands: null,
    agentForwarding: null,
    x11: null,
    filesProtocol: null,
    filesPort: null,
    filesNameEncoding: null,
    sessionLog: null,
    legacyAlgorithms: null,
    program,
    args: program !== null && args.length > 0 ? args : null,
  };
}

function said(value: string): string | null {
  const trimmed = value.trim();
  return trimmed === "" ? null : trimmed;
}

function flagOf(value: Switch): boolean | null {
  switch (value) {
    case "default":
      return null;
    case "on":
      return true;
    case "off":
      return false;
    default: {
      const unknown: never = value;
      return unknown;
    }
  }
}

function tunnelOf(choice: TunnelChoice): string | null {
  switch (choice.kind) {
    case "default":
      return null;
    case "none":
      return "";
    case "profile":
      return choice.name;
    default: {
      const unknown: never = choice;
      return unknown;
    }
  }
}

function authOf(choice: AuthChoice, steps: readonly AuthStep[]): AuthMethodItem[] | null {
  switch (choice) {
    case "default":
      return null;
    case "several": {
      const on = steps.filter((step) => step.on).map((step) => step.method);
      return on.length === 0 ? null : on;
    }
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

/** The editor's sections, in order. */
export type Section = "general" | "authentication" | "route" | "terminal" | "session" | "files" | "forwards" | "tools";

export const SECTIONS: readonly Section[] = ["general", "authentication", "route", "terminal", "session", "files", "forwards", "tools"];

/** The editor's tabs for a protocol, in order (SSH-269): a section the protocol has no fields
 *  in has no tab. A Telnet device asks for its user in the session, and has no files or
 *  forwards; a shell of this computer has no host, route or session either (SSH-108). */
export function sectionsFor(protocol: ProtocolItem): readonly Section[] {
  switch (protocol) {
    case "ssh":
      return SECTIONS;
    case "telnet":
      return ["general", "route", "terminal", "session", "tools"];
    case "local":
      return ["general", "terminal", "tools"];
    default: {
      const unknown: never = protocol;
      return unknown;
    }
  }
}

/** The section that holds the field a save problem names: the editor shows its tab and puts
 *  the focus on the field (SSH-269). */
export function sectionOf(problem: FormProblem): Section {
  switch (problem.field) {
    case "host":
    case "port":
      return "general";
    case "connectTimeout":
    case "knock":
    case "knockPause":
      return "route";
    case "sessionEnv":
    case "keepaliveInterval":
    case "keepaliveCount":
      return "session";
    case "filesPort":
      return "files";
    case "forward":
      return "forwards";
    case "tool":
      return "tools";
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Which sections a server's own file says something in: the editor opens those and closes
 *  the rest, whose fields all keep a folder's value or the default. */
export function sectionsSaid(fields: ConnectionFields_Serialize): Set<Section> {
  const said = new Set<Section>(["general"]);
  if (fields.user !== null || fields.auth !== null || fields.identityFile !== null || fields.certificate !== null || fields.password !== null) {
    said.add("authentication");
  }
  if (
    fields.tunnel !== null ||
    fields.knock !== null ||
    fields.knockPauseMs !== null ||
    fields.connectTimeout !== null ||
    (fields.legacyAlgorithms ?? null) !== null
  ) {
    said.add("route");
  }
  if (fields.terminalType !== null || fields.terminalEncoding !== null || (fields.terminalScheme ?? null) !== null || (fields.terminalHighlight ?? null) !== null) {
    said.add("terminal");
  }
  if (
    fields.sessionCommand !== null ||
    (fields.sessionStartDirectory ?? null) !== null ||
    fields.sessionEnv !== null ||
    (fields.sessionLoginCommands ?? null) !== null ||
    fields.agentForwarding !== null ||
    fields.x11 !== null ||
    fields.sessionLog !== null ||
    fields.keepaliveInterval !== null ||
    fields.keepaliveCount !== null
  ) {
    said.add("session");
  }
  if (fields.filesProtocol !== null || fields.filesPort !== null || fields.filesNameEncoding !== null) said.add("files");
  if ((fields.forwards ?? null) !== null) said.add("forwards");
  if ((fields.tools ?? null) !== null) said.add("tools");
  return said;
}

/** The parts of a tested route, as the page shows them. */
export type CheckStep = CheckStepItem;

/** The text keys and values of one step of a connection test. */
export function checkStepText(step: CheckStep): {
  readonly part: { readonly key: string; readonly values: Readonly<Record<string, string>> };
  readonly outcome: StateText;
} {
  const part = step.part;
  let partText: { key: string; values: Record<string, string> };
  switch (part.kind) {
    case "tool":
      partText = { key: "check.tool", values: { tool: part.name } };
      break;
    case "program":
      partText = { key: "check.program", values: { program: part.program } };
      break;
    case "proxy":
      partText = { key: "check.proxy", values: { address: `${part.host}:${part.port}` } };
      break;
    case "hop":
      partText = { key: "check.hop", values: { number: String(part.number), address: `${part.host}:${part.port}` } };
      break;
    case "server":
      partText = { key: "check.server", values: { address: `${part.host}:${part.port}` } };
      break;
    default: {
      const unknown: never = part;
      return unknown;
    }
  }
  const outcome = step.outcome;
  switch (outcome.kind) {
    case "reached": {
      const runs = part.kind === "tool" || part.kind === "program";
      return { part: partText, outcome: { key: runs ? "check.ran" : "check.reached", values: {} } };
    }
    case "failed":
      // Worded as a session that did not connect is (SSH-153): its kind and values. With what the
      // tool or the profile's program wrote, which nothing else shows here.
      return {
        part: partText,
        outcome: {
          ...(step.said == null ? { key: "check.failed", values: {} } : { key: "check.failedSaid", values: { said: step.said } }),
          lists: { detail: [failureText(outcome.failure)] },
        },
      };
    case "notTried":
      return { part: partText, outcome: { key: "check.notTried", values: {} } };
    default: {
      const unknown: never = outcome;
      return unknown;
    }
  }
}

/** What a connection's tab holds: the session the core is opening for it, or why the
 *  configuration refused to open it. */
export type TabSession =
  /** Restored from the last run (SSH-46): no session until the person connects it. */
  | { readonly kind: "waiting" }
  | { readonly kind: "opening" }
  | { readonly kind: "open"; readonly session: number }
  | { readonly kind: "refused"; readonly message: string }
  /** A tab of the server's files alone (SSH-53): no terminal, its explorer on a connection
   *  of its own. */
  | { readonly kind: "noTerminal" };

/** One open tab: a connection's session. Its id is the window's, given when the tab opens and
 *  never reused. */
export type Tab = {
  readonly kind: "connection";
  readonly id: number;
  readonly key: ConnectionKey;
  /** The connection's name, from its file. */
  readonly name: string;
  readonly host: string;
  /** SSH or Telnet: only an SSH server has files to show. */
  readonly protocol: ProtocolItem;
  /** The user the connection logs in as, from its file or folders; `null` when none says. */
  readonly user: string | null;
  /** The name of its environment type when that type is guarded (asks before a paste of
   *  several lines, among others), else `null`. */
  readonly guardedType: EnvironmentNameItem | null;
  /** Its environment type, as it shows in the tab and the pane's header (SSH-131); `null`
   *  when its files name none. */
  readonly environment: Environment | null;
  readonly session: TabSession;
  /** A name the person gave the tab: it always wins. */
  readonly customName: string | null;
  /** The title the server last set (the terminal's title sequence), already made a plain,
   *  short label; shown only when the settings say so. */
  readonly remoteTitle: string | null;
  /** A quick connection's target (CONN-5): no file holds it until it is saved. */
  readonly quick: QuickItem | null;
  /** A container's session (SSH-95): the container it opens again, on its host's connection. */
  readonly container: ContainerTab | null;
  /** A pod's session (SSH-100): the pod it opens again, through its host's `kubectl`. */
  readonly pod: PodTab | null;
  /** The server's files are shown beside the terminal (SSH-53). */
  readonly filesPanel: boolean;
};

export type QuickItem = QuickItem_Serialize;

/** The window's tabs: every pane (`tabs`, the strip's tabs first, in order, then the panes
 *  of split tabs that are not their leader), the strip's tab in front, and each split tab's
 *  layout (SSH-40, `panes.ts`). */
export type Tabs = {
  readonly tabs: readonly Tab[];
  readonly active: number | null;
  readonly groups: Groups;
  /** The panel a tab is drawn in, by its leader, when another pane led the tab before it
   *  (`panelOf`). */
  readonly panels: ReadonlyMap<number, number>;
};

export const NO_TABS: Tabs = { tabs: [], active: null, groups: new Map(), panels: new Map() };

/** What tells the panel of `leader`'s tab apart on the page: the id of the pane that led the tab
 *  first. It stays when that pane closes and another leads, so the panes left are not drawn
 *  anew (SSH-290). Ids are never reused and a panel passes on only from a pane that closed, so
 *  no two tabs share one. */
export function panelOf(tabs: Tabs, leader: number): number {
  return tabs.panels.get(leader) ?? leader;
}

/** `tab`, its session already open, added to the strip and in front: a tab moved here from
 *  another window (SSH-41), or a container's (SSH-95). */
export function addedTab(tabs: Tabs, tab: Tab): Tabs {
  return withLeader(tabs, tab);
}

/** `tab` added to the strip, after its other tabs and before the panes that are not leaders. */
function withLeader(tabs: Tabs, tab: Tab): Tabs {
  const others = followers(tabs.groups);
  const at = tabs.tabs.filter((candidate) => !others.has(candidate.id)).length;
  return { ...tabs, tabs: [...tabs.tabs.slice(0, at), tab, ...tabs.tabs.slice(at)], active: tab.id };
}

/** The strip's tabs, in order: each split tab shown as its focused pane (its session, state and
 *  title), under its leader's id and with the name the person gave the tab. */
export function stripTabs(tabs: Tabs): Tab[] {
  const others = followers(tabs.groups);
  return tabs.tabs
    .filter((tab) => !others.has(tab.id))
    .map((tab) => {
      const focused = focusedOf(tabs.groups, tab.id);
      if (focused === tab.id) return tab;
      const pane = tabs.tabs.find((candidate) => candidate.id === focused);
      return pane ? { ...pane, id: tab.id, customName: tab.customName } : tab;
    });
}

/** Pane `id` split in `direction`, `pane` (a new session's tab) beside it with the focus. */
export function splitTab(tabs: Tabs, id: number, direction: Direction, pane: Tab): Tabs {
  const leader = leaderOf(tabs.groups, id);
  const group = tabs.groups.get(leader);
  const layout = splitLayout(group?.layout ?? { kind: "pane", id: leader }, id, direction, pane.id);
  const groups = new Map(tabs.groups).set(leader, { layout, focused: pane.id, zoomed: false });
  return { ...tabs, tabs: [...tabs.tabs, pane], active: leader, groups };
}

/** The tab whose leader is `leader` with its group changed by `change`. */
export function withGroup(tabs: Tabs, leader: number, change: (group: Group) => Group): Tabs {
  const group = tabs.groups.get(leader);
  if (!group) return tabs;
  return { ...tabs, groups: new Map(tabs.groups).set(leader, change(group)) };
}

/** Pane `id` takes the focus, and its tab comes to the front. */
export function focusedPane(tabs: Tabs, id: number): Tabs {
  const leader = leaderOf(tabs.groups, id);
  const moved = withGroup(tabs, leader, (group) => ({ ...group, focused: id }));
  return { ...moved, active: leader };
}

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
    protocol: listing.kind === "server" ? listing.protocol : "ssh",
    user: listing.kind === "server" ? (listing.user ?? null) : null,
    guardedType:
      listing.kind === "server" && listing.environment?.kind === "type" && listing.environment.guarded
        ? listing.environment.name
        : null,
    environment:
      listing.kind === "server" && listing.environment?.kind === "type"
        ? { name: listing.environment.name, tone: listing.environment.tone }
        : null,
    session: { kind: "opening" },
    customName: null,
    remoteTitle: null,
    quick: null,
    container: null,
    pod: null,
    filesPanel: false,
  };
  return withLeader(tabs, tab);
}

/** A server's files opened on their own (SSH-53, "Open files"): a tab with no terminal, after
 *  the others, and active. */
export function openedFiles(tabs: Tabs, connection: Connection, id: number): Tabs {
  const added = opened(tabs, connection, id);
  return withSession(added, id, { kind: "noTerminal" });
}

/** The files panel of tab `id` shown or hidden; a tab with no terminal is all files already. */
export function withFilesPanel(tabs: Tabs, id: number, shown: boolean): Tabs {
  return {
    ...tabs,
    tabs: tabs.tabs.map((tab) => (tab.id === id && tab.session.kind !== "noTerminal" ? { ...tab, filesPanel: shown } : tab)),
  };
}

/** The files panel of `leader`'s tab shown, or hidden when it is: its focused pane's (SSH-389),
 *  the one `stripTabs` shows the tab as. A pane with no files beside a terminal changes nothing. */
export function withFilesToggled(tabs: Tabs, leader: number): Tabs {
  const focused = focusedOf(tabs.groups, leader);
  const pane = tabs.tabs.find((tab) => tab.id === focused);
  if (!pane || !hasFiles(pane) || pane.session.kind === "noTerminal") return tabs;
  return withFilesPanel(tabs, focused, !pane.filesPanel);
}

/** Whether a tab can show files: an SSH server's, saved (a quick connection's key names no file
 *  the core can open files from). A host's container's tab shows the container's files,
 *  through its host's engine (SSH-97), and a pod's tab its container's, through its host's
 *  `kubectl` (SSH-105); one of this machine's containers has none to show yet. */
export function hasFiles(tab: Tab): boolean {
  return tab.protocol === "ssh" && tab.quick === null && (tab.container === null || tab.container.on === "host");
}

/** Whose files an explorer shows, when they are not its server's own: a container its host's
 *  engine runs (SSH-97), or a pod's container, through its host's `kubectl` (SSH-105). */
export type FilesInside =
  | { readonly kind: "container"; readonly engine: ContainerTab["engine"]; readonly name: string }
  | { readonly kind: "pod"; readonly pod: PodTab };

/** Whose files tab `tab` shows: its pod's, its container's, or (`null`) its server's own. */
export function filesInside(tab: Tab): FilesInside | null {
  if (tab.pod) return { kind: "pod", pod: tab.pod };
  if (tab.container) return { kind: "container", engine: tab.container.engine, name: tab.container.name };
  return null;
}

/** A quick connection's tab, its session already opened: after the others, and active. Its
 *  key names no saved connection (the configuration's `quick:` ids cannot be a file's). */
export function openedQuick(tabs: Tabs, target: QuickItem, session: number, id: number): Tabs {
  const tab: Tab = {
    kind: "connection",
    id,
    key: { folder: null, id: `quick:${target.text}` },
    name: target.text,
    host: target.host,
    protocol: target.protocol,
    user: target.user,
    guardedType: null,
    environment: null,
    session: { kind: "open", session },
    customName: null,
    remoteTitle: null,
    quick: target,
    container: null,
    pod: null,
    filesPanel: false,
  };
  return { ...tabs, tabs: [...tabs.tabs, tab], active: id };
}

/** The key of a local shell tab's own shell (SSH-108): no file holds it, and no saved id can be
 *  it (the configuration's ids have no `:`). */
export const LOCAL_SHELL_KEY: ConnectionKey = { folder: null, id: "local:" };

/** Whether `tab` is a local shell tab's own shell (the settings'), not a saved one. */
export function isLocalShellTab(tab: Pick<Tab, "key">): boolean {
  return tab.key.folder === null && tab.key.id === LOCAL_SHELL_KEY.id;
}

/** A local shell tab (SSH-108), named by its program: its session open, or why it is not. */
export function localShellTab(name: string, session: TabSession, id: number): Tab {
  return {
    kind: "connection",
    id,
    key: LOCAL_SHELL_KEY,
    name,
    host: "",
    protocol: "local",
    user: null,
    guardedType: null,
    environment: null,
    session,
    customName: null,
    remoteTitle: null,
    quick: null,
    container: null,
    pod: null,
    filesPanel: false,
  };
}

/** Tab `id`'s quick connection was saved as `key`, named `name`: the tab is that connection's
 *  now, its session unchanged. */
export function savedQuick(tabs: Tabs, id: number, key: ConnectionKey, name: string): Tabs {
  return {
    ...tabs,
    tabs: tabs.tabs.map((tab) => (tab.id === id ? { ...tab, key, name, quick: null } : tab)),
  };
}

/** The connection editor's form for saving a quick connection: what was typed, nothing else. */
export function quickForm(target: QuickItem): Form {
  return {
    ...EMPTY_FORM,
    name: target.host,
    protocol: target.protocol,
    host: target.host,
    port: target.port === null ? "" : String(target.port),
    user: target.user ?? "",
  };
}

/** Servers are at other paths now, moved or their folder renamed or moved (CONN-6): the tabs of each are
 *  the same server's still. The tabs `except` names are at their new paths already. */
export function withMovedServers(
  tabs: Tabs,
  moves: readonly { readonly from: ConnectionKey; readonly to: ConnectionKey }[],
  except: ReadonlySet<number> = new Set(),
): Tabs {
  const now = new Map(moves.map((move) => [keyText(move.from), move.to]));
  const follows = (tab: Tab) => !except.has(tab.id) && now.has(keyText(tab.key));
  if (!tabs.tabs.some(follows)) return tabs;
  return { ...tabs, tabs: tabs.tabs.map((tab) => (follows(tab) ? { ...tab, key: now.get(keyText(tab.key)) ?? tab.key } : tab)) };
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
  const leader = leaderOf(tabs.groups, id);
  const group = tabs.groups.get(leader);
  const panels = new Map(tabs.panels);
  panels.delete(id);
  if (group) {
    // A pane of a split tab: the others take its room; the tab stays.
    const layout = removeFromLayout(group.layout, id);
    const remaining = layout ? paneIds(layout) : [];
    const next = id === leader ? (remaining[0] ?? leader) : leader;
    let rest = tabs.tabs.filter((tab) => tab.id !== id);
    if (next !== leader) {
      // The new leader takes the old one's place in the strip, and its panel.
      panels.set(next, panelOf(tabs, leader));
      const promoted = rest.find((tab) => tab.id === next);
      rest = rest.filter((tab) => tab.id !== next);
      if (promoted) rest.splice(index, 0, promoted);
    }
    const groups = new Map(tabs.groups);
    groups.delete(leader);
    if (layout && remaining.length > 1) {
      const focused = group.focused === id ? (remaining[0] ?? next) : group.focused;
      groups.set(next, { layout, focused, zoomed: group.zoomed && group.focused !== id });
    }
    return { tabs: rest, active: tabs.active === leader ? next : tabs.active, groups, panels };
  }
  const rest = tabs.tabs.filter((tab) => tab.id !== id);
  const others = followers(tabs.groups);
  const strip = rest.filter((tab) => !others.has(tab.id));
  const active =
    tabs.active === id ? (strip[index] ?? strip[index - 1] ?? null)?.id ?? null : tabs.active;
  return { ...tabs, tabs: rest, active, panels };
}

/** Why the configuration refused to save, move or delete a connection, as a text (SSH-153):
 *  its values as they came, what the system said inside a sentence of ours. */
export function refusalSaid(reason: RefusalItem): StateText {
  switch (reason.kind) {
    case "folderNotOpen":
      return { key: "errors.refusal.folderNotOpen", values: { folder: reason.folder } };
    case "needsReview":
      return { key: "errors.refusal.needsReview", values: { item: reason.item } };
    case "taken":
      return { key: "errors.refusal.taken", values: { file: reason.file } };
    case "invalidId":
      return { key: "errors.refusal.invalidId", values: { id: reason.id }, lists: { why: [idProblemSaid(reason.problem)] } };
    case "wrongVersion":
      return {
        key: "errors.refusal.wrongVersion",
        values: { expected: String(reason.expected), found: String(reason.found) },
      };
    case "fileDoesNotLoad":
      return { key: "errors.refusal.fileDoesNotLoad", values: {}, lists: { problem: [problemSaid(reason.problem)] } };
    case "trustFileDoesNotLoad":
      return { key: "errors.refusal.trustFileDoesNotLoad", values: {}, lists: { problem: [problemSaid(reason.problem)] } };
    case "changedSinceShown":
      return { key: "errors.refusal.changedSinceShown", values: { item: reason.item } };
    case "wouldNotReadBack":
      return { key: "errors.refusal.wouldNotReadBack", values: { file: reason.file, detail: reason.detail } };
    case "io":
      return { key: "errors.refusal.io", values: { file: reason.file, detail: reason.detail } };
    case "invalidFolderName":
      return { key: "errors.refusal.invalidFolderName", values: { name: reason.name }, lists: { why: [idProblemSaid(reason.problem)] } };
    case "folderNotFound":
      return { key: "errors.refusal.folderNotFound", values: { path: reason.path } };
    case "folderTaken":
      return { key: "errors.refusal.folderTaken", values: { path: reason.path } };
    case "folderIntoItself":
      return { key: "errors.refusal.folderIntoItself", values: {} };
    case "folderHasLink":
      return { key: "errors.refusal.folderHasLink", values: { file: reason.file } };
    case "folderUsedByClusters":
      return { key: "errors.refusal.folderUsedByClusters", values: { clusters: reason.clusters.join(", ") } };
    case "folderChanged":
      return { key: "errors.refusal.folderChanged", values: { servers: String(reason.servers), folders: String(reason.folders) } };
    case "folderInUse":
      return { key: "errors.refusal.folderInUse", values: { servers: reason.servers.join(", ") } };
    case "usedByClusters":
      return { key: "errors.refusal.usedByClusters", values: { clusters: reason.clusters.join(", ") } };
    case "inUse":
      return { key: "errors.refusal.inUse", values: {} };
    case "leftAccessChanged":
      return { key: "errors.refusal.leftAccessChanged", values: {} };
    default: {
      const unknown: never = reason;
      return unknown;
    }
  }
}

/** The translation keys and values for a command's error: `errors.couldNot` with the action
 *  and this detail, said with `sayText`. A typed reason is worded in the interface's language
 *  with its values unchanged (`reasonSaid`); a `detail` not typed yet is shown as it is, never
 *  reworded. */
export function errorDetail(error: CommandError): StateText {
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
    case "keyNotLoaded":
    case "notSaved":
    case "notTested":
    case "notDeleted":
    case "notOpened":
    case "transferNotDone":
    case "folderNotOpened":
    case "trustNotRecorded":
    case "filesFailed":
      return reasonSaid(error.reason);
    case "invalidSetting":
      return { key: "errors.invalidSetting", values: { field: error.field }, lists: { why: [settingProblemSaid(error.reason)] } };
    case "doesNotLoad":
      return { key: "errors.doesNotLoad", values: {}, lists: { problem: [problemSaid(error.problem)] } };
    case "refused":
      return refusalSaid(error.reason);
    case "promptGone":
      return { key: "errors.promptGone", values: {} };
    case "promptCancelled":
      return { key: "errors.promptCancelled", values: {} };
    case "teamFolderReadOnly":
      return { key: "errors.teamFolderReadOnly", values: { folder: error.folder } };
    case "teamFolderUnreachable":
      return { key: "errors.teamFolderUnreachable", values: { folder: error.folder } };
    case "teamFolderUntrusted":
      return { key: "errors.teamFolderUntrusted", values: { folder: error.folder } };
    case "teamFolderChanged":
      return { key: "errors.teamFolderChanged", values: { folder: error.folder } };
    case "changedSinceShown":
      return { key: "errors.changedSinceShown", values: { item: error.item } };
    case "updateCheckFailed":
      return { key: "errors.updateCheckFailed", values: { detail: error.detail } };
    case "moreUnderWay":
      return { key: "errors.moreUnderWay", values: {} };
    case "updateGone":
      return { key: "errors.updateGone", values: {} };
    case "updateNotAlone":
      return { key: "errors.updateNotAlone", values: {} };
    case "updateUnderWay":
      return { key: "errors.updateUnderWay", values: {} };
    case "updateRefused":
      return { key: "errors.updateRefused", values: { version: error.version, detail: error.detail } };
    case "updateFailed":
      return { key: error.closed ? "errors.updateFailedClosed" : "errors.updateFailed", values: { detail: error.detail } };
    case "updateStalled":
      return { key: "errors.updateStalled", values: { seconds: String(error.seconds) } };
    case "containerNoShell":
      return { key: "errors.containerNoShell", values: { container: error.container } };
    case "containerLacks":
      return { key: "errors.containerLacks", values: { container: error.container, program: error.program } };
    case "groupMustAsk":
      return { key: "errors.groupMustAsk", values: { name: error.name } };
    case "xServerNotStarted":
    case "notJoined":
      return { key: "errors.asGiven", values: { detail: error.detail } };
    default: {
      const unknown: never = error;
      return unknown;
    }
  }
}
