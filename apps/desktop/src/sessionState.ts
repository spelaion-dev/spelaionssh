// A session's state as text (TERM-5, docs/ui-guidelines.md: state is written as text, never
// shown by color alone). The state is the core's, read as its generated type.
import type { TFunction } from "i18next";
import type {
  FailureKindItem,
  LoginTriedItem,
  SavedContainerProblemItem,
  SessionNoticeItem,
  StartDirectoryProblemItem,
  SessionStateItem,
  StoredKeyItem,
} from "./bindings";
import { type ConnectionKey, keyText } from "./connections.ts";
import {
  argumentProblemText,
  connectFailureText,
  hopFailureText,
  hopValues,
  programMissingText,
  routeFailureText,
  secretFailureText,
} from "./failureParts.ts";

/** A translation key and its values, in the `shell` namespace; a value that is a list of texts
 *  (`lists`) is translated item by item and joined (`sayText`). */
export type StateText = {
  readonly key: string;
  readonly values: Readonly<Record<string, string>>;
  readonly lists?: Readonly<Record<string, readonly StateText[]>>;
};

/** A text in the interface's language: its lists' items said first, then joined. */
export function sayText(t: TFunction<"shell">, text: StateText): string {
  const values: Record<string, string> = { ...text.values };
  for (const [name, items] of Object.entries(text.lists ?? {})) {
    values[name] = items.map((item) => sayText(t, item)).join(t("shell:session.failure.listSeparator"));
  }
  return t(text.key, values);
}

/** A way of logging in that was tried, as the person reads it. */
function triedText(tried: LoginTriedItem): StateText {
  switch (tried.kind) {
    case "password":
      return { key: "session.failure.tried.password", values: {} };
    case "keyboardInteractive":
      return { key: "session.failure.tried.keyboardInteractive", values: {} };
    case "agent":
      return { key: "session.failure.tried.agent", values: {} };
    case "key":
      return tried.path === null || tried.path === undefined
        ? { key: "session.failure.tried.noKey", values: {} }
        : { key: "session.failure.tried.key", values: { path: tried.path } };
    default: {
      const unknown: never = tried;
      return unknown;
    }
  }
}

/** Why a container saved as a connection was not opened (SSH-96). Container names are the
 *  engine's, joined as a list of names. */
