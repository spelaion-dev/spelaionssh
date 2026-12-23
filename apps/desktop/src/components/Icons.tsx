// The app's one icon set, Lucide (`lucide-react`, ISC), behind one component
// (docs/ui-guidelines.md, "Icons"): named by what an icon means here, never imported from
// `lucide-react` in a component. Its size comes from the `--icon-*` tokens through a class, never
// from a number written here; it is drawn in `currentColor` and hidden from assistive technology
// (the control around it carries the name). Only the icons listed here reach the bundle.
import {
  ArrowDown,
  ArrowDownUp,
  AppWindow,
  ArrowUp,
  Bell,
  Check,
  ChevronDown,
  ChevronRight,
  CircleAlert,
  CircleCheck,
  CircleMinus,
  CircleX,
  Copy,
  Container,
  Download,
  Ellipsis,
  Eye,
  EyeOff,
  File,
  FileDiff,
  FileWarning,
  Folder,
  FolderGit2,
  FolderOpen,
  History,
  Import,
  Info,
  LayoutGrid,
  Link,
  Minus,
  type LucideIcon,
  PanelLeftClose,
  Pause,
  Pin,
  Play,
  Plug,
  RadioTower,
  Boxes,
  Plus,
  RotateCw,
  Route,
  Router,
  Search,
  Server,
  Settings,
  ShieldAlert,
  Square,
  SquareTerminal,
  Trash2,
  Lock,
  LockOpen,
  TriangleAlert,
  Upload,
  X,
  createLucideIcon,
} from "lucide-react";

/** A closed padlock with an exclamation mark in its body, which Lucide lacks: its `Lock`,
 *  on the same 24px grid and with the same stroke, plus the mark (docs/ui-guidelines.md,
 *  "Icons"). It tells the amber padlock from the green one without colour. */
const LockAlert = createLucideIcon("lock-alert", [
  ["rect", { width: "18", height: "11", x: "3", y: "11", rx: "2", ry: "2", key: "body" }],
  ["path", { d: "M7 11V7a5 5 0 0 1 10 0v4", key: "shackle" }],
  ["path", { d: "M12 14v2.5", key: "mark" }],
  ["path", { d: "M12 19h.01", key: "dot" }],
]);

const ICONS = {
  add: Plus,
  check: Check,
  agents: Plug,
  // A connection added from an agent's proposal (ADR-035 §8): the agents' own icon.
  fromAgent: Plug,
  download: Download,
  broken: FileWarning,
  chevronClosed: ChevronRight,
  chevronOpen: ChevronDown,
  close: X,
  compare: FileDiff,
  connection: Server,
  connections: Server,
  containers: Container,
  inputGroup: RadioTower,
  openMany: LayoutGrid,
  pods: Boxes,
  error: CircleAlert,
  file: File,
  folder: Folder,
  // The files panel following the terminal's directory, where its bar has no room for the text.
  follow: Link,
  // What a review of agents' proposed connections flags (ADR-035 §6).
  flagged: TriangleAlert,
  // A passphrase's eye: shows what is typed, or hides it again (SSH-265).
  hide: EyeOff,
  folderOpen: FolderOpen,
  import: Import,
  hideSidePanel: PanelLeftClose,
  info: Info,
  warning: TriangleAlert,
  keyRefused: ShieldAlert,
  link: Link,
  locked: Lock,
  lockedWarning: LockAlert,
  more: Ellipsis,
  moveDown: ArrowDown,
  moveUp: ArrowUp,
  notTried: CircleMinus,
  pause: Pause,
  pin: Pin,
  play: Play,
  profiles: Route,
  forwards: Router,
  reached: CircleCheck,
  recent: History,
  refresh: RotateCw,
  remove: Trash2,
  retry: RotateCw,
  failed: CircleX,
  search: Search,
  session: SquareTerminal,
  settings: Settings,
  show: Eye,
  teamFolder: FolderGit2,
  // Told when a session finishes, and what was told (SSH-307).
  tell: Bell,
  tool: AppWindow,
  transfers: ArrowDownUp,
  unencrypted: TriangleAlert,
  unlocked: LockOpen,
  upload: Upload,
  // The window's own buttons, in the title bar (SSH-235).
  windowMinimize: Minus,
  windowMaximize: Square,
  windowRestore: Copy,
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
