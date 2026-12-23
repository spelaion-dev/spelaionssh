// The agents page's logic (SSH-64, SSH-232, MCP-2, MCP-4, MCP-6, MCP-8, CONT-12): which changes ask
// twice and what each switch is about. Whether
// a guarded server or cluster may be turned on is the core's to refuse; this only decides when
// the page asks.
import type {
  AgentAccessItem,
  AgentClusterItem,
  AgentRuleItem,
  AgentRulesItem,
  AgentServerItem,
  AgentServersItem,
  AgentTargetItem,
  EnvironmentNameItem,
} from "./bindings";
import type { StateText } from "./sessionState.ts";

/** One thing agents may be allowed to do on a server, turned on alone. */
export type Capability = "runCommands" | "readFiles" | "writeFiles" | "interactiveShells";

/** Every capability, as a server itself has them. */
export const CAPABILITIES: readonly Capability[] = ["runCommands", "readFiles", "writeFiles", "interactiveShells"];

/** What a server's containers or a cluster's pods may be given: never a shell of the agent's
 *  own (ADR-028), which the core refuses there. */
export const INSIDE_CAPABILITIES: readonly Capability[] = ["runCommands", "readFiles", "writeFiles"];

/** A box of the page: a capability, or approving each call in the app (ADR-034), which is not
 *  a capability: it gives agents nothing, and goes on a server itself alone. */
export type Switch = Capability | "approveInApp";

/** The boxes of a server itself. */
export const SERVER_SWITCHES: readonly Switch[] = [...CAPABILITIES, "approveInApp"];

/** `access` with `capability` turned on or off. */
export function withCapability(access: AgentAccessItem, capability: Switch, on: boolean): AgentAccessItem {
  switch (capability) {
    case "runCommands":
      return { ...access, runCommands: on };
    case "readFiles":
      return { ...access, readFiles: on };
    case "writeFiles":
      return { ...access, writeFiles: on };
    case "interactiveShells":
      return { ...access, interactiveShells: on };
    case "approveInApp":
      return { ...access, approveInApp: on };
    default: {
      const unknown: never = capability;
      return unknown;
    }
  }
}

/** Whether `capability` is on in `access`. */
export function has(access: AgentAccessItem, capability: Switch): boolean {
  switch (capability) {
    case "runCommands":
      return access.runCommands;
    case "readFiles":
      return access.readFiles;
    case "writeFiles":
      return access.writeFiles;
    case "interactiveShells":
      return access.interactiveShells;
    case "approveInApp":
      return access.approveInApp;
    default: {
      const unknown: never = capability;
      return unknown;
    }
  }
}

/** Whether going from `before` to `after` gives agents more: a capability turned on, or the
 *  person's approval of each call in the app turned off (the core asks twice for both). */
export function turnsOn(before: AgentAccessItem, after: AgentAccessItem): boolean {
  return (
    CAPABILITIES.some((capability) => has(after, capability) && !has(before, capability)) ||
    (before.approveInApp && !after.approveInApp)
  );
}

/** Where on a server a switch is: the server itself, or its containers (CONT-12), each turned
 *  on apart. */
export type Place = "server" | "containers";

export const PLACES: readonly Place[] = ["server", "containers"];

/** What agents may do at `place` on `server`. */
export function accessAt(server: AgentServerItem, place: Place): AgentAccessItem {
  switch (place) {
    case "server":
      return server.access;
    case "containers":
      return server.containers;
    default: {
      const unknown: never = place;
      return unknown;
    }
  }
}

/** What a switch, or a question about one, is about: a server itself, its containers, or a
 *  cluster entry's pods. */
export type About =
  | { readonly kind: "server"; readonly server: AgentServerItem }
  | { readonly kind: "containers"; readonly server: AgentServerItem }
  | { readonly kind: "cluster"; readonly cluster: AgentClusterItem };

/** What agents may do at `about`. */
export function accessOf(about: About): AgentAccessItem {
  switch (about.kind) {
    case "server":
      return about.server.access;
    case "containers":
      return about.server.containers;
    case "cluster":
      return about.cluster.access;
    default: {
      const unknown: never = about;
      return unknown;
    }
  }
}

/** Whether turning something on at `about` is asked twice (MCP-8). */
export function isGuarded(about: About): boolean {
  switch (about.kind) {
    case "server":
    case "containers":
      return about.server.guarded;
    case "cluster":
      return about.cluster.guarded;
    default: {
      const unknown: never = about;
      return unknown;
    }
  }
}

/** A change to something guarded, as the person is asked about it twice (MCP-8). */
export type GuardedChange = {
  readonly about: About;
  readonly next: AgentAccessItem;
  /** It turns off the person's approval of each call in the app (ADR-034), and turns nothing on. */
  readonly endsApproval: boolean;
  readonly step: "first" | "second";
};

/** What a dialog about a guarded change says: its title, its paragraphs and the button that goes
 *  on. Turning agents on and turning the person's approval off are different questions
 *  (SSH-353). `named` is the server or cluster and its environment type as the page names them.
 *  `rules` hold for every agent (ADR-039): with every write asked about, turning one server's
 *  approval off changes nothing yet, and with every agent read-only nothing runs (SSH-375). */
