// The connection tree's logic that needs no window (SSH-35, CONN-2, CONN-4): the folders the
// servers' ids name, the filter and its terms, the rows on screen and where the keys move.
// Filtering a tree of 2,000 servers must answer within one frame (PERF-7): each server's text is
// lowercased once, when the tree is built, and a filter only compares strings.
import type {
  ClusterItem_Serialize,
  ClusterKeyItem_Serialize,
  ConnectionTree_Serialize,
  EnvironmentNameItem,
  FiguresShownItem,
  FileProblemItem,
  FolderItem,
  TeamFolderItem,
} from "./bindings";
import { type Connection, type ConnectionKey, displayName, keyText, sameKey } from "./connections.ts";

export type Folder = {
  /** Its team folder's root; `null` for a personal folder. */
  readonly team: string | null;
  /** Its directory under `servers/`, with `/` between folders; `""` for `servers/` itself. */
  readonly path: string;
  readonly name: string;
  readonly description: string | null;
  /** Its `_folder.toml` does not load. */
  readonly problem: FileProblemItem | null;
  readonly folders: readonly Folder[];
  readonly servers: readonly Connection[];
};

export type Tree = {
  /** The personal `servers/` itself: the top level. */
  readonly root: Folder;
  /** Each server's text to search, by `keyText`, of every layer. */
  readonly index: ReadonlyMap<string, SearchText>;
  /** Every personal folder by path, the root as `""`. */
  readonly folders: ReadonlyMap<string, Folder>;
  /** The open team folders, in the order they were opened, each a group below the personal
   *  connections. */
  readonly teams: readonly Team[];
  /** The list of open team folders does not load: why. */
  readonly teamsProblem: FileProblemItem | null;
  /** Where the servers' CPU, memory and disk are on (ADR-041). */
  readonly figures: FiguresShownItem;
  /** The personal cluster entries (SSH-199), after the personal servers. */
  readonly clusters: readonly Cluster[];
};

/** A cluster entry of the tree, as the configuration listed it, with where it stands. */
export type Cluster = ClusterItem_Serialize;
export type ClusterKey = ClusterKeyItem_Serialize;

export function sameClusterKey(a: ClusterKey, b: ClusterKey): boolean {
  return a.id === b.id && (a.folder ?? null) === (b.folder ?? null);
}

/** A cluster entry's name: its own, else its id. */
export function clusterName(cluster: Cluster): string {
  return cluster.listing.kind === "cluster" ? cluster.listing.name : cluster.key.id;
}

/** An open team folder: its `servers/` as a group of the tree, and where its trust stands. */
export type Team = {
  readonly item: TeamFolderItem;
  /** Its `servers/` itself, the group's row. */
  readonly root: Folder;
  /** Every folder by path, the root as `""`. */
  readonly folders: ReadonlyMap<string, Folder>;
  /** Its cluster entries, after its servers. */
  readonly clusters: readonly Cluster[];
};

/** What tells folders apart across layers, for the expanded set: a personal folder's path,
 *  or its team folder's root and its path. A team's group is its root folder (`""`). */
export function folderKey(team: string | null, path: string): string {
  return team === null ? path : `${team}\u0000${path}`;
}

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
 *  named folder, sorted by name as `locale` sorts; servers after the folders. The personal
 *  layer at the top, then each open team folder as a group of its own. */
export function buildTree(
  listing: ConnectionTree_Serialize,
  locale: string,
  typeName: (name: EnvironmentNameItem) => string,
): Tree {
  const collator = new Intl.Collator(locale, { sensitivity: "base", numeric: true });
  const index = new Map<string, SearchText>();
  const teamOf = (folder: FolderItem): string | null => folder.team ?? null;
  const personal = buildLayer(
    null,
    listing.connections.filter((connection) => connection.key.folder === null),
    listing.folders.filter((folder) => teamOf(folder) === null),
    collator,
    index,
    typeName,
  );
  const teams = (listing.teams ?? []).map((item): Team => {
    const layer = buildLayer(
      item.root,
      listing.connections.filter((connection) => connection.key.folder === item.root),
      listing.folders.filter((folder) => teamOf(folder) === item.root),
      collator,
      index,
      typeName,
    );
    return {
      item,
      root: { ...layer.root, name: item.name },
      folders: layer.folders,
      clusters: clustersOf(listing, item.root, collator),
    };
  });
  return {
    root: personal.root,
    index,
    folders: personal.folders,
    teams,
    teamsProblem: listing.teamsProblem ?? null,
    figures: listing.figures,
    clusters: clustersOf(listing, null, collator),
  };
}

