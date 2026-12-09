// Port forwards' logic that needs no window (SSH-68, FWD-2): what a forward does and its
// state, as text; which can be stopped; how many are working. The core runs every forward and
// decides where it listens (127.0.0.1 only, FWD-3); the page shows its state and asks for
// changes.
import type { ForwardItem, ForwardRunItem, ForwardStateItem, RunningForwardItem } from "./bindings";

export type ForwardRun = ForwardRunItem;

/** A text with its translation key and values. */
export type Text = { readonly key: string; readonly values: Readonly<Record<string, string>> };

function text(key: string, values: Record<string, string> = {}): Text {
  return { key: `forwards.${key}`, values };
}

/** What a forward does: where it listens and where each connection goes. */
export function forwardText(forward: ForwardItem): Text {
  const port = forward.port === 0 ? "" : String(forward.port);
  const to = forward.toHost !== null && forward.toPort !== null ? `${forward.toHost}:${forward.toPort}` : "";
  switch (forward.kind) {
    case "local":
      return port === "" ? text("localAny", { to }) : text("local", { port, to });
    case "remote":
      return port === "" ? text("remoteAny", { to }) : text("remote", { port, to });
    case "dynamic":
      return port === "" ? text("dynamicAny") : text("dynamic", { port });
    default: {
      const unknown: never = forward.kind;
      return unknown;
    }
  }
}

/** What a running forward does: a server's as its files say it, or `kubectl port-forward` to a
 *  pod or a service of a namespace (SSH-103). */
export function runningForwardText(forward: RunningForwardItem): Text {
  switch (forward.via) {
    case "server":
      return forwardText(forward.forward);
    case "kubernetes": {
      const values = { target: `${forward.target.kind}/${forward.target.name}`, to: String(forward.toPort), namespace: forward.namespace };
      return forward.port === 0 ? text("kubernetesAny", values) : text("kubernetes", { ...values, port: String(forward.port) });
    }
    default: {
      const unknown: never = forward;
      return unknown;
    }
  }
}

/** Whose forward it is, by name: its server's, or its cluster's kubeconfig context. */
export function ownerName(run: ForwardRun): string {
  switch (run.owner.kind) {
    case "connection":
      return run.owner.key.id;
    case "cluster":
      return run.owner.context;
    default: {
      const unknown: never = run.owner;
      return unknown;
    }
  }
}

/** Whether a forward listens on the server rather than on this computer. */
function listensOnServer(forward: RunningForwardItem): boolean {
  switch (forward.via) {
    case "server":
      return forward.forward.kind === "remote";
    case "kubernetes":
      return false;
    default: {
      const unknown: never = forward;
      return unknown;
    }
  }
}

/** A forward's state as a sentence, with where it listens once it does. */
export function forwardStateText(run: ForwardRun): Text {
  const state: ForwardStateItem = run.state;
  switch (state.kind) {
    case "opening":
      return text("state.opening");
    case "listening":
      return listensOnServer(run.forward) ? text("state.listeningRemote", { port: String(state.port) }) : text("state.listening", { port: String(state.port) });
    case "failed":
      return text("state.failed", { message: state.message });
    case "stopped":
      return text("state.stopped");
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** Whether a forward is still working, and so can be stopped. */
export function isRunning(run: ForwardRun): boolean {
  return run.state.kind === "opening" || run.state.kind === "listening";
}

/** How many forwards are working: the activity bar's count. */
export function runningCount(list: readonly ForwardRun[]): number {
  return list.filter(isRunning).length;
}
