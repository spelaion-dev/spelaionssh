// The review of agents' proposed connections, the logic that needs no window (ADR-035 §6,
// SSH-276): how each flag the core raised reads, the flags summed at the top, the connections
// by folder with their type sortable, what a connection reaches, and what adding them did. The
// core builds the review: which connections are flagged, which are ticked by default, which id
// each gets and what is written. Nothing here checks or decides any of it.
import type {
  CommandError_Serialize as CommandError,
  NotAddedEntryItem_Serialize as NotAddedEntry,
  ProposalAcceptedItem_Serialize as ProposalAccepted,
  ReachesItem_Serialize as Reaches,
  ReviewedConnectionItem_Serialize as ReviewedConnection,
  ReviewEnvironmentItem,
  ReviewFlagItem_Serialize as ReviewFlag,
} from "./bindings";
import { clearedAtPaths } from "./left.ts";
import type { StateText } from "./sessionState.ts";

/** A command's error, as the caller words it (`errorDetail`). */
export type ErrorSaid = (error: CommandError) => StateText;

function text(key: string, values: Record<string, string> = {}): StateText {
  return { key: `proposals.${key}`, values };
}

/** A key's text as the page writes it: its team folder's, or the personal one's id alone. */
function keyText(key: { readonly folder?: string | null; readonly id: string }): string {
  return key.folder == null ? key.id : `${key.id} (${key.folder})`;
}

/** One flag on its connection, as a sentence. */
export function flagText(flag: ReviewFlag): StateText {
  const from = (inherited: { readonly from?: string | null }, values: Record<string, string>, key: string): StateText =>
    inherited.from == null ? text(`flag.${key}`, values) : text(`flag.${key}From`, { ...values, from: inherited.from });
  switch (flag.kind) {
    case "password":
      return from(flag, { reference: flag.reference }, "password");
    case "agentForwarding":
      return from(flag, {}, "agentForwarding");
    case "x11":
      return from(flag, {}, "x11");
    case "loginCommands":
      return from(flag, { count: String(flag.count) }, "loginCommands");
    case "command":
      return from(flag, {}, "command");
    case "beforeConnect":
      return from(flag, { tool: flag.tool }, "beforeConnect");
    case "runsProfileProgram":
      return text("flag.runsProfileProgram", { profile: flag.profile, program: flag.program });
    case "forwardsWithSession":
      return from(flag, { ports: flag.ports.join(", ") }, "forwardsWithSession");
    case "toolOpens":
      return from(flag, { tool: flag.tool }, "toolOpens");
    case "sameHostAndPort":
      return text("flag.sameHostAndPort", { connection: keyText(flag.connection) });
    case "sameName":
      return text("flag.sameName", { connection: keyText(flag.connection) });
    case "unknownProfile":
      return text("flag.unknownProfile", { name: flag.name });
    case "unknownType":
      return text("flag.unknownType", { id: flag.id });
    case "noType":
      return text("flag.noType");
    case "typeCannotBeTold":
      return text("flag.typeCannotBeTold");
    case "missingVariable":
      return text("flag.missingVariable", { name: flag.name });
    default: {
      const unknown: never = flag;
      return unknown;
    }
  }
}

/** What flags count as the same at the top: the kind, and the value that tells them apart (the
 *  password's reference, the tool, the profile, the type, the variable). Duplicates count
 *  together whatever connection of the person's they repeat. */
function summaryOf(flag: ReviewFlag): { readonly group: string; readonly key: string; readonly values: Record<string, string> } {
  switch (flag.kind) {
    case "password":
      return { group: `password ${flag.reference}`, key: "password", values: { reference: flag.reference } };
    case "beforeConnect":
      return { group: `beforeConnect ${flag.tool}`, key: "beforeConnect", values: { tool: flag.tool } };
    case "runsProfileProgram":
      return {
        group: `runsProfileProgram ${flag.profile}`,
        key: "runsProfileProgram",
        values: { profile: flag.profile, program: flag.program },
      };
    case "toolOpens":
      return { group: `toolOpens ${flag.tool}`, key: "toolOpens", values: { tool: flag.tool } };
    case "unknownProfile":
      return { group: `unknownProfile ${flag.name}`, key: "unknownProfile", values: { name: flag.name } };
    case "unknownType":
      return { group: `unknownType ${flag.id}`, key: "unknownType", values: { id: flag.id } };
    case "missingVariable":
      return { group: `missingVariable ${flag.name}`, key: "missingVariable", values: { name: flag.name } };
    case "agentForwarding":
    case "x11":
    case "loginCommands":
    case "command":
    case "forwardsWithSession":
    case "sameHostAndPort":
    case "sameName":
    case "noType":
    case "typeCannotBeTold":
      return { group: flag.kind, key: flag.kind, values: {} };
    default: {
      const unknown: never = flag;
      return unknown;
    }
  }
}

/** The flags summed at the top ("Would send the password named directory: 12 connections"):
 *  each kind of flag once, with how many connections have it, in the order first met. */
