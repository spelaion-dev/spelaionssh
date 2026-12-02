// The connection tree's logic that needs no window (SSH-35, CONN-2, CONN-4): the folders the
// servers' ids name, the filter and its terms, the rows on screen and where the keys move.
// Filtering a tree of 2,000 servers must answer within one frame (PERF-7): each server's text is
// lowercased once, when the tree is built, and a filter only compares strings.
import type { ConnectionTree_Serialize, FolderItem } from "./bindings";
import { type Connection, type ConnectionKey, displayName, keyText, sameKey } from "./connections.ts";

export type Folder = {
  /** Its directory under `servers/`, with `/` between folders. */
  readonly path: string;
  readonly name: string;
  readonly description: string | null;
  /** Its `_folder.toml` does not load. */
  readonly problem: string | null;
  readonly folders: readonly Folder[];
  readonly servers: readonly Connection[];
};

export type Tree = {
  /** `servers/` itself: the top level. */
  readonly root: Folder;
  /** Each server's text to search, by `keyText`. */
  readonly index: ReadonlyMap<string, SearchText>;
  /** Every folder by path, the root as `""`. */
  readonly folders: ReadonlyMap<string, Folder>;
};

type SearchText = {
  readonly name: string;
  readonly host: string;
  readonly user: string;
  readonly tags: readonly string[];
  readonly description: string;
  readonly env: readonly string[];
  readonly folder: string;
};

/** The folder of a server: its id up to the last `/`, `""` at the top. */
export function folderOf(id: string): string {
  const slash = id.lastIndexOf("/");
  return slash < 0 ? "" : id.slice(0, slash);
}

function lastPart(path: string): string {
  return path.slice(path.lastIndexOf("/") + 1);
}

/** The tree of what the configuration listed: every directory a server's id names, and every
 *  named folder, sorted by name as `locale` sorts; servers after the folders. */
export function buildTree(listing: ConnectionTree_Serialize, locale: string): Tree {
  const collator = new Intl.Collator(locale, { sensitivity: "base", numeric: true });
  const named = new Map<string, FolderItem>(listing.folders.map((folder) => [folder.path, folder]));
  const paths = new Set<string>([""]);
  const addWithParents = (path: string) => {
    for (let at = path; at !== "" && !paths.has(at); at = folderOf(at)) paths.add(at);
  };
  for (const folder of listing.folders) addWithParents(folder.path);
  for (const connection of listing.connections) addWithParents(folderOf(connection.key.id));

  const children = new Map<string, string[]>();
  const servers = new Map<string, Connection[]>();
  for (const path of paths) {
    if (path === "") continue;
    const parent = folderOf(path);
    children.set(parent, [...(children.get(parent) ?? []), path]);
  }
  for (const connection of listing.connections) {
    const folder = folderOf(connection.key.id);
    servers.set(folder, [...(servers.get(folder) ?? []), connection]);
  }

  const folders = new Map<string, Folder>();
  const make = (path: string): Folder => {
    const item = named.get(path);
    const name = item?.name ?? lastPart(path);
    const subfolders = (children.get(path) ?? []).map(make);
    subfolders.sort((a, b) => collator.compare(a.name, b.name) || collator.compare(a.path, b.path));
    const own = [...(servers.get(path) ?? [])];
    own.sort((a, b) => collator.compare(displayName(a), displayName(b)) || collator.compare(a.key.id, b.key.id));
    const folder: Folder = {
      path,
      name,
      description: item?.description ?? null,
      problem: item?.problem ?? null,
      folders: subfolders,
      servers: own,
    };
    folders.set(path, folder);
    return folder;
  };
  const root = make("");

  const index = new Map<string, SearchText>();
  const folderText = (path: string): string => {
    const names: string[] = [];
    for (let at = path; at !== ""; at = folderOf(at)) names.push(at, folders.get(at)?.name ?? "");
    return names.join("\n").toLowerCase();
  };
  for (const connection of listing.connections) {
    const listingOf = connection.listing;
    const folder = folderText(folderOf(connection.key.id));
    if (listingOf.kind === "broken") {
      index.set(keyText(connection.key), {
        name: connection.key.id.toLowerCase(),
        host: "",
        user: "",
        tags: [],
        description: "",
        env: [],
        folder,
      });
      continue;
    }
    const environment = listingOf.environment;
    const env =
      environment === null
        ? []
        : environment.kind === "type"
          ? [environment.id.toLowerCase(), environment.name.toLowerCase()]
          : [environment.label.toLowerCase()];
    index.set(keyText(connection.key), {
      name: listingOf.name.toLowerCase(),
      host: listingOf.host.toLowerCase(),
      user: (listingOf.user ?? "").toLowerCase(),
      tags: listingOf.tags.map((tag) => tag.toLowerCase()),
      description: (listingOf.description ?? "").toLowerCase(),
      env,
      folder,
    });
  }
  return { root, index, folders };
}

