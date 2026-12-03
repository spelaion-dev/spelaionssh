// The keys and agents page's logic that needs no window (SSH-135): which texts each key and
// agent shows, and which agents a key may be loaded into.
import type { AgentItem, AgentKindItem, KeyItem } from "./bindings";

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
