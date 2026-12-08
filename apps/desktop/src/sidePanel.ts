// What the side panel shows: a state of the page only, so a discriminated union (AGENTS.md).
// The connections, the transfers (SSH-55), the forwards (SSH-68), or this machine's
// containers (SSH-183).

export type SidePanel =
  | { readonly kind: "connections" }
  | { readonly kind: "transfers" }
  | { readonly kind: "forwards" }
  | { readonly kind: "containers" }
  | { readonly kind: "hidden" };

/** A view the activity bar has a button for. */
export type View = "connections" | "transfers" | "forwards" | "containers";

export const CONNECTIONS: SidePanel = { kind: "connections" };
export const TRANSFERS: SidePanel = { kind: "transfers" };
export const FORWARDS: SidePanel = { kind: "forwards" };
export const CONTAINERS: SidePanel = { kind: "containers" };
export const HIDDEN: SidePanel = { kind: "hidden" };

/** Ctrl+B: hides the panel, or brings back the connections. */
export function toggled(panel: SidePanel): SidePanel {
  switch (panel.kind) {
    case "connections":
    case "transfers":
    case "forwards":
    case "containers":
      return HIDDEN;
    case "hidden":
      return CONNECTIONS;
    default: {
      const unknown: never = panel;
      return unknown;
    }
  }
}

/** A view's button pressed: that view, or the panel hidden when it was the one shown. */
export function pressed(panel: SidePanel, view: View): SidePanel {
  if (panel.kind === view) return HIDDEN;
  switch (view) {
    case "connections":
      return CONNECTIONS;
    case "transfers":
      return TRANSFERS;
    case "forwards":
      return FORWARDS;
    case "containers":
      return CONTAINERS;
    default: {
      const unknown: never = view;
      return unknown;
    }
  }
}
