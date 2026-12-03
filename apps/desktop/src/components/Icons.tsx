// The app's one icon set, Lucide (`lucide-react`, ISC), behind one component
// (docs/ui-guidelines.md, "Icons"): named by what an icon means here, never imported from
// `lucide-react` in a component. Its size comes from the `--icon-*` tokens through a class, never
// from a number written here; it is drawn in `currentColor` and hidden from assistive technology
// (the control around it carries the name). Only the icons listed here reach the bundle.
import {
  ArrowDown,
  ArrowDownUp,
  ArrowUp,
  ChevronDown,
  ChevronRight,
  CircleAlert,
  CircleCheck,
  CircleMinus,
  CircleX,
  Download,
  Ellipsis,
  File,
  FileWarning,
  Folder,
  FolderGit2,
  FolderOpen,
  Import,
  Info,
  Link,
  type LucideIcon,
  PanelLeftClose,
  Pause,
  Play,
  Plus,
  RotateCw,
  Route,
  Search,
  Server,
  Settings,
  ShieldAlert,
  SquareTerminal,
  Trash2,
  TriangleAlert,
  Upload,
  X,
} from "lucide-react";

const ICONS = {
  add: Plus,
  download: Download,
  broken: FileWarning,
  chevronClosed: ChevronRight,
  chevronOpen: ChevronDown,
  close: X,
  connection: Server,
  connections: Server,
  error: CircleAlert,
  file: File,
  folder: Folder,
  folderOpen: FolderOpen,
  import: Import,
  hideSidePanel: PanelLeftClose,
  info: Info,
  keyRefused: ShieldAlert,
  link: Link,
  more: Ellipsis,
  moveDown: ArrowDown,
  moveUp: ArrowUp,
  notTried: CircleMinus,
  pause: Pause,
  play: Play,
  profiles: Route,
  reached: CircleCheck,
  remove: Trash2,
  retry: RotateCw,
  failed: CircleX,
  search: Search,
  session: SquareTerminal,
  settings: Settings,
  teamFolder: FolderGit2,
  transfers: ArrowDownUp,
  unencrypted: TriangleAlert,
  upload: Upload,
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
