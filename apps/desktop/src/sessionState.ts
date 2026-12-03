// A session's state as text (TERM-5, docs/ui-guidelines.md: state is written as text, never
// shown by color alone). The state is the core's, read as its generated type.
import type { SessionNoticeItem, SessionStateItem, StoredKeyItem } from "./bindings";

/** A translation key and its values, in the `shell` namespace. */
export type StateText = { readonly key: string; readonly values: Readonly<Record<string, string>> };

/** The translation key and values of a state's text, in the `shell` namespace. */
export function stateText(state: SessionStateItem): StateText {
  switch (state.state) {
    case "connecting": {
      const stage = state.stage;
      switch (stage.kind) {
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
      switch (state.failure.kind.kind) {
        case "hostKeyChanged":
          return { key: "session.hostKeyChanged.status", values: {} };
        case "hostKeyRevoked":
          return { key: "session.hostKeyRevoked.status", values: {} };
        // The person said no in a dialog, or closed the session while it connected.
        case "cancelled":
          return { key: "session.cancelled", values: {} };
        case "hostKeyRejected":
        case "authentication":
        case "unreachable":
        case "timeout":
        case "proxy":
        case "sessionRefused":
        case "other":
          return { key: "session.failed", values: { detail: state.failure.message } };
        default: {
          const unknown: never = state.failure.kind;
          return unknown;
        }
      }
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
    case "hostKeyRejected":
    case "authentication":
    case "unreachable":
    case "timeout":
    case "proxy":
    case "sessionRefused":
    case "cancelled":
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

/** Whether the state is a problem to show as one (red), beside its text. */
export function isTrouble(state: SessionStateItem): boolean {
  return state.state === "failed" || (state.state === "disconnected" && state.reason.kind === "lost");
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
    default: {
      const unknown: never = notice;
      return unknown;
    }
  }
}
