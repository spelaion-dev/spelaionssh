// The file explorer's logic that needs no window (SSH-53, FILE-2): the order of a folder's
// entries, hidden files, paths, permissions as text, and which rows of a long folder are drawn.
// The core lists and changes every file; nothing here decides what may be done to one.
import type { EntryItem_Serialize } from "./bindings";

export type Entry = EntryItem_Serialize;

export type SortColumn = "name" | "size" | "modified" | "permissions";
export type Sort = { readonly column: SortColumn; readonly descending: boolean };

/** Folders first, then by the column; names as the reader's language sorts them, numbers by
 *  value, and ties by name. */
export function sorted(entries: readonly Entry[], sort: Sort, locale: string): Entry[] {
  const collator = new Intl.Collator(locale, { sensitivity: "base", numeric: true });
  const sign = sort.descending ? -1 : 1;
  const value = (entry: Entry): number => {
    switch (sort.column) {
      case "size":
        return entry.size ?? -1;
      case "modified":
        return entry.modified ?? -1;
      case "permissions":
        return entry.permissions ?? -1;
      case "name":
        return 0;
      default: {
        const unknown: never = sort.column;
        return unknown;
      }
    }
  };
  return [...entries].sort((a, b) => {
    const folders = Number(b.kind === "folder") - Number(a.kind === "folder");
    if (folders !== 0) return folders;
    const by = sort.column === "name" ? collator.compare(a.name, b.name) : value(a) - value(b);
    return by !== 0 ? sign * by : collator.compare(a.name, b.name);
  });
}

/** Without the hidden ones (a name that starts with `.`), unless they are shown. */
export function visible(entries: readonly Entry[], showHidden: boolean): Entry[] {
  return showHidden ? [...entries] : entries.filter((entry) => !entry.name.startsWith("."));
}

/** `name` in the folder `folder`. */
export function joined(folder: string, name: string): string {
  return folder.endsWith("/") ? `${folder}${name}` : `${folder}/${name}`;
}

/** The folder above `path`; the root is its own. */
export function parent(path: string): string {
  const trimmed = path.length > 1 ? path.replace(/\/+$/, "") : path;
  const at = trimmed.lastIndexOf("/");
  if (at <= 0) return "/";
  return trimmed.slice(0, at);
}

/** Whether `name` can be a file's name: not empty, no `/`, not `.` or `..`. */
export function validName(name: string): boolean {
  return name !== "" && name !== "." && name !== ".." && !name.includes("/") && !name.includes("\0");
}

/** `rwxr-xr-x`, with setuid, setgid and sticky as `ls` writes them. */
export function permissionsText(mode: number | null): string {
  if (mode === null) return "";
  const bit = (mask: number, letter: string) => (mode & mask ? letter : "-");
  const exec = (x: number, special: number, on: string, off: string) =>
    mode & special ? (mode & x ? on : off) : bit(x, "x");
  return [
    bit(0o400, "r"),
    bit(0o200, "w"),
    exec(0o100, 0o4000, "s", "S"),
    bit(0o040, "r"),
    bit(0o020, "w"),
    exec(0o010, 0o2000, "s", "S"),
    bit(0o004, "r"),
    bit(0o002, "w"),
    exec(0o001, 0o1000, "t", "T"),
  ].join("");
}

/** Octal text (`755`, `0644`, `2775`) as permission bits, or `null` when it is not one. */
export function parseMode(text: string): number | null {
  const trimmed = text.trim();
  if (!/^[0-7]{3,4}$/.test(trimmed)) return null;
  return Number.parseInt(trimmed, 8);
}

/** One number format per language and decimals: making one costs far more than using it, and a
 *  long folder shows dozens of sizes on each scroll. */
const numberFormats = new Map<string, Intl.NumberFormat>();
function numberFormat(locale: string, digits: number): Intl.NumberFormat {
  const key = `${locale}/${digits}`;
  let format = numberFormats.get(key);
  if (!format) {
    format = new Intl.NumberFormat(locale, { maximumFractionDigits: digits, minimumFractionDigits: digits });
    numberFormats.set(key, format);
  }
  return format;
}

const dateFormats = new Map<string, Intl.DateTimeFormat>();
/** When an entry was modified (seconds since 1970), short, as the reader's language writes it. */
export function dateText(seconds: number | null, locale: string): string {
  if (seconds === null) return "";
  let format = dateFormats.get(locale);
  if (!format) {
    format = new Intl.DateTimeFormat(locale, { dateStyle: "short", timeStyle: "short" });
    dateFormats.set(locale, format);
  }
  return format.format(new Date(seconds * 1000));
}

/** A size as people read it: bytes below 1 KiB, then KiB, MiB, GiB with one decimal. */
export function sizeText(size: number | null, locale: string): string {
  if (size === null) return "";
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let value = size;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  const digits = unit === 0 ? 0 : 1;
  return `${numberFormat(locale, digits).format(value)} ${units[unit]}`;
}

/** The rows a list of `count` rows of `rowHeight` draws when scrolled to `scrollTop` in a view
 *  `height` tall: the first and one past the last, with `overscan` rows around them. */
export function rowWindow(
  count: number,
  rowHeight: number,
  scrollTop: number,
  height: number,
  overscan = 8,
): { readonly first: number; readonly last: number } {
  if (count === 0 || rowHeight <= 0) return { first: 0, last: 0 };
  const first = Math.max(0, Math.floor(scrollTop / rowHeight) - overscan);
  const last = Math.min(count, Math.ceil((scrollTop + height) / rowHeight) + overscan);
  return { first, last };
}

/** Where the selection goes for a key pressed in the list, or `null` for a key it ignores. */
export function movedSelection(key: string, index: number, count: number, page: number): number | null {
  if (count === 0) return null;
  switch (key) {
    case "ArrowDown":
      return Math.min(index + 1, count - 1);
    case "ArrowUp":
      return Math.max(index - 1, 0);
    case "PageDown":
      return Math.min(index + page, count - 1);
    case "PageUp":
      return Math.max(index - page, 0);
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}