/** One term of a filter: text anywhere (name, host, folder, tags, description), or in one
 *  field. */
export type Term = { readonly field: "any" | "tag" | "env" | "user" | "host" | "name" | "folder"; readonly text: string };

const FIELDS = new Set(["tag", "env", "user", "host", "name", "folder"]);

/** A filter's terms, split at spaces; `tag:web` searches one field. Every term must match. */
export function parseFilter(filter: string): Term[] {
  return filter
    .toLowerCase()
    .split(/\s+/)
    .filter((part) => part !== "")
    .flatMap((part): Term[] => {
      const colon = part.indexOf(":");
      const field = colon > 0 ? part.slice(0, colon) : "";
      if (FIELDS.has(field)) {
        const text = part.slice(colon + 1);
        return text === "" ? [] : [{ field: field as Term["field"], text }];
      }
      return [{ field: "any", text: part }];
    });
}

function matchesTerm(search: SearchText, term: Term): boolean {
  const text = term.text;
  switch (term.field) {
    case "any":
      return (
        search.name.includes(text) ||
        search.host.includes(text) ||
        search.folder.includes(text) ||
        search.description.includes(text) ||
        search.tags.some((tag) => tag.includes(text))
      );
    case "tag":
      return search.tags.some((tag) => tag.includes(text));
    case "env":
      return search.env.some((env) => env.includes(text));
    case "user":
      return search.user.includes(text);
    case "host":
      return search.host.includes(text);
    case "name":
      return search.name.includes(text);
    case "folder":
      return search.folder.includes(text);
    default: {
      const unknown: never = term.field;
      return unknown;
    }
  }
}

/** Whether a server matches every term. */
export function matches(tree: Tree, connection: Connection, terms: readonly Term[]): boolean {
  const search = tree.index.get(keyText(connection.key));
  return search !== undefined && terms.every((term) => matchesTerm(search, term));
}

/** A row on screen. */
export type Row =
  | { readonly kind: "folder"; readonly folder: Folder; readonly depth: number; readonly expanded: boolean }
  | { readonly kind: "server"; readonly connection: Connection; readonly depth: number };

/** What is selected: a folder by path, or a server by key. */
export type Selection =
  | { readonly kind: "folder"; readonly path: string }
  | { readonly kind: "server"; readonly key: ConnectionKey };

/** The rows on screen. Without a filter, a folder's content shows when it is expanded; with
 *  one, only the servers that match show, inside every folder above them, open. */
export function visibleRows(tree: Tree, expanded: ReadonlySet<string>, terms: readonly Term[]): Row[] {
  const rows: Row[] = [];
  const filtering = terms.length > 0;
  const walk = (folder: Folder, depth: number): boolean => {
    let any = false;
    for (const child of folder.folders) {
      const at = rows.length;
      const open = filtering || expanded.has(child.path);
      rows.push({ kind: "folder", folder: child, depth, expanded: open });
      const shown = open ? walk(child, depth + 1) : !filtering;
      if (filtering && !shown) rows.length = at;
      any ||= shown || !filtering;
    }
    for (const connection of folder.servers) {
      if (filtering && !matches(tree, connection, terms)) continue;
      rows.push({ kind: "server", connection, depth });
      any = true;
    }
    return any;
  };
  walk(tree.root, 0);
  return rows;
}

/** How many servers the filter shows. */
export function serverCount(rows: readonly Row[]): number {
  return rows.reduce((count, row) => (row.kind === "server" ? count + 1 : count), 0);
}

export function isSelected(row: Row, selection: Selection | null): boolean {
  if (selection === null) return false;
  if (row.kind === "folder") return selection.kind === "folder" && selection.path === row.folder.path;
  return selection.kind === "server" && sameKey(selection.key, row.connection.key);
}

export function selectionOf(row: Row): Selection {
  return row.kind === "folder" ? { kind: "folder", path: row.folder.path } : { kind: "server", key: row.connection.key };
}

/** The row of the folder a row is in, or `-1` at the top. */
export function parentIndex(rows: readonly Row[], index: number): number {
  const depth = rows[index]?.depth ?? 0;
  for (let at = index - 1; at >= 0; at -= 1) {
    const row = rows[at];
    if (row && row.kind === "folder" && row.depth < depth) return at;
  }
  return -1;
}

/** The folders above a server, outermost first: what must be open to show it. */
export function foldersAbove(id: string): string[] {
  const above: string[] = [];
  for (let at = folderOf(id); at !== ""; at = folderOf(at)) above.unshift(at);
  return above;
}

/** Every folder a server can be moved to: the top (`""`) and each folder, by path. */
export function moveTargets(tree: Tree): string[] {
  return [...tree.folders.keys()].sort();
}
