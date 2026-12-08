// The agents page's logic (SSH-64, MCP-2, MCP-6, MCP-8): which changes ask twice, and how an
// MCP client starts SpelaionSSH's server. Whether a guarded server may be turned on is the
// core's to refuse; this only decides when the page asks.
import type { AgentAccessItem, AgentServerItem, EnvironmentNameItem, McpSetupItem } from "./bindings";

/** One thing agents may be allowed to do on a server, turned on alone. */
export type Capability = "runCommands" | "readFiles" | "writeFiles";

export const CAPABILITIES: readonly Capability[] = ["runCommands", "readFiles", "writeFiles"];

/** `access` with `capability` turned on or off. */
export function withCapability(access: AgentAccessItem, capability: Capability, on: boolean): AgentAccessItem {
  switch (capability) {
    case "runCommands":
      return { ...access, runCommands: on };
    case "readFiles":
      return { ...access, readFiles: on };
    case "writeFiles":
      return { ...access, writeFiles: on };
    default: {
      const unknown: never = capability;
      return unknown;
    }
  }
}

/** Whether `capability` is on in `access`. */
export function has(access: AgentAccessItem, capability: Capability): boolean {
  switch (capability) {
    case "runCommands":
      return access.runCommands;
    case "readFiles":
      return access.readFiles;
    case "writeFiles":
      return access.writeFiles;
    default: {
      const unknown: never = capability;
      return unknown;
    }
  }
}

/** Whether going from `before` to `after` turns a capability on. */
export function turnsOn(before: AgentAccessItem, after: AgentAccessItem): boolean {
  return CAPABILITIES.some((capability) => has(after, capability) && !has(before, capability));
}

/** Whether giving `server` the access `next` must be confirmed twice first (MCP-8): a guarded
 *  server, turning something on. Turning off never asks. */
export function asksTwice(server: AgentServerItem, next: AgentAccessItem): boolean {
  return server.guarded && turnsOn(server.access, next);
}

/** The capabilities `access` turns on, in order. */
export function capabilitiesOf(access: AgentAccessItem): Capability[] {
  return CAPABILITIES.filter((capability) => has(access, capability));
}

/** A server as an audit entry or the list names it: its team folder, if any, and its id. */
export type ServerRef = { readonly folder?: string | null; readonly id: string };

/** A server's key as one text, for lists and for telling servers apart. */
export function serverKey(server: ServerRef): string {
  return server.folder == null ? server.id : `${server.folder}\u0000${server.id}`;
}

/** The last part of a team folder's path: the name a list shows beside its server's id. */
export function folderName(folder: string): string {
  const parts = folder.split(/[\\/]/).filter((part) => part !== "");
  return parts[parts.length - 1] ?? folder;
}

/** The servers whose id, folder or environment type contains `query`, ignoring case; a type
 *  by its name as `typeName` words it, in the interface's language. */
export function matching(
  servers: readonly AgentServerItem[],
  query: string,
  typeName: (name: EnvironmentNameItem) => string,
): AgentServerItem[] {
  const wanted = query.trim().toLowerCase();
  if (wanted === "") return [...servers];
  return servers.filter((server) =>
    [server.id, server.folder ?? "", server.environment == null ? "" : typeName(server.environment)].some((text) =>
      text.toLowerCase().includes(wanted),
    ),
  );
}

/** The MCP clients the page gives a snippet for. */
export type Client = "claudeCode" | "claudeDesktop" | "codex";

export const CLIENTS: readonly Client[] = ["claudeCode", "claudeDesktop", "codex"];

/** A word of a command line, quoted when it has spaces or quotes. */
function shellWord(word: string): string {
  return /[\s"']/.test(word) ? `"${word.replace(/"/g, '\\"')}"` : word;
}

/** What to add to `client`'s configuration so it starts SpelaionSSH's server. The server is
 *  named `spelaionssh`; the strings are quoted as each format wants (JSON's escaping is also
 *  TOML's for a basic string). */
export function snippet(client: Client, setup: McpSetupItem): string {
  const command = JSON.stringify(setup.command);
  const args = `[${setup.args.map((arg) => JSON.stringify(arg)).join(", ")}]`;
  switch (client) {
    case "claudeCode":
      return ["claude", "mcp", "add", "spelaionssh", "--", setup.command, ...setup.args].map(shellWord).join(" ");
    case "claudeDesktop":
      return JSON.stringify({ mcpServers: { spelaionssh: { command: setup.command, args: setup.args } } }, null, 2);
    case "codex":
      return `[mcp_servers.spelaionssh]\ncommand = ${command}\nargs = ${args}\n`;
    default: {
      const unknown: never = client;
      return unknown;
    }
  }
}
