// The team folders' logic that needs no window (src/teams.ts and the groups of src/tree.ts,
// SSH-84): what a group says of its trust, how a review reads, and where a team folder's
// connections go in the tree.
import assert from "node:assert/strict";
import { test } from "node:test";
import { fieldName, itemState, teamNeed } from "../src/teams.ts";
import { buildTree, folderKey, isSelected, keysToReveal, moveTargets, parseFilter, selectionOf, visibleRows } from "../src/tree.ts";

const TEAM = "C:\repos\infra";
const server = (folder, id, host = "h") => ({
  key: { folder, id },
  listing: { kind: "server", name: id.split("/").pop(), description: null, tags: [], protocol: "ssh", host, user: null, environment: null },
});
const listing = (trust) => ({
  connections: [server(null, "web"), server(null, "prod/db"), server(TEAM, "web"), server(TEAM, "prod/db", "db.team")],
  folders: [{ team: TEAM, path: "prod", name: "Team production", description: null, problem: null }],
  teams: [{ root: TEAM, name: "infra", trust }],
  teamsProblem: null,
});

test("a group asks to trust, to review, or nothing", () => {
  assert.deepEqual(teamNeed({ root: TEAM, name: "infra", trust: { kind: "untrusted" } }), { kind: "trust" });
  assert.deepEqual(teamNeed({ root: TEAM, name: "infra", trust: { kind: "trusted", changes: 0 } }), { kind: "none" });
  assert.deepEqual(teamNeed({ root: TEAM, name: "infra", trust: { kind: "trusted", changes: 3 } }), { kind: "review", changes: 3 });
});

test("a review's item is new, removed or changed, and its fields lose their file", () => {
  const item = (changes) => ({ item: { kind: "server", id: "web" }, file: "servers/web.toml", changes });
  const host = { field: "servers/web.toml: host", before: '"a"', after: '"b"' };
  assert.equal(itemState(item([host])), "changed");
  assert.equal(itemState(item([{ ...host, before: null }])), "new");
  assert.equal(itemState(item([{ ...host, after: null }])), "gone");
  assert.equal(fieldName(item([host]), host), "host");
  assert.equal(fieldName(item([]), { field: "servers/web.toml", before: "trusted", after: null }), "");
});

test("a team folder is a group after the personal connections, with the same ids told apart", () => {
  const tree = buildTree(listing({ kind: "untrusted" }), "en");
  // Closed, the group shows alone after the personal rows.
  const closed = visibleRows(tree, new Set(), []);
  assert.deepEqual(
    closed.map((row) => row.kind),
    ["folder", "server", "team"],
  );
  const open = visibleRows(tree, new Set([folderKey(TEAM, ""), folderKey(TEAM, "prod")]), []);
  const team = open.slice(2);
  assert.deepEqual(
    team.map((row) => [row.kind, row.depth]),
    [["team", 0], ["folder", 1], ["server", 2], ["server", 1]],
  );
  assert.equal(team[1].folder.name, "Team production");
  // The personal `prod` folder, closed, does not open the team's.
  assert.equal(open[0].expanded, false);
  // Two servers called `web`: each selected on its own.
  const personalWeb = open.find((row) => row.kind === "server" && row.connection.key.folder === null);
  const teamWeb = team[3];
  assert.equal(isSelected(teamWeb, selectionOf(personalWeb)), false);
  assert.equal(isSelected(teamWeb, selectionOf(teamWeb)), true);
  // A group and the personal top are different selections.
  assert.equal(isSelected(team[0], { kind: "folder", team: null, path: "" }), false);
  // Nothing moves into a team folder from here.
  assert.deepEqual(moveTargets(tree), ["", "prod"]);
});

test("revealing a team's server opens its group and folders; the filter searches every group", () => {
  assert.deepEqual(keysToReveal({ folder: TEAM, id: "prod/db" }), [folderKey(TEAM, ""), folderKey(TEAM, "prod")]);
  assert.deepEqual(keysToReveal({ folder: null, id: "prod/db" }), ["prod"]);
  const tree = buildTree(listing({ kind: "trusted", changes: 1 }), "en");
  const rows = visibleRows(tree, new Set(), parseFilter("db.team"));
  assert.deepEqual(
    rows.map((row) => row.kind),
    ["team", "folder", "server"],
  );
  // A group with nothing that matches is not shown.
  assert.deepEqual(visibleRows(tree, new Set(), parseFilter("nothing-matches")), []);
});
