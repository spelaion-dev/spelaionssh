// The servers at hand, as far as no window is needed (src/atHand.ts, SSH-137): which keys still
// name a server, what the Servers menu holds, and what opening one from it asks first.
import assert from "node:assert/strict";
import { test } from "node:test";
import { atHandOf, isEmpty, isPinned, menuItemsOf, NOTHING_AT_HAND, openingOf, serversMenu, teamOfServer } from "../src/atHand.ts";
import { buildTree } from "../src/tree.ts";
import { typeNameIn } from "./texts.mjs";

const TEAM = "/teams/ops";
const server = (id, folder = null, name = id.split("/").pop()) => ({
  key: { folder, id },
  listing: { kind: "server", name, description: null, tags: [], protocol: "ssh", host: `${name}.example`, user: null, environment: null },
});
const team = (changes) => ({ root: TEAM, name: "ops", trust: changes === null ? { kind: "untrusted" } : { kind: "trusted", changes }, readOnly: false });

const web = server("web-1");
const db = server("prod/db-1");
const teamDb = server("db-9", TEAM, "Team & DB");
const broken = { key: { folder: null, id: "lab/broken" }, listing: { kind: "broken", problem: "p" } };
const connections = [web, db, teamDb, broken];
const listing = (changes) => ({ connections, folders: [], teams: [team(changes)] });

test("a pinned or recent key whose file is gone or does not load is left out", () => {
  const atHand = atHandOf(
    {
      pinned: [teamDb.key, { folder: null, id: "gone" }, broken.key],
      recent: [web.key, { folder: TEAM, id: "web-1" }],
    },
    connections,
  );
  assert.deepEqual(atHand.pinned, [teamDb]);
  assert.deepEqual(atHand.recent, [web]);
  assert.equal(isPinned(atHand, teamDb.key), true);
  assert.equal(isPinned(atHand, web.key), false);
  assert.equal(isEmpty(atHand), false);
  assert.equal(isEmpty(NOTHING_AT_HAND), true);
});

test("a team folder's server with changes to review shows the review first; any other opens as from the tree", () => {
  const teams = buildTree(listing(2), "en", typeNameIn("en")).teams;
  assert.equal(teamOfServer(teamDb, teams)?.item.root, TEAM);
  assert.equal(teamOfServer(web, teams), null);
  const opening = openingOf(teamDb, teams, 2);
  assert.equal(opening.kind, "review");
  assert.equal(opening.team.item.root, TEAM);
  assert.deepEqual(openingOf(web, teams, null), { kind: "open" });
  // As it is, or not trusted at all: it opens, and the core says why it does not connect.
  assert.deepEqual(openingOf(teamDb, teams, 0), { kind: "open" });
  assert.deepEqual(openingOf(teamDb, teams, null), { kind: "open" });
});

test("what the core says now decides, not the window's copy of the tree (SSH-242)", () => {
  // Accepted a moment ago: the tree still counts two changes, the core none.
  const stale = buildTree(listing(2), "en", typeNameIn("en")).teams;
  assert.deepEqual(openingOf(teamDb, stale, 0), { kind: "open" });
  // Changed a moment ago: the tree has none yet, the core one.
  const behind = buildTree(listing(0), "en", typeNameIn("en")).teams;
  assert.equal(openingOf(teamDb, behind, 1).kind, "review");
});

test("the Servers menu holds the pinned, the recent and then the whole tree, each group apart", () => {
  const tree = buildTree(listing(0), "en", typeNameIn("en"));
  const atHand = atHandOf({ pinned: [teamDb.key], recent: [web.key] }, connections);
  const menu = serversMenu(atHand, tree, "No servers");
  const shape = (nodes) =>
    nodes.map((node) => {
      switch (node.kind) {
        case "server":
          return node.label;
        case "folder":
          return { [node.label]: shape(node.children) };
        case "separator":
          return "---";
        case "empty":
          return `(${node.label})`;
        default:
          throw new Error(node.kind);
      }
    });
  assert.deepEqual(shape(menu), [
    "Team & DB",
    "---",
    "web-1",
    "---",
    { prod: ["db-1"] },
    "web-1",
    { ops: ["Team & DB"] },
  ]);
  // Opening an entry is opening that server.
  assert.equal(menu[0].connection, teamDb);
});

