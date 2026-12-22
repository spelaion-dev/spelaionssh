// A host's containers in the window, and this machine's own (SSH-95, SSH-183, CONT-1 to CONT-4,
// CONT-13), the logic that needs no window: what a container's state says, which ones a filter
// keeps, how many times a change asks, and the tab a container's session becomes. The core
// lists them and checks every name.
import type { TFunction } from "i18next";
import type { ContainerActionItem, ContainerEngineItem, ContainerItem, ContainerPlaceItem, ContainerSessionItem, ContainerStateItem } from "./bindings";
import type { ConnectionKey, Tab } from "./connections";
import { environmentName } from "./environment.ts";

/** A container a session was opened in: kept with its tab, so a split or a duplicate opens
 *  the same container again, on its tab's host or on this machine. */
export type ContainerTab = {
  readonly engine: ContainerEngineItem;
  readonly name: string;
  readonly session: ContainerSessionItem;
  readonly on: ContainerPlaceItem;
};

/** Whose containers a panel shows: a host's, beside its tab's session, or this machine's, in
 *  the side panel. */
export type ContainersOf = { readonly kind: "host"; readonly tab: Tab } | { readonly kind: "local" };

/** The key of a tab of this machine's containers: no connection is behind it, and the
 *  configuration's ids can never hold a `:`, so it never names a file. */
export const THIS_MACHINE: ConnectionKey = { folder: null, id: "local:containers" };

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

/** How many times a change to one of `of`'s containers asks first: this machine has no
 *  environment type, so once. */
export function confirmationsOf(of: ContainersOf): 1 | 2 {
  switch (of.kind) {
    case "host":
      return confirmations(of.tab.guardedType !== null);
    case "local":
      return 1;
    default: {
      const unknown: never = of;
      return unknown;
    }
  }
}

/** What a change to one of `of`'s containers says before it is done: what happens to what runs
 *  in it and to whoever uses it and, asked again on a guarded server, the environment type's
 *  name in the interface's language. */
export function askedText(
  t: TFunction<"shell">,
  of: ContainersOf,
  { action, name, step }: { readonly action: ContainerActionItem; readonly name: string; readonly step: 1 | 2 },
): string {
  switch (of.kind) {
    case "host": {
      const { guardedType } = of.tab;
      return step === 2 && guardedType !== null
        ? t("shell:containers.ask.guarded", { name, type: environmentName(t, guardedType) })
        : t(`shell:containers.ask.body.${action}`, { name, host: of.tab.name });
    }
    case "local":
      return t(`shell:containers.local.body.${action}`, { name });
    default: {
      const unknown: never = of;
      return unknown;
    }
  }
}

/** Where a container of `of` runs. */
export function placeOf(of: ContainersOf): ContainerPlaceItem {
  switch (of.kind) {
    case "host":
      return "host";
    case "local":
      return "local";
    default: {
      const unknown: never = of;
      return unknown;
    }
  }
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
    pod: null,
  };
}

/** The tab a session of one of this machine's containers becomes, as tab `id`: no connection,
 *  no environment type, named after the container. */
export function localContainerTab(container: ContainerTab, session: number, id: number): Tab {
  return {
    kind: "connection",
    id,
    key: THIS_MACHINE,
    name: container.name,
    host: "",
    protocol: "ssh",
    user: null,
    guardedType: null,
    environment: null,
    session: { kind: "open", session },
    customName: null,
    remoteTitle: null,
    quick: null,
    container,
    pod: null,
    filesPanel: false,
  };
}

/** The tab of a container's files alone (SSH-97), as tab `id`: no terminal, its explorer
 *  opening the container's files through its host's engine. A split of it opens the
 *  container's shell. */
export function containerFilesTab(host: Tab, container: { readonly engine: ContainerEngineItem; readonly name: string }, id: number): Tab {
  return {
    ...host,
    id,
    name: container.name,
    session: { kind: "noTerminal" },
    customName: null,
    remoteTitle: null,
    quick: null,
    container: { ...container, session: "shell", on: "host" },
    pod: null,
    filesPanel: false,
  };
}
