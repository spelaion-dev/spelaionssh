// External tools' logic that needs no window (SSH-128, CONN-8, ADR-018): a tool's name and
// whether it can start here, as text; a started tool's state; the palette's entries for the
// servers' tools; and the person's own tools as Settings' Tools types them. The core decides
// what each tool starts, with which values, and refuses what it must: the page only shows its
// state and carries the person's choice.
import type {
  ConnectionItem_Serialize,
  ConnectionKeyItem_Serialize,
  ForwardRunItem,
  OwnToolItem,
  ServerToolItem,
  ToolRunItem,
  ToolSetupItem,
  ToolStateItem,
} from "./bindings";

export type ToolRun = ToolRunItem;

/** A text with its translation key and values. */
export type Text = { readonly key: string; readonly values: Readonly<Record<string, string>> };

function text(key: string, values: Record<string, string> = {}): Text {
  return { key: `tools.${key}`, values };
}

/** The tools the app brings, which the page names in the person's language. */
const BUILT_IN = ["rdp", "vnc", "browser"] as const;
type BuiltIn = (typeof BUILT_IN)[number];

function builtInName(name: string): BuiltIn | null {
  return (BUILT_IN as readonly string[]).includes(name) ? (name as BuiltIn) : null;
}

/** A tool's name as the person reads it: an app's tool in their language, theirs as written.
 *  `builtIn` says whether the name is the app's here (a tool of the person's may take it). */
export function toolName(name: string, builtIn: boolean): Text {
  const known = builtIn ? builtInName(name) : null;
  return known === null ? text("own", { name }) : text(`builtIn.${known}`);
}

/** Why a tool cannot start here, or `null` when it can: never a reason to hide it. */
export function setupText(setup: ToolSetupItem): Text | null {
  switch (setup.kind) {
    case "ready":
      return null;
    case "notSetUp":
      return text("setup.notSetUp");
    case "programMissing":
      return text("setup.programMissing", { program: setup.program });
    default: {
      const unknown: never = setup;
      return unknown;
    }
  }
}

/** The tools a listed server names; none for a file that does not load. */
export function toolsOf(connection: ConnectionItem_Serialize): readonly ServerToolItem[] {
  return connection.listing.kind === "server" ? connection.listing.tools : [];
}

/** The tool that opens when the server is opened, instead of a terminal. */
export function openerOf(connection: ConnectionItem_Serialize): ServerToolItem | null {
  return toolsOf(connection).find((tool) => tool.opens) ?? null;
}

/** Where a running tool's forward listens, when the forwards list has it. */
function forwardPort(state: ToolStateItem, forwards: readonly ForwardRunItem[]): number | null {
  if (state.kind !== "running" || state.forward === null) return null;
  const id = state.forward;
  const forward = forwards.find((run) => run.id === id);
  return forward?.state.kind === "listening" ? forward.state.port : null;
}