/** A layer's cluster entries, sorted by name as `collator` sorts. */
function clustersOf(listing: ConnectionTree_Serialize, team: string | null, collator: Intl.Collator): Cluster[] {
  return (listing.clusters ?? [])
    .filter((cluster) => (cluster.key.folder ?? null) === team)
    .sort((a, b) => collator.compare(clusterName(a), clusterName(b)) || collator.compare(a.key.id, b.key.id));
}

/** Whether a cluster entry matches every term: its name, id and namespace are its text; a term
 *  of another field than its name or type matches none. */
export function clusterMatches(cluster: Cluster, terms: readonly Term[]): boolean {
  const listing = cluster.listing;
  const name = clusterName(cluster).toLowerCase();
  const text = [name, cluster.key.id.toLowerCase(), listing.kind === "cluster" ? listing.namespace.toLowerCase() : ""];
  const env =
    listing.kind === "cluster" && listing.environment !== null
      ? [listing.environment.kind === "type" ? listing.environment.id.toLowerCase() : listing.environment.label.toLowerCase()]
      : [];
  return terms.every((term) => {
    switch (term.field) {
      case "any":
        return text.some((part) => part.includes(term.text));
      case "name":
        return name.includes(term.text);
      case "env":
        return env.some((part) => part.includes(term.text));
      case "tag":
      case "user":
      case "host":
      case "folder":
        return false;
      default: {
        const unknown: never = term.field;
        return unknown;
      }
    }
  });
}

