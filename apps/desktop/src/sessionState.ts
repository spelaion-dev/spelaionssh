// A session's state as text (TERM-5, docs/ui-guidelines.md: state is written as text, never
// shown by color alone). The state is the core's, read as its generated type.
import type { SessionStateItem } from "./bindings";

/** The translation key and values of a state's text, in the `shell` namespace. */
export function stateText(state: SessionStateItem): { readonly key: string; readonly values: Readonly<Record<string, string>> } {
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
        default: {
          const unknown: never = reason;
          return unknown;
        }
      }
    }
    case "failed":
      return { key: "session.failed", values: { detail: state.failure.message } };
    case "closed":
      return { key: "session.closed", values: {} };
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** Whether the state is a problem to show as one (red), beside its text. */
export function isTrouble(state: SessionStateItem): boolean {
  return state.state === "failed" || (state.state === "disconnected" && state.reason.kind === "lost");
}