/** A started tool's state as a sentence, with the forward that carries it once it runs. */
export function toolStateText(run: ToolRun, forwards: readonly ForwardRunItem[]): Text {
  const state = run.state;
  switch (state.kind) {
    case "starting":
      return text("state.starting");
    case "running": {
      const port = forwardPort(state, forwards);
      return port === null ? text("state.running") : text("state.runningThrough", { port: String(port) });
    }
    case "ended":
      return state.code === null || state.code === 0 ? text("state.ended") : text("state.endedWith", { code: String(state.code) });
    case "failed":
      return text("state.failed", { message: state.message });
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** Whether a started tool still works, and so can be stopped. */
export function isToolRunning(run: ToolRun): boolean {
  return run.state.kind === "starting" || run.state.kind === "running";
}

/** The tool a forward carries, when one of the started tools runs through it. */
export function toolOfForward(forward: ForwardRunItem, tools: readonly ToolRun[]): ToolRun | null {
  return tools.find((run) => run.state.kind === "running" && run.state.forward === forward.id) ?? null;
}

/** One entry of the palette: a server opened in one of its tools. */
export type ToolEntry = {
  readonly id: string;
  readonly key: ConnectionKeyItem_Serialize;
  readonly server: string;
  readonly tool: ServerToolItem;
};

/** How many of the servers' tools the palette lists at most. */
export const PALETTE_TOOLS = 20;

/** The servers' tools whose words match every word typed (the server's name, then the tool's
 *  name as the person reads it): none until something is typed, at most `PALETTE_TOOLS`. */
export function paletteEntries(
  connections: readonly ConnectionItem_Serialize[],
  query: string,
  serverName: (connection: ConnectionItem_Serialize) => string,
  shownTool: (tool: ServerToolItem) => string,
): ToolEntry[] {
  const words = query.toLocaleLowerCase().split(/\s+/).filter((word) => word !== "");
  if (words.length === 0) return [];
  const found: ToolEntry[] = [];
  for (const connection of connections) {
    const server = serverName(connection);
    for (const tool of toolsOf(connection)) {
      const haystack = `${server} ${shownTool(tool)} ${tool.name}`.toLocaleLowerCase();
      if (!words.every((word) => haystack.includes(word))) continue;
      found.push({ id: `${connection.key.folder ?? ""}|${connection.key.id}|${tool.name}`, key: connection.key, server, tool });
      if (found.length === PALETTE_TOOLS) return found;
    }
  }
  return found;
}

/** One of the person's own tools, as Settings' Tools types it: one argument per line. */
export type OwnToolRow = {
  readonly name: string;
  readonly program: string;
  readonly args: string;
  readonly port: string;
  readonly timeLimit: string;
};

export const EMPTY_OWN_TOOL: OwnToolRow = { name: "", program: "", args: "", port: "", timeLimit: "" };

export function ownToolRowOf(tool: OwnToolItem): OwnToolRow {
  return {
    name: tool.name,
    program: tool.program,
    args: tool.args.join("\n"),
    port: tool.port === null ? "" : String(tool.port),
    timeLimit: tool.timeLimit === null ? "" : String(tool.timeLimit),
  };
}

/** The field of a row the person must change before saving. */
export type OwnToolProblem = { readonly row: number; readonly field: "name" | "program" | "port" | "timeLimit" | "duplicate" };

function wholeNumber(value: string, min: number, max: number): number | null {
  const trimmed = value.trim();
  if (trimmed === "") return null;
  if (!/^\d+$/.test(trimmed)) return Number.NaN;
  const parsed = Number(trimmed);
  return parsed >= min && parsed <= max ? parsed : Number.NaN;
}

/** What Settings' Tools saves, or the first field to change. The configuration checks the list
 *  again, placeholders included, and saves nothing it would not load. */
export function ownToolsOf(rows: readonly OwnToolRow[]): { readonly ok: OwnToolItem[] } | { readonly problem: OwnToolProblem } {
  const tools: OwnToolItem[] = [];
  for (const [row, tool] of rows.entries()) {
    const name = tool.name.trim();
    if (!/^[a-z0-9_-]{1,64}$/.test(name)) return { problem: { row, field: "name" } };
    if (tools.some((known) => known.name === name)) return { problem: { row, field: "duplicate" } };
    if (tool.program.trim() === "") return { problem: { row, field: "program" } };
    const port = wholeNumber(tool.port, 1, 65535);
    if (Number.isNaN(port)) return { problem: { row, field: "port" } };
    const timeLimit = wholeNumber(tool.timeLimit, 1, 3600);
    if (Number.isNaN(timeLimit)) return { problem: { row, field: "timeLimit" } };
    tools.push({
      name,
      program: tool.program.trim(),
      // One per line, as typed: an empty line is no argument.
      args: tool.args.split(/\r?\n/).filter((arg) => arg !== ""),
      port,
      timeLimit,
    });
  }
  return { ok: tools };
}

/** Whether a tool's arguments take a web page's scheme or path: the editor offers them then. */
export function takesWebPage(args: readonly string[]): boolean {
  return args.some((arg) => arg.includes("{scheme}") || arg.includes("{path}"));
}
