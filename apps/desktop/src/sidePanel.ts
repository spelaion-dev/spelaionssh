// What the side panel shows: a state of the page only, so a discriminated union (AGENTS.md).
// The connections, or the transfers (SSH-55).

export type SidePanel =
  | { readonly kind: "connections" }
  | { readonly kind: "transfers" }
  | { readonly kind: "forwards" }
  | { readonly kind: "hidden" };

/** A view the activity bar has a button for. */
export type View = "connections" | "transfers" | "forwards";

export const CONNECTIONS: SidePanel = { kind: "connections" };
export const TRANSFERS: SidePanel = { kind: "transfers" };
export const FORWARDS: SidePanel = { kind: "forwards" };
export const HIDDEN: SidePanel = { kind: "hidden" };

/** Ctrl+B: hides the panel, or brings back the connections. */
export function toggled(panel: SidePanel): SidePanel {
  switch (panel.kind) {
    case "connections":
    case "transfers":
    case "forwards":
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
    default: {
      const unknown: never = view;
      return unknown;
    }
  }
}