function buildLayer(
  team: string | null,
  connections: readonly Connection[],
  listed: readonly FolderItem[],
  collator: Intl.Collator,
  index: Map<string, SearchText>,
  typeName: (name: EnvironmentNameItem) => string,
): { root: Folder; folders: Map<string, Folder> } {
  const named = new Map<string, FolderItem>(listed.map((folder) => [folder.path, folder]));
  const paths = new Set<string>([""]);
  const addWithParents = (path: string) => {
    for (let at = path; at !== "" && !paths.has(at); at = folderOf(at)) paths.add(at);
  };
  for (const folder of listed) addWithParents(folder.path);
  for (const connection of connections) addWithParents(folderOf(connection.key.id));

  const children = new Map<string, string[]>();
  const servers = new Map<string, Connection[]>();
  for (const path of paths) {
    if (path === "") continue;
    const parent = folderOf(path);
    children.set(parent, [...(children.get(parent) ?? []), path]);
  }
  for (const connection of connections) {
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
      team,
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

  const folderText = (path: string): string => {
    const names: string[] = [];
    for (let at = path; at !== ""; at = folderOf(at)) names.push(at, folders.get(at)?.name ?? "");
    return names.join("\n").toLowerCase();
  };
  for (const connection of connections) {
    const listingOf = connection.listing;
    const folder = folderText(folderOf(connection.key.id));
    if (listingOf.kind === "broken" || listingOf.kind === "unreachable") {
      index.set(keyText(connection.key), {
        name: connection.key.id.toLowerCase(),
        host: listingOf.kind === "unreachable" ? (listingOf.host ?? "").toLowerCase() : "",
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
          ? [environment.id.toLowerCase(), typeName(environment.name).toLowerCase()]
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
  return { root, folders };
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
  | { readonly kind: "team"; readonly team: Team; readonly depth: number; readonly expanded: boolean }
  | { readonly kind: "server"; readonly connection: Connection; readonly depth: number }
  | { readonly kind: "cluster"; readonly cluster: Cluster; readonly depth: number };

/** What is selected: a folder by its layer and path (a team's group is its path `""`), or a
 *  server by key. */
export type Selection =
  | { readonly kind: "folder"; readonly team: string | null; readonly path: string }
  | { readonly kind: "server"; readonly key: ConnectionKey }
  | { readonly kind: "cluster"; readonly key: ClusterKey };

/** The rows on screen. Without a filter, a folder's content shows when it is expanded; with
 *  one, only the servers that match show, inside every folder above them, open. A team folder's
 *  group follows the personal connections, with its own below it. */
export function visibleRows(tree: Tree, expanded: ReadonlySet<string>, terms: readonly Term[]): Row[] {
  const rows: Row[] = [];
  const filtering = terms.length > 0;
  const walk = (folder: Folder, depth: number): boolean => {
    let any = false;
    for (const child of folder.folders) {
      const at = rows.length;
      const open = filtering || expanded.has(folderKey(child.team, child.path));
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
  // A layer's cluster entries follow its servers (SSH-199).
  const clusters = (layer: readonly Cluster[], depth: number): boolean => {
    let any = false;
    for (const cluster of layer) {
      if (filtering && !clusterMatches(cluster, terms)) continue;
      rows.push({ kind: "cluster", cluster, depth });
      any = true;
    }
    return any;
  };
  walk(tree.root, 0);
  clusters(tree.clusters, 0);
  for (const team of tree.teams) {
    const at = rows.length;
    const open = filtering || expanded.has(folderKey(team.item.root, ""));
    rows.push({ kind: "team", team, depth: 0, expanded: open });
    if (!open) continue;
    const servers = walk(team.root, 1);
    const entries = clusters(team.clusters, 1);
    if (filtering && !servers && !entries) rows.length = at;
  }
  return rows;
}

/** How many servers the filter shows. */
export function serverCount(rows: readonly Row[]): number {
  return rows.reduce((count, row) => (row.kind === "server" ? count + 1 : count), 0);
}

/** The folder a folder or group row shows. */
export function rowFolder(row: Row): Folder | null {
  switch (row.kind) {
    case "folder":
      return row.folder;
    case "team":
      return row.team.root;
    case "server":
    case "cluster":
      return null;
    default: {
      const unknown: never = row;
      return unknown;
    }
  }
}

export function isSelected(row: Row, selection: Selection | null): boolean {
  if (selection === null) return false;
  const folder = rowFolder(row);
  if (folder !== null) return selection.kind === "folder" && selection.team === folder.team && selection.path === folder.path;
  if (row.kind === "cluster") return selection.kind === "cluster" && sameClusterKey(selection.key, row.cluster.key);
  return row.kind === "server" && selection.kind === "server" && sameKey(selection.key, row.connection.key);
}

export function selectionOf(row: Row): Selection {
  const folder = rowFolder(row);
  if (folder !== null) return { kind: "folder", team: folder.team, path: folder.path };
  if (row.kind === "cluster") return { kind: "cluster", key: row.cluster.key };
  return row.kind === "server" ? { kind: "server", key: row.connection.key } : { kind: "folder", team: null, path: "" };
}

/** The row of the folder a row is in, or `-1` at the top. */
export function parentIndex(rows: readonly Row[], index: number): number {
  const depth = rows[index]?.depth ?? 0;
  for (let at = index - 1; at >= 0; at -= 1) {
    const row = rows[at];
    if (row && (row.kind === "folder" || row.kind === "team") && row.depth < depth) return at;
  }
  return -1;
}

/** The folders above a server, outermost first: what must be open to show it. */
export function foldersAbove(id: string): string[] {
  const above: string[] = [];
  for (let at = folderOf(id); at !== ""; at = folderOf(at)) above.unshift(at);
  return above;
}

/** What must be expanded to show a server: its team's group, if it has one, and every folder
 *  above it, as `folderKey`s. */
export function keysToReveal(key: ConnectionKey): string[] {
  const above = foldersAbove(key.id).map((path) => folderKey(key.folder, path));
  return key.folder === null ? above : [folderKey(key.folder, ""), ...above];
}

/** Every folder a server can be moved to: the top (`""`) and each folder, by path. */
export function moveTargets(tree: Tree): string[] {
  return [...tree.folders.keys()].sort();
}

/** A folder a server can be moved to, in any layer: its team folder's root (`null`:
 *  personal) and name, and its path (`""` for the top). */
export type MoveTarget = { readonly team: string | null; readonly teamName: string | null; readonly path: string };

/** Every folder a server can be moved to: the personal ones, then those of each team folder
 *  `writable` allows (trusted, not read-only), each by path. */
export function moveTargetsAcross(tree: Tree, writable: (team: TeamFolderItem) => boolean): MoveTarget[] {
  const personal = moveTargets(tree).map((path) => ({ team: null, teamName: null, path }));
  const teams = tree.teams
    .filter((team) => writable(team.item))
    .flatMap((team) =>
      [...team.folders.keys()].sort().map((path) => ({ team: team.item.root, teamName: team.item.name, path })),
    );
  return [...personal, ...teams];
}

/** Where a folder can be moved to: those of `targets` that are not itself or below it. */
export function folderMoveTargets(targets: readonly MoveTarget[], folder: Folder): MoveTarget[] {
  return targets.filter(
    (target) => target.team !== folder.team || (target.path !== folder.path && !target.path.startsWith(`${folder.path}/`)),
  );
}

/** What is expanded once the folder `from` is `to`: it and the folders below it stay as they
 *  were. */
export function expandedAfterMove(
  expanded: ReadonlySet<string>,
  from: { readonly team: string | null; readonly path: string },
  to: { readonly team: string | null; readonly path: string },
): Set<string> {
  const old = folderKey(from.team, from.path);
  const now = folderKey(to.team, to.path);
  return new Set([...expanded].map((key) => (key === old || key.startsWith(`${old}/`) ? now + key.slice(old.length) : key)));
}
