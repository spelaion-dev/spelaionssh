// A host's containers in the window, the logic that needs no window (SSH-95, CONT-1 to CONT-4):
// what a container's state says, which ones a filter keeps, how many times a change asks, and
// the tab a container's session becomes. The core lists them and checks every name.
import type { ContainerEngineItem, ContainerItem, ContainerSessionItem, ContainerStateItem } from "./bindings";
import type { Tab } from "./connections";

/** A container a session was opened in: kept with its tab, so a split or a duplicate opens
 *  the same container again. */
export type ContainerTab = {
  readonly engine: ContainerEngineItem;
  readonly name: string;
  readonly session: ContainerSessionItem;
};

/** A container's state as a key of the interface's texts, and the engine's own word for one
 *  this version does not know. */
export function stateKey(state: ContainerStateItem): { readonly key: string; readonly values: Record<string, string> } {
  switch (state.state) {
    case "created":
    case "running":
    case "paused":
    case "restarting":
    case "removing":
    case "exited":
    case "dead":
      return { key: `containers.state.${state.state}`, values: {} };
    case "other":
      return { key: "containers.state.other", values: { state: state.text } };
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** The containers whose name, image or state a filter's words are all part of (case aside). */
export function filtered(containers: readonly ContainerItem[], filter: string): ContainerItem[] {
  const words = filter.toLowerCase().split(/\s+/).filter((word) => word !== "");
  return containers.filter((container) => {
    const text = `${container.name} ${container.image} ${container.state.state}`.toLowerCase();
    return words.every((word) => text.includes(word));
  });
}

/** How many times a change to a container asks first (ADR-015): once, and twice on a server
 *  whose environment type is guarded. */
export function confirmations(guarded: boolean): 1 | 2 {
  return guarded ? 2 : 1;
}

/** The tab a container's session becomes, as tab `id`: its host's connection, the container's
 *  name, its session already open. */
export function containerTab(host: Tab, container: ContainerTab, session: number, id: number): Tab {
  return {
    ...host,
    id,
    name: container.name,
    session: { kind: "open", session },
    customName: null,
    remoteTitle: null,
    quick: null,
    container,
  };
}
