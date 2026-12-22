// What an earlier server left at a path (ADR-040, MCP-2, CONN-6), as the page says it: what the
// core removed before a new server or cluster was there, and the Security page's list of agent
// access with no server. What is left, and whether it may be removed, is the core's to say.
import type { ClearedItem, LeftAccessItem } from "./bindings";
import { capabilitiesOf, type Capability, folderName } from "./agents.ts";
import type { StateText } from "./sessionState.ts";

function text(key: string, values: Record<string, string> = {}): StateText {
  return { key: `left.${key}`, values };
}

/** What was removed at the path of the one server or cluster just made, a sentence each. */
export function clearedHere(cleared: readonly ClearedItem[], what: LeftAccessItem["kind"]): StateText[] {
  return cleared.flatMap((at) => [
    ...(at.agents ? [text(what === "server" ? "serverAccess" : "clusterAccess")] : []),
    ...(at.password === "removed" ? [text("serverPassword")] : []),
    ...(at.password === "mayRemain" ? [text("serverPasswordMayRemain")] : []),
  ]);
}

/** What was removed at the paths of several, each sentence naming its paths. */
export function clearedAtPaths(cleared: readonly ClearedItem[]): StateText[] {
  const at = (key: string, which: (item: ClearedItem) => boolean): StateText[] => {
    const paths = cleared.filter(which).map((item) => item.id);
    return paths.length === 0 ? [] : [text(key, { paths: paths.join(", ") })];
  };
  return [
    ...at("accessAt", (item) => item.agents),
    ...at("passwordAt", (item) => item.password === "removed"),
    ...at("passwordMayRemainAt", (item) => item.password === "mayRemain"),
  ];
}

function capabilityText(capability: Capability): StateText {
  return { key: `agents.${capability}`, values: {} };
}

/** What agents could do at a path with no server, by where; empty when nothing. */
export function couldDo(left: LeftAccessItem): StateText[] {
  const line = (key: string, access: LeftAccessItem["access"]): StateText[] => {
    const capabilities = capabilitiesOf(access).map(capabilityText);
    return capabilities.length === 0 ? [] : [{ ...text(key), lists: { capabilities } }];
  };
  switch (left.kind) {
    case "server":
      return [...line("onTheServer", left.access), ...line("inItsContainers", left.containers)];
    case "cluster":
      return line("inItsPods", left.access);
    default: {
      const unknown: never = left.kind;
      return unknown;
    }
  }
}

/** What the person is asked before it is removed: what goes, and why the server may still be. */
export function removeQuestion(left: LeftAccessItem): StateText[] {
  const what = text(left.kind === "server" ? "removeServer" : "removeCluster", { path: left.id });
  if (left.folder == null) return [what];
  const folder = folderName(left.folder);
  switch (left.place) {
    case "noServer":
      return [what, text("removeOtherBranch", { folder })];
    case "unavailable":
      return [what, text("removeUnavailable", { folder })];
    default: {
      const unknown: never = left.place;
      return unknown;
    }
  }
}
