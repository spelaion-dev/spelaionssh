// The servers at hand, as far as no window is needed (SSH-137, CONN-9): which of the pinned and
// recent keys still name a server, what the Servers menu holds, and what opening one asks
// first. What is pinned or recent is the core's (`at_hand`); the page shows what it is given.
import type { AtHandItem_Serialize } from "./bindings";
import type { MenuItem } from "./components/Menu";
import { type Connection, type ConnectionKey, displayName, keyText, sameKey } from "./connections.ts";
import { type Folder, folderKey, type Team, type Tree } from "./tree.ts";

/** The pinned servers in the order they were pinned, then the recent ones, the latest first;
 *  each a server that loads. */
export type AtHand = { readonly pinned: readonly Connection[]; readonly recent: readonly Connection[] };

export const NOTHING_AT_HAND: AtHand = { pinned: [], recent: [] };

/** The servers `item` names, from what the configuration listed: a key whose file is gone or
 *  does not load is left out, as it cannot be opened. */
export function atHandOf(item: AtHandItem_Serialize, connections: readonly Connection[]): AtHand {
  const servers = (keys: readonly ConnectionKey[]) =>
    keys.flatMap((key) => connections.filter((connection) => sameKey(connection.key, key) && connection.listing.kind === "server"));
  return { pinned: servers(item.pinned), recent: servers(item.recent) };
}

export function isPinned(atHand: AtHand, key: ConnectionKey): boolean {
  return atHand.pinned.some((connection) => sameKey(connection.key, key));
}

export function isEmpty(atHand: AtHand): boolean {
  return atHand.pinned.length === 0 && atHand.recent.length === 0;
}

/** What opening a server from a place other than its tree row asks first: a team folder's server
 *  with changes to review shows the review, and opens once something was accepted; any other
 *  opens as from the tree, where the core says why one of an untrusted folder does not
 *  connect. Whether there are changes is what the core says when the server is opened, never the
 *  window's copy of the tree, which may be a moment old (SSH-242). */
export type Opening = { readonly kind: "open" } | { readonly kind: "review"; readonly team: Team };

export function openingOf(connection: Connection, teams: readonly Team[], toReview: number | null): Opening {
  const team = teamOfServer(connection, teams);
  return team !== null && toReview !== null && toReview > 0 ? { kind: "review", team } : { kind: "open" };
}

/** The team folder a server is of, `null` for a personal one (or a folder no longer open): the
 *  one whose state the core is asked before it opens. */
export function teamOfServer(connection: Connection, teams: readonly Team[]): Team | null {
  if (connection.key.folder === null) return null;
  return teams.find((candidate) => candidate.item.root === connection.key.folder) ?? null;
}

/** One entry of the Servers menu (the title bar's, SSH-235): a server, a folder of the tree (a
 *  team folder's group too), a line between groups, or a line that says there is nothing. An
 *  entry's `id` names what it is, never its place: the menu is open while the servers change. */
export type MenuNode =
  | { readonly kind: "server"; readonly id: string; readonly label: string; readonly connection: Connection }
  | { readonly kind: "folder"; readonly id: string; readonly label: string; readonly children: readonly MenuNode[] }
  | { readonly kind: "separator" }
  | { readonly kind: "empty"; readonly label: string };

/** A server's entry, in the group of the menu `group`: one can be in two. */
function serverNode(group: "pinned" | "recent" | "tree", connection: Connection): MenuNode {
  return { kind: "server", id: `${group}:${keyText(connection.key)}`, label: displayName(connection), connection };
}

/** A folder's entries: its folders that hold a server that loads, then its servers. A folder
 *  with none is left out, as the menu could open nothing of it. */
function folderNodes(folder: Folder): MenuNode[] {
  return [
    ...folder.folders.flatMap((child): MenuNode[] => {
      const children = folderNodes(child);
      return children.length > 0 ? [{ kind: "folder", id: `folder:${folderKey(child.team, child.path)}`, label: child.name, children }] : [];
    }),
    ...folder.servers
      .filter((connection) => connection.listing.kind === "server")
      .map((connection) => serverNode("tree", connection)),
  ];
}

/** The Servers menu (SSH-137): the pinned servers, the recent ones, then the whole tree as the
 *  side panel has it, the personal servers first and each open team folder as a submenu. Groups
 *  are kept apart by a line; an empty group is left out, and a menu with nothing says so. */
export function serversMenu(atHand: AtHand, tree: Tree | null, emptyLabel: string): MenuNode[] {
  const groups: MenuNode[][] = [
    atHand.pinned.map((connection) => serverNode("pinned", connection)),
    atHand.recent.map((connection) => serverNode("recent", connection)),
  ];
  if (tree) {
    const personal = folderNodes(tree.root);
    // A team folder is always there, as in the side panel: one with nothing to open says so.
    const teams = tree.teams.map((team): MenuNode => {
      const children = folderNodes(team.root);
      return { kind: "folder", id: `folder:${folderKey(team.item.root, "")}`, label: team.item.name, children: children.length > 0 ? children : [{ kind: "empty", label: emptyLabel }] };
    });
    groups.push([...personal, ...teams]);
  }
  const shown = groups.filter((group) => group.length > 0);
  if (shown.length === 0) return [{ kind: "empty", label: emptyLabel }];
  return shown.flatMap((group, at) => (at === 0 ? group : [{ kind: "separator" } as const, ...group]));
}

/** The Servers menu's entries as the page's menu has them: a folder is a submenu, a line
 *  between groups is kept on the item after it, and picking a server is `open`. */
export function menuItemsOf(nodes: readonly MenuNode[], open: (connection: Connection) => void): MenuItem[] {
  const items: MenuItem[] = [];
  let separate = false;
  nodes.forEach((node) => {
    switch (node.kind) {
      case "separator":
        separate = items.length > 0;
        return;
      case "server":
        items.push({ id: node.id, label: node.label, separatorBefore: separate, onSelect: () => open(node.connection) });
        break;
      case "folder":
        items.push({ id: node.id, label: node.label, separatorBefore: separate, items: menuItemsOf(node.children, open) });
        break;
      case "empty":
        items.push({ id: "empty", label: node.label, separatorBefore: separate, disabled: true, onSelect: () => undefined });
        break;
      default: {
        const unknown: never = node;
        return unknown;
      }
    }
    separate = false;
  });
  return items;
}
