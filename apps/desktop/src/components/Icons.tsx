// The app's one icon set, Lucide (`lucide-react`, ISC), behind one component
// (docs/ui-guidelines.md, "Icons"): named by what an icon means here, never imported from
// `lucide-react` in a component. Its size comes from the `--icon-*` tokens through a class, never
// from a number written here; it is drawn in `currentColor` and hidden from assistive technology
// (the control around it carries the name). Only the icons listed here reach the bundle.
import {
  CircleAlert,
  Ellipsis,
  FileWarning,
  type LucideIcon,
  PanelLeftClose,
  Plus,
  Server,
  Settings,
  SquareTerminal,
  X,
} from "lucide-react";

const ICONS = {
  add: Plus,
  broken: FileWarning,
  close: X,
  connection: Server,
  connections: Server,
  error: CircleAlert,
  hideSidePanel: PanelLeftClose,
  more: Ellipsis,
  session: SquareTerminal,
  settings: Settings,
} as const satisfies Record<string, LucideIcon>;

export type IconName = keyof typeof ICONS;

/** `md` is 16px (everywhere), `lg` 20px (the activity bar), `xl` 24px (an empty state). */
export type IconSize = "md" | "lg" | "xl";

function sizeClass(size: IconSize): string {
  switch (size) {
    case "md":
      return "icon";
    case "lg":
      return "icon icon-lg";
    case "xl":
      return "icon icon-xl";
    default: {
      const unknown: never = size;
      return unknown;
    }
  }
}

export function Icon({ name, size = "md" }: { name: IconName; size?: IconSize }) {
  const Drawn = ICONS[name];
  return <Drawn className={sizeClass(size)} aria-hidden="true" focusable="false" />;
}