export function flagSummary(connections: readonly ReviewedConnection[]): StateText[] {
  const groups = new Map<string, { key: string; values: Record<string, string>; connections: Set<number> }>();
  for (const connection of connections) {
    for (const flag of connection.flags) {
      const { group, key, values } = summaryOf(flag);
      const found = groups.get(group) ?? { key, values, connections: new Set<number>() };
      found.connections.add(connection.item);
      groups.set(group, found);
    }
  }
  return [...groups.values()].map((group) => text(`summary.${group.key}`, { ...group.values, count: String(group.connections.size) }));
}

/** A connection's folder under `servers/`: its id without its file's name. */
export function folderOf(id: string): string {
  const at = id.lastIndexOf("/");
  return at < 0 ? "" : id.slice(0, at);
}

/** How the connections are ordered inside each folder: as the agent sent them, or by their
 *  environment type's name. */
export type TypeOrder = "call" | "ascending" | "descending";

/** The next order when the type's heading is pressed. */
export function nextOrder(order: TypeOrder): TypeOrder {
  switch (order) {
    case "call":
      return "ascending";
    case "ascending":
      return "descending";
    case "descending":
      return "call";
    default: {
      const unknown: never = order;
      return unknown;
    }
  }
}

/** The connections by folder, the folders in the order first met; inside each, as `order` says,
 *  `typeName` giving each type's name as it is shown (one with no type sorts first). */
export function byFolder(
  connections: readonly ReviewedConnection[],
  order: TypeOrder,
  typeName: (environment: ReviewEnvironmentItem) => string,
  locale: string,
): { readonly folder: string; readonly connections: readonly ReviewedConnection[] }[] {
  const folders = new Map<string, ReviewedConnection[]>();
  for (const connection of connections) {
    const folder = folderOf(connection.id);
    folders.set(folder, [...(folders.get(folder) ?? []), connection]);
  }
  const collator = new Intl.Collator(locale, { sensitivity: "base", numeric: true });
  const sorted = (list: ReviewedConnection[]) => {
    if (order === "call") return list;
    const sign = order === "ascending" ? 1 : -1;
    return [...list].sort((a, b) => sign * collator.compare(typeName(a.environment), typeName(b.environment)) || a.item - b.item);
  };
  return [...folders.entries()].map(([folder, list]) => ({ folder, connections: sorted(list) }));
}

/** The items ticked when a review arrives: the core's, those with no flag. */
export function tickedByDefault(connections: readonly ReviewedConnection[]): Set<number> {
  return new Set(connections.filter((connection) => connection.ticked).map((connection) => connection.item));
}

/** What a connection would reach: `user@host:port` (Telnet has no user), and the way there. */
export function reachesText(reaches: Reaches, error: ErrorSaid): StateText {
  switch (reaches.kind) {
    case "ssh":
    case "telnet": {
      const target = reaches.kind === "ssh" ? `${reaches.user}@${reaches.host}:${reaches.port}` : `${reaches.host}:${reaches.port}`;
      return reaches.route.length === 0
        ? text("reaches", { target })
        : text("reachesVia", { target, route: reaches.route.join(" → ") });
    }
    case "notResolved":
      return { ...text("notResolved"), lists: { why: [error(reaches.error)] } };
    default: {
      const unknown: never = reaches;
      return unknown;
    }
  }
}

/** Why a ticked connection was not added. */
export function notAddedText(entry: NotAddedEntry, error: ErrorSaid): StateText {
  const values = { item: String(entry.item) };
  switch (entry.why.kind) {
    case "kept":
      return text("notAdded.kept", values);
    case "notWritten":
      return { ...text("notAdded.notWritten", values), lists: { why: [error(entry.why.error)] } };
    case "missing":
      return text("notAdded.missing", values);
    default: {
      const unknown: never = entry.why;
      return unknown;
    }
  }
}

/** What adding did, as sentences: how many were added and where, then each not added, why, and
 *  what earlier servers had left at the paths of those added. */
export function acceptedTexts(accepted: ProposalAccepted, destination: string, error: ErrorSaid): StateText[] {
  return [
    text("added", { count: String(accepted.added.length), destination }),
    ...accepted.notAdded.map((entry) => notAddedText(entry, error)),
    ...clearedAtPaths(accepted.cleared),
  ];
}

/** The items left out of a review because they no longer pass the rules. */
export function unreadableText(items: readonly number[]): StateText | null {
  return items.length === 0 ? null : text("unreadable", { items: items.join(", ") });
}

/** The personal folders a destination can be picked from, by path, sorted. */
export function personalFolders(folders: readonly { readonly team: string | null; readonly path: string }[], locale: string): string[] {
  const collator = new Intl.Collator(locale, { sensitivity: "base", numeric: true });
  return folders
    .filter((folder) => folder.team === null && folder.path !== "")
    .map((folder) => folder.path)
    .sort((a, b) => collator.compare(a, b));
}