function savedContainerText(problem: SavedContainerProblemItem): StateText {
  const prefix = "session.failure.savedContainer";
  switch (problem.kind) {
    case "noAnswer":
    case "noEngine":
      return { key: `${prefix}.${problem.kind}`, values: { engine: problem.engine } };
    case "noEngines":
      return { key: `${prefix}.noEngines`, values: {} };
    case "engineSaid":
      return { key: `${prefix}.engineSaid`, values: { engine: problem.engine, detail: problem.detail } };
    case "notFound":
    case "several": {
      const by = problem.by;
      const engine = problem.kind === "notFound" ? problem.engine : "";
      const values = { engine, containers: problem.containers.join(", "), number: String(problem.containers.length) };
      const empty = problem.kind === "notFound" && problem.containers.length === 0 ? "Empty" : "";
      switch (by.kind) {
        case "name":
          return { key: `${prefix}.${problem.kind}Name${empty}`, values: { ...values, name: by.name } };
        case "label":
          return { key: `${prefix}.${problem.kind}Label${empty}`, values: { ...values, label: by.label } };
        default: {
          const unknown: never = by;
          return unknown;
        }
      }
    }
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why the program of the person's network profile stopped a connection (ADR-046). Where its output
 *  is depends on who opened the route, so nothing here says it. */
function profileProgramText(kind: Extract<FailureKindItem, { kind: "profileProgram" }>): StateText {
  const { profile, program, problem } = kind;
  const values = { profile, program };
  const key = (name: string) => `session.failure.profileProgram.${name}`;
  switch (problem.kind) {
    case "exited":
      return { key: key("exited"), values: { ...values, code: String(problem.code) } };
    case "ended":
      return { key: key("ended"), values };
    case "timedOut":
    case "notStopped":
      return { key: key(problem.kind), values: { ...values, seconds: String(problem.seconds) } };
    case "notStarted":
    case "notHeld":
      return { key: key(problem.kind), values: { ...values, detail: problem.detail } };
    case "didNotStart":
      return { key: key("notStarted"), values: { ...values, detail: `${problem.program}: ${problem.detail}` } };
    case "programMissing":
      return { key: key("why"), values, lists: { why: [programMissingText(problem.missing)] } };
    case "onlyWhenStarted":
      return { key: key("onlyWhenStarted"), values: { ...values, connection: problem.connection } };
    // Only of a tool of the person's: a profile's program has no name to look up, no values of the
    // server and no team folder to answer for.
    case "notDefined":
    case "arguments":
    case "answerNotKept":
    case "answersUnreadable":
      return { key: key("couldNotStart"), values };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a session did not connect, worded from its kind and values (SSH-178): only what a server
 *  or the system said stays in its own words, inside a sentence of ours. */
export function failureText(kind: FailureKindItem): StateText {
  switch (kind.kind) {
    case "hostKeyChanged":
      return { key: "session.hostKeyChanged.status", values: {} };
    case "hostKeyRevoked":
      return { key: "session.hostKeyRevoked.status", values: {} };
    case "hybridHostKeyMissing":
      return { key: "session.hybridHostKeyMissing.status", values: {} };
    // The person said no in a dialog, or closed the session while it connected.
    case "cancelled":
      return { key: "session.cancelled", values: {} };
    case "hostKeyRejected":
      return { key: "session.failure.hostKeyRejected", values: { hop: String(kind.hop.number), host: kind.hop.host } };
    case "authentication": {
      const values = { hop: String(kind.hop.number), host: kind.hop.host, user: kind.user };
      return kind.tried.length === 0
        ? { key: "session.failure.authenticationNothing", values }
        : { key: "session.failure.authentication", values, lists: { tried: kind.tried.map(triedText) } };
    }
    case "unreachable": {
      const place = kind.place;
      switch (place.kind) {
        case "hop":
          return {
            key: "session.failure.unreachableHop",
            values: { hop: String(place.hop.number), host: place.hop.host, detail: kind.detail },
          };
        case "device":
          return {
            key: "session.failure.unreachableDevice",
            values: { host: place.host, port: String(place.port), detail: kind.detail },
          };
        default: {
          const unknown: never = place;
          return unknown;
        }
      }
    }
    case "timeout":
      return {
        key: "session.failure.timeout",
        values: { hop: String(kind.hop.number), host: kind.hop.host, seconds: String(kind.seconds) },
      };
    case "proxy":
      return { key: `session.failure.proxy.${kind.problem}`, values: { proxy: kind.proxy, detail: kind.detail } };
    case "sessionRefused":
      return {
        key: "session.failure.sessionRefused",
        values: { hop: String(kind.hop.number), host: kind.hop.host, open: String(kind.open) },
      };
    // Its output is in the terminal, above.
    case "beforeConnect": {
      const problem = kind.problem;
      const tool = kind.tool;
      switch (problem.kind) {
        case "notStopped":
          return { key: "session.failure.beforeConnect.notStopped", values: { tool, seconds: String(problem.seconds) } };
        case "notDefined":
        case "ended":
          return { key: `session.failure.beforeConnect.${problem.kind}`, values: { tool } };
        case "exited":
          return { key: "session.failure.beforeConnect.exited", values: { tool, code: String(problem.code) } };
        case "timedOut":
          return { key: "session.failure.beforeConnect.timedOut", values: { tool, seconds: String(problem.seconds) } };
        case "notStarted":
        case "notHeld":
        case "answerNotKept":
        case "answersUnreadable":
          return { key: `session.failure.beforeConnect.${problem.kind}`, values: { tool, detail: problem.detail } };
        case "programMissing":
          return { key: "session.failure.beforeConnect.why", values: { tool }, lists: { why: [programMissingText(problem.missing)] } };
        case "didNotStart":
          return {
            key: "session.failure.beforeConnect.didNotStart",
            values: { tool, program: problem.program, detail: problem.detail },
          };
        case "arguments":
          return { key: "session.failure.beforeConnect.why", values: { tool }, lists: { why: [argumentProblemText(problem.problem)] } };
        case "onlyWhenStarted":
          return { key: "session.failure.beforeConnect.onlyWhenStarted", values: { tool, connection: problem.connection } };
        default: {
          const unknown: never = problem;
          return unknown;
        }
      }
    }
    case "profileProgram":
      return profileProgramText(kind);
    case "savedContainer":
      return savedContainerText(kind.problem);
    case "notForwarded":
      return {
        key: "session.failure.notForwarded",
        values: { hop: String(kind.hop.number), host: kind.hop.host, detail: kind.detail },
      };
    case "unknownEncoding":
      return { key: "session.failure.unknownEncoding", values: { encoding: kind.encoding } };
    case "secretsStopped":
      return { key: "session.failure.secretsStopped", values: {} };
    case "noTerminal":
      return { key: "session.failure.noTerminal", values: { detail: kind.detail } };
    case "programDidNotStart":
      return { key: "session.failure.programDidNotStart", values: { program: kind.program, detail: kind.detail } };
    case "hop":
      return { key: "session.failure.hop", values: hopValues(kind.hop), lists: { problem: [hopFailureText(kind.problem)] } };
    case "route":
      return { key: "session.failure.route", values: {}, lists: { problem: [routeFailureText(kind.problem)] } };
    case "connect":
      return {
        key: "session.failure.connect",
        values: hopValues(kind.hop),
        lists: { problem: [connectFailureText(kind.problem)] },
      };
    case "secrets":
      return { key: "session.failure.secrets", values: {}, lists: { problem: [secretFailureText(kind.problem)] } };
    case "coreClosing":
      return { key: "session.failure.coreClosing", values: {} };
    case "updateInstalling":
      return { key: "session.failure.updateInstalling", values: {} };
    case "other":
      return { key: "session.failure.other", values: { detail: kind.detail } };
    default: {
      const unknown: never = kind;
      return unknown;
    }
  }
}

/** The translation key and values of a state's text, in the `shell` namespace. */
export function stateText(state: SessionStateItem): StateText {
  switch (state.state) {
    case "connecting": {
      const stage = state.stage;
      switch (stage.kind) {
        case "beforeConnect":
          return { key: "session.beforeConnect", values: { tool: stage.tool } };
        case "profileProgram":
          return { key: "session.profileProgram", values: { profile: stage.profile, program: stage.program } };
        case "proxy":
          return { key: "session.connectingProxy", values: {} };
        case "hop":
          return stage.total > 1
            ? { key: "session.connectingHop", values: { hop: String(stage.index + 1), total: String(stage.total) } }
            : { key: "session.connecting", values: {} };
        case "opening":
          return { key: "session.opening", values: {} };
        default: {
          const unknown: never = stage;
          return unknown;
        }
      }
    }
    case "connected":
      return { key: "session.connected", values: {} };
    case "disconnected": {
      const reason = state.reason;
      switch (reason.kind) {
        case "ended":
          return reason.exit_status === null
            ? { key: "session.ended", values: {} }
            : { key: "session.endedWithStatus", values: { status: String(reason.exit_status) } };
        case "lost":
          return { key: "session.lost", values: { detail: reason.message } };
        case "containerEnded":
          return reason.exit_status === null
            ? { key: "session.containerEnded", values: {} }
            : { key: "session.containerEndedWithStatus", values: { status: String(reason.exit_status) } };
        default: {
          const unknown: never = reason;
          return unknown;
        }
      }
    }
    case "failed":
      return failureText(state.failure.kind);
    case "closed":
      return { key: "session.closed", values: {} };
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** A server's key refused because it changed or is revoked (AUTH-4, ADR-007): the blocking
 *  error its tab shows, naming the file and line of the stored key. There is no way to accept
 *  it from the window: the person removes the old key deliberately. `null` for anything else. */
export function refusedKey(state: SessionStateItem): {
  readonly title: StateText;
  readonly body: StateText;
  readonly where: StateText;
  readonly todo: StateText;
} | null {
  if (state.state !== "failed") return null;
  const failure = state.failure;
  const hop = failure.stage.kind === "hop" ? String(failure.stage.index + 1) : "1";
  const texts = (prefix: string, stored: StoredKeyItem) => ({
    title: { key: `${prefix}.title`, values: { host: stored.host } },
    body: { key: `${prefix}.body`, values: { hop } },
    where: { key: `${prefix}.where`, values: { file: stored.file, line: String(stored.line) } },
    todo: { key: `${prefix}.todo`, values: {} },
  });
  switch (failure.kind.kind) {
    case "hostKeyChanged":
      return texts("session.hostKeyChanged", failure.kind.stored);
    case "hostKeyRevoked":
      return texts("session.hostKeyRevoked", failure.kind.stored);
    case "hybridHostKeyMissing":
      return texts("session.hybridHostKeyMissing", failure.kind.stored);
    case "hostKeyRejected":
    case "authentication":
    case "unreachable":
    case "timeout":
    case "proxy":
    case "sessionRefused":
    case "cancelled":
    case "beforeConnect":
    case "profileProgram":
    case "savedContainer":
    case "notForwarded":
    case "unknownEncoding":
    case "secretsStopped":
    case "noTerminal":
    case "programDidNotStart":
    case "hop":
    case "route":
    case "connect":
    case "secrets":
    case "coreClosing":
    case "updateInstalling":
    case "other":
      return null;
    default: {
      const unknown: never = failure.kind;
      return unknown;
    }
  }
}

/** The state in a word or two, for a tab beside its name; `null` while connected. */
export function shortState(state: SessionStateItem): { readonly key: string } | null {
  switch (state.state) {
    case "connecting":
      return { key: "session.short.connecting" };
    case "connected":
    case "closed":
      return null;
    case "disconnected":
      return { key: state.reason.kind === "lost" ? "session.short.lost" : "session.short.ended" };
    case "failed":
      return { key: "session.short.failed" };
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** Whether the person can connect the session again from its tab (TERM-6): only once it has
 *  stopped, disconnected or failed. Nothing reconnects on its own. */
export function canReconnect(state: SessionStateItem | undefined): boolean {
  if (state === undefined) return false;
  switch (state.state) {
    case "disconnected":
    case "failed":
      return true;
    case "connecting":
    case "connected":
    case "closed":
      return false;
    default: {
      const never: never = state;
      return never;
    }
  }
}

/** The dot a session shows on its icon (SpelaionDB's ADR-106): green while it is connected,
 *  amber while it connects (or its tab is still opening it), and none otherwise: a session that
 *  ended, failed or closed shows nothing, its state said in words beside it. */
export type SessionDot = "connected" | "connecting" | null;

export function sessionDot(state: SessionStateItem | undefined, opening: boolean): SessionDot {
  if (state === undefined) return opening ? "connecting" : null;
  switch (state.state) {
    case "connected":
      return "connected";
    case "connecting":
      return "connecting";
    case "disconnected":
    case "failed":
    case "closed":
      return null;
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** The connections with a connected session (`keyText` of each), as the core says them: each
 *  session's state and the connection it was opened on, as the core listed or announced them,
 *  in any window. A connection with none has no dot in the tree. */
export function connectedKeys(
  states: ReadonlyMap<number, SessionStateItem>,
  connections: ReadonlyMap<number, ConnectionKey | null>,
): ReadonlySet<string> {
  const keys = new Set<string>();
  for (const [session, state] of states) {
    const key = connections.get(session);
    if (key && sessionDot(state, false) === "connected") keys.add(keyText(key));
  }
  return keys;
}

/** How many sessions are open (connected) now, whatever they were opened on. */
export function openSessionCount(states: ReadonlyMap<number, SessionStateItem>): number {
  let count = 0;
  for (const state of states.values()) if (sessionDot(state, false) === "connected") count += 1;
  return count;
}

/** Whether the state is a problem to show as one (red), beside its text. */
export function isTrouble(state: SessionStateItem): boolean {
  return state.state === "failed" || (state.state === "disconnected" && state.reason.kind === "lost");
}

/** Why a shell started in the home directory instead of its start directory (SSH-120). */
function startDirectoryText(directory: string, problem: StartDirectoryProblemItem): StateText & { readonly warning: boolean } {
  switch (problem.kind) {
    case "missing":
      return { key: "session.startDirectoryMissing", values: { directory, detail: problem.detail }, warning: false };
    case "shellNotPosix":
      return { key: "session.startDirectoryShellNotPosix", values: { directory }, warning: false };
    case "noAnswer":
      return { key: "session.startDirectoryNoAnswer", values: { directory }, warning: false };
    case "unwritable":
      return { key: "session.startDirectoryUnwritable", values: { directory }, warning: false };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** The text of what a session's options did (SSH-71), and whether it warns rather than informs:
 *  a forwarded agent is a warning while the session lasts. */
export function noticeText(notice: SessionNoticeItem): StateText & { readonly warning: boolean } {
  switch (notice.notice) {
    case "agentForwarded":
      return { key: "session.agentForwarded", values: {}, warning: true };
    case "agentForwardingRefused":
      return { key: "session.agentForwardingRefused", values: {}, warning: false };
    case "envRefused":
      return { key: "session.envRefused", values: { names: notice.names.join(", ") }, warning: false };
    case "x11Forwarded":
      return { key: "session.x11Forwarded", values: { display: notice.display }, warning: true };
    case "x11Refused":
      return { key: "session.x11Refused", values: {}, warning: false };
    case "x11Unavailable":
      return { key: "session.x11Unavailable", values: { why: notice.why }, warning: false };
    case "startDirectoryNotUsed":
      return startDirectoryText(notice.directory, notice.problem);
    default: {
      const unknown: never = notice;
      return unknown;
    }
  }
}