test("an empty group is left out, and a menu with nothing says so", () => {
  const tree = buildTree({ connections: [], folders: [], teams: [] }, "en", typeNameIn("en"));
  assert.deepEqual(serversMenu(NOTHING_AT_HAND, tree, "No servers"), [{ kind: "empty", label: "No servers" }]);
  assert.deepEqual(serversMenu(NOTHING_AT_HAND, null, "No servers"), [{ kind: "empty", label: "No servers" }]);
  const onlyTree = serversMenu(NOTHING_AT_HAND, buildTree({ connections: [web], folders: [] }, "en", typeNameIn("en")), "No servers");
  assert.deepEqual(onlyTree.map((node) => node.kind), ["server"]);
  // A team folder with no server says so inside its submenu.
  const emptyTeam = serversMenu(NOTHING_AT_HAND, buildTree({ connections: [], folders: [], teams: [team(0)] }, "en", typeNameIn("en")), "No servers");
  assert.deepEqual(emptyTeam, [{ kind: "folder", id: `folder:${TEAM}\u0000`, label: "ops", children: [{ kind: "empty", label: "No servers" }] }]);
});

// The menu's items change while it is open (a file changed on disk): the focus is on an item, and a
// submenu open beside one, by its id (SSH-376).
test("an item of the Servers menu keeps its id whatever comes before it, and no two share one", () => {
  const ids = (pinned, recent, servers) =>
    menuItemsOf(serversMenu(atHandOf({ pinned, recent }, servers), buildTree({ connections: servers, folders: [], teams: [team(0)] }, "en", typeNameIn("en")), "No servers"), () => undefined);
  const before = ids([], [web.key], [web, db, teamDb]);
  const after = ids([teamDb.key], [web.key], [server("aaa"), server("another/one"), web, db, teamDb]);
  for (const items of [before, after]) assert.equal(new Set(items.map((item) => item.id)).size, items.length);
  // The recent one, the folder, the same server in the tree and the team folder.
  assert.deepEqual(before.map((item) => item.label), ["web-1", "prod", "web-1", "ops"]);
  const labelOf = new Map(after.map((item) => [item.id, item.label]));
  assert.deepEqual(before.map((item) => labelOf.get(item.id)), ["web-1", "prod", "web-1", "ops"]);
  assert.equal(after.findIndex((item) => item.id === before[0].id), 1);
});

test("the page's menu has a folder as a submenu and each line on the item after it", () => {
  const tree = buildTree(listing(0), "en", typeNameIn("en"));
  const atHand = atHandOf({ pinned: [teamDb.key], recent: [web.key] }, connections);
  const opened = [];
  const items = menuItemsOf(serversMenu(atHand, tree, "No servers"), (connection) => opened.push(connection));
  const shape = (list) => list.map((item) => `${item.separatorBefore ? "--- " : ""}${item.label}${item.items ? ` [${shape(item.items).join(", ")}]` : ""}`);
  assert.deepEqual(shape(items), ["Team & DB", "--- web-1", "--- prod [db-1]", "web-1", "ops [Team & DB]"]);
  // Picking a server opens it; a submenu's server too.
  items[0].onSelect();
  items[4].items[0].onSelect();
  assert.deepEqual(opened, [teamDb, teamDb]);
  // A menu with nothing says so, and nothing can be picked.
  assert.deepEqual(
    menuItemsOf([{ kind: "empty", label: "No servers" }], () => undefined).map(({ label, disabled }) => ({ label, disabled })),
    [{ label: "No servers", disabled: true }],
  );
});
