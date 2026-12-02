// What the side panel shows: a state of the page only, so a discriminated union (AGENTS.md).
// Connections is the only view until the explorer's others arrive.

export type SidePanel = { readonly kind: "connections" } | { readonly kind: "hidden" };

export const CONNECTIONS: SidePanel = { kind: "connections" };
export const HIDDEN: SidePanel = { kind: "hidden" };

/** Ctrl+B: hides the panel, or brings back the connections. */
export function toggled(panel: SidePanel): SidePanel {
  switch (panel.kind) {
    case "connections":
      return HIDDEN;
    case "hidden":
      return CONNECTIONS;
    default: {
      const unknown: never = panel;
      return unknown;
    }
  }
}