export function guardedQuestion(
  { about, next, endsApproval, step }: GuardedChange,
  named: { readonly server: string; readonly environment: string },
  rules: Pick<AgentRulesItem, "readOnly" | "approveEveryWrite">,
): { readonly title: StateText; readonly body: readonly StateText[]; readonly confirm: StateText } {
  const text = (key: string): StateText => ({ key: `agents.${key}`, values: {} });
  const allowed = capabilitiesOf(next);
  const body = (key: string): StateText => ({
    key: `agents.${key}`,
    values: { ...named },
    lists: { capabilities: allowed.map(text) },
  });
  const cluster = about.kind === "cluster";
  const readOnly = rules.readOnly ? [text("confirmReadOnly")] : [];
  switch (step) {
    case "first":
      return endsApproval
        ? {
            title: text(cluster ? "endApprovalTitleCluster" : "endApprovalTitle"),
            body: [
              body(allowed.length === 0 ? "endApprovalBodyNothing" : "endApprovalBody"),
              ...readOnly,
              text(rules.approveEveryWrite ? "confirmStillAsked" : "confirmEndsApproval"),
            ],
            confirm: text("confirmContinue"),
          }
        : {
            title: text(cluster ? "confirmTitleCluster" : "confirmTitle"),
            body: [body("confirmBody")],
            confirm: text("confirmContinue"),
          };
    case "second":
      return endsApproval
        ? {
            title: text("confirmAgainTitle"),
            body: [
              body(
                rules.approveEveryWrite
                  ? allowed.length === 0
                    ? "endApprovalAgainStillAskedNothing"
                    : "endApprovalAgainStillAsked"
                  : allowed.length === 0
                    ? "endApprovalAgainBodyNothing"
                    : "endApprovalAgainBody",
              ),
              ...readOnly,
            ],
            confirm: text("endApprovalConfirm"),
          }
        : { title: text("confirmAgainTitle"), body: [body("confirmAgainBody")], confirm: text("confirmTurnOn") };
    default: {
      const unknown: never = step;
      return unknown;
    }
  }
}

/** The capabilities `access` turns on that change something, in order: every one but reading. */
export function changingOf(access: AgentAccessItem): Capability[] {
  return capabilitiesOf(access).filter((capability) => capability !== "readFiles");
}

/** Where setting `rule` (ADR-039) lets agents change something they could not, or not without
 *  the person's yes: with read-only turned off, wherever a box lets them; with asking before
 *  every write turned off, there too, but where each call is approved anyway. */
export function loosened(listing: Pick<AgentServersItem, "servers" | "clusters">, rule: AgentRuleItem): About[] {
  const everywhere: About[] = [
    ...listing.servers.flatMap((server): About[] => [
      { kind: "server", server },
      { kind: "containers", server },
    ]),
    ...listing.clusters.map((cluster): About => ({ kind: "cluster", cluster })),
  ];
  const changing = everywhere.filter((about) => changingOf(accessOf(about)).length > 0);
  switch (rule.kind) {
    case "readOnly":
      return rule.on ? [] : changing;
    case "approveEveryWrite":
      return rule.on ? [] : changing.filter((about) => !accessOf(about).approveInApp);
    case "approvalWaitSeconds":
    case "approvalNotice":
      return [];
    default: {
      const unknown: never = rule;
      return unknown;
    }
  }
}

/** A time left as a clock shows it, `1:58`: whole seconds, rounded up, never under zero. */
export function clock(milliseconds: number): string {
  const seconds = Math.max(0, Math.ceil(milliseconds / 1000));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

/** What a change at `place` on `server` is about, as the core is told. */
export function serverTarget(server: AgentServerItem, place: Place): AgentTargetItem {
  const folder = server.folder ?? null;
  switch (place) {
    case "server":
      return { kind: "server", folder, id: server.id };
    case "containers":
      return { kind: "containers", folder, id: server.id };
    default: {
      const unknown: never = place;
      return unknown;
    }
  }
}

/** What a change to `cluster`'s pods is about, as the core is told. */
export function clusterTarget(cluster: AgentClusterItem): AgentTargetItem {
  return { kind: "cluster", folder: cluster.folder ?? null, id: cluster.id };
}

/** Whether going from `before` to `next` on something `guarded` must be confirmed twice first
 *  (MCP-8): a guarded server, its containers or a guarded cluster, turning something on, or
 *  turning off the approval of each call in the app. Turning a capability off never asks. */
export function asksTwice(guarded: boolean, before: AgentAccessItem, next: AgentAccessItem): boolean {
  return guarded && turnsOn(before, next);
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

/** What the search finds a server or a cluster entry by. */
type Findable = {
  readonly id: string;
  readonly folder?: string | null;
  readonly environment?: EnvironmentNameItem | null;
};

/** The servers (or cluster entries) whose id, folder or environment type contains `query`,
 *  ignoring case; a type by its name as `typeName` words it, in the interface's language. */
export function matching<T extends Findable>(
  servers: readonly T[],
  query: string,
  typeName: (name: EnvironmentNameItem) => string,
): T[] {
  const wanted = query.trim().toLowerCase();
  if (wanted === "") return [...servers];
  return servers.filter((server) =>
    [server.id, server.folder ?? "", server.environment == null ? "" : typeName(server.environment)].some((text) =>
      text.toLowerCase().includes(wanted),
    ),
  );
}
