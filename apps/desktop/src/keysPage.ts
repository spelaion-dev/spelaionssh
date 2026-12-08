// The keys and agents page's logic that needs no window (SSH-135, SSH-164): which texts each key
// and agent shows, which agents a key may be loaded into, what each key offers, and the checks
// and questions of making, changing, converting and installing a key.
import type { AgentItem, AgentKindItem, ConnectionItem_Serialize, ConnectionTree_Serialize, EnvironmentNameItem, KeyItem } from "./bindings";

/** A text and its values, translated by the page. */
export type Text = { readonly key: string; readonly values: Readonly<Record<string, string>> };

function text(key: string, values: Record<string, string> = {}): Text {
  return { key: `keys.${key}`, values };
}

/** An agent's name, as the person knows it. */
export function agentName(kind: AgentKindItem): Text {
  switch (kind) {
    case "sshAgent":
      return text("agent.sshAgent");
    case "openSsh":
      return text("agent.openSsh");
    case "pageant":
      return text("agent.pageant");
    default: {
      const unknown: never = kind;
      return unknown;
    }
  }
}

/** What an agent's line says: running with how many keys, not running, or not answering. */
export function agentStatus(agent: AgentItem): Text {
  const state = agent.state;
  switch (state.state) {
    case "answering":
      return text("agentAnswering", { count: String(state.keys.length) });
    case "notRunning":
      return text("agentNotRunning", { why: state.why });
    case "failed":
      return text("agentFailed", { message: state.message });
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** What a key's line says of its file: its algorithm and fingerprint, or why there is none. */
export function keyFileText(key: KeyItem): Text {
  const file = key.file;
  switch (file.kind) {
    case "read":
      return text("fingerprint", { algorithm: file.algorithm, fingerprint: file.fingerprint });
    case "missing":
      return text("missing");
    case "unreadable":
      return text("unreadable");
    default: {
      const unknown: never = file;
      return unknown;
    }
  }
}

/** Who uses a key: the servers that name it, the default keys, or nobody. */
export function keyUseText(key: KeyItem): Text {
  if (key.servers.length > 0) return text("usedBy", { names: key.servers.join(", ") });
  return key.default ? text("default") : text("unused");
}

/** The agents a key may be loaded into: those that answer and do not hold it already. A key
 *  whose file is missing is loaded into none. */
export function loadableInto(key: KeyItem, agents: readonly AgentItem[]): AgentKindItem[] {
  if (key.file.kind === "missing") return [];
  return agents
    .filter((agent) => agent.state.state === "answering" && !key.inAgents.includes(agent.kind))
    .map((agent) => agent.kind);
}

/** When no agent answers, how to start the system's own: the app starts and installs none. */
export function noAgentHelp(agents: readonly AgentItem[]): Text | null {
  if (agents.some((agent) => agent.state.state === "answering")) return null;
  return agents.some((agent) => agent.kind === "sshAgent") ? text("noAgentUnix") : text("noAgentWindows");
}

/** A PuTTY key file: it is saved as OpenSSH, not changed in place. */
export function isPpk(path: string): boolean {
  return /\.ppk$/i.test(path.trim());
}

/** What a key offers beside loading it (SSH-164): its public half once its file reads. */
export type KeyActions = { readonly copy: boolean; readonly changePassphrase: boolean; readonly saveAsOpenSsh: boolean; readonly install: boolean };

export function keyActions(key: KeyItem): KeyActions {
  const read = key.file.kind === "read";
  const ppk = isPpk(key.path);
  return { copy: read, changePassphrase: read && !ppk, saveAsOpenSsh: read && ppk, install: read };
}

/** Where "Save as OpenSSH…" proposes to write a `.ppk` key: the same path without `.ppk`. */
export function openSshPathFor(ppk: string): string {
  const trimmed = ppk.trim();
  const stem = trimmed.replace(/\.ppk$/i, "");
  return stem === "" || stem === trimmed || /[\\/]$/.test(stem) ? `${trimmed}_openssh` : stem;
}

/** Why a new passphrase cannot be used, or `null`: none is a choice of its own, and a
 *  passphrase must be typed twice the same. */
export function passphraseProblem(first: string, second: string, none: boolean): Text | null {
  if (none) return null;
  if (first === "") return text("passphraseEmpty");
  if (first !== second) return text("passphraseMismatch");
  return null;
}

/** A variable's name, as `user.toml` and `${user.name}` take it. */
export function validVariableName(name: string): boolean {
  return /^[A-Za-z_][A-Za-z0-9_.-]*$/.test(name.trim());
}

/** The servers a key can be installed on: SSH servers that load, by name. */
export function installTargets(tree: ConnectionTree_Serialize, locale: string): ConnectionItem_Serialize[] {
  const collator = new Intl.Collator(locale, { sensitivity: "base", numeric: true });
  return tree.connections
    .filter((item) => item.listing.kind === "server" && item.listing.protocol === "ssh")
    .sort((a, b) => collator.compare(serverName(a), serverName(b)));
}

function serverName(item: ConnectionItem_Serialize): string {
  return item.listing.kind === "server" ? item.listing.name : item.key.id;
}

/** The questions before installing a key on a server, in order: the first names the server and
 *  the account; a server of a guarded environment type asks a second time, naming it
 *  (ADR-017) by its name as `typeName` words it. */
export function installQuestions(
  file: string,
  server: ConnectionItem_Serialize,
  typeName: (name: EnvironmentNameItem) => string,
): Text[] {
  const listing = server.listing;
  const name = serverName(server);
  const account = listing.kind === "server" ? listing.user : null;
  const first =
    account === null || account === ""
      ? text("installAskNoUser", { file, server: name })
      : text("installAsk", { file, server: name, account });
  const environment = listing.kind === "server" ? listing.environment : null;
  if (environment?.kind === "type" && environment.guarded) {
    return [first, text("installAskGuarded", { server: name, environment: typeName(environment.name) })];
  }
  return [first];
}
