// The agents page's logic (src/agents.ts, SSH-64).
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  accessAt,
  asksTwice,
  CAPABILITIES,
  capabilitiesOf,
  INSIDE_CAPABILITIES,
  SERVER_SWITCHES,
  clock,
  clusterTarget,
  folderName,
  isGuarded,
  loosened,
  matching,
  serverKey,
  serverTarget,
  turnsOn,
  withCapability,
} from "../src/agents.ts";
import { PROD_NAME, typeNameIn } from "./texts.mjs";

const none = { runCommands: false, readFiles: false, writeFiles: false, interactiveShells: false, approveInApp: false };
const server = (id, guarded, access = none, folder = null, environment = null, containers = none) => ({
  folder,
  id,
  access,
  containers,
  guarded,
  environment,
});

test("a guarded server asks twice to turn a capability on, never to turn one off", () => {
  const prod = server("prod/db", true, { ...none, runCommands: true }, null, PROD_NAME);
  const ask = (next) => asksTwice(prod.guarded, prod.access, next);
  assert.equal(ask(withCapability(prod.access, "readFiles", true)), true);
  assert.equal(ask(withCapability(prod.access, "runCommands", false)), false);
  assert.equal(ask(prod.access), false, "saving what it has asks nothing");
  const lab = server("lab", false);
  assert.equal(asksTwice(lab.guarded, lab.access, withCapability(lab.access, "writeFiles", true)), false);
});

test("a server's containers are switched apart from the server, and ask twice where it does", () => {
  const prod = server("prod/db", true, { ...none, runCommands: true }, "/work/infra", PROD_NAME, none);
  // Turning the containers on looks at what the containers have, not at the server's access.
  const before = accessAt(prod, "containers");
  assert.deepEqual(before, none);
  assert.equal(asksTwice(prod.guarded, before, withCapability(before, "runCommands", true)), true);
  assert.deepEqual(serverTarget(prod, "containers"), { kind: "containers", folder: "/work/infra", id: "prod/db" });
  assert.deepEqual(serverTarget(prod, "server"), { kind: "server", folder: "/work/infra", id: "prod/db" });
  assert.deepEqual(accessAt(prod, "server"), { ...none, runCommands: true });
});

test("a cluster entry is its own target, found by its id, folder or type like a server", () => {
  const shop = { folder: null, id: "shop", access: none, guarded: true, environment: PROD_NAME };
  assert.deepEqual(clusterTarget(shop), { kind: "cluster", folder: null, id: "shop" });
  assert.equal(asksTwice(shop.guarded, shop.access, { ...none, readFiles: true }), true);
  const lab = { folder: "/work/infra", id: "lab", access: none, guarded: false, environment: null };
  assert.deepEqual(matching([shop, lab], "production", typeNameIn("en")).map((c) => c.id), ["shop"]);
  assert.deepEqual(matching([shop, lab], "infra", typeNameIn("en")).map((c) => c.id), ["lab"]);
});

test("turning on is any capability on after that was off before", () => {
  assert.equal(turnsOn(none, { ...none, writeFiles: true }), true);
  assert.equal(turnsOn({ ...none, writeFiles: true }, none), false);
  assert.deepEqual(capabilitiesOf({ ...none, runCommands: true, writeFiles: true }), ["runCommands", "writeFiles"]);
  // Interactive shells (ADR-028) are a capability of their own, turning on asks like the others.
  assert.equal(turnsOn({ ...none, runCommands: true }, { ...none, runCommands: true, interactiveShells: true }), true);
  assert.deepEqual(withCapability(none, "interactiveShells", true), { ...none, interactiveShells: true });
  assert.deepEqual(capabilitiesOf({ ...none, interactiveShells: true }), ["interactiveShells"]);
  // A server's containers and a cluster's pods never offer one.
  assert.equal(INSIDE_CAPABILITIES.includes("interactiveShells"), false);
  assert.equal(CAPABILITIES.includes("interactiveShells"), true);
});

test("approval in the app is a server's box alone, and turning it off on a guarded one asks twice", () => {
  // ADR-034: it gives agents nothing, so it is no capability; turning it on never asks, turning it
  // off lets their calls through unapproved, which asks as turning a capability on does.
  assert.equal(CAPABILITIES.includes("approveInApp"), false);
  assert.equal(INSIDE_CAPABILITIES.includes("approveInApp"), false);
  assert.equal(SERVER_SWITCHES.includes("approveInApp"), true);
  const asked = { ...none, runCommands: true, approveInApp: true };
  assert.deepEqual(withCapability({ ...none, runCommands: true }, "approveInApp", true), asked);
  assert.equal(turnsOn({ ...none, runCommands: true }, asked), false);
  assert.equal(turnsOn(asked, { ...none, runCommands: true }), true);
  assert.equal(asksTwice(true, asked, { ...none, runCommands: true }), true);
  assert.equal(asksTwice(false, asked, { ...none, runCommands: true }), false);
  assert.deepEqual(capabilitiesOf(asked), ["runCommands"]);
});

test("servers are told apart by folder and id, and found by id, folder or type", () => {
  const personal = server("web", false);
  const team = server("web", false, none, "/work/infra", null);
  assert.notEqual(serverKey(personal), serverKey(team));
  assert.equal(folderName("C:\\Users\\ana\\infra\\"), "infra");
  assert.equal(folderName("/work/infra"), "infra");
  const prod = server("db", true, none, null, PROD_NAME);
  const english = typeNameIn("en");
  assert.deepEqual(matching([personal, team, prod], "PRODUCTION", english).map((s) => s.id), ["db"]);
  assert.deepEqual(matching([personal, team, prod], "infra", english).map((s) => s.folder), ["/work/infra"]);
  assert.equal(matching([personal, team, prod], " ", english).length, 3);
  // A built-in type by its name in the interface's language (ADR-027); a written one as written.
  assert.deepEqual(matching([personal, team, prod], "producción", typeNameIn("es")).map((s) => s.id), ["db"]);
  const live = server("live", true, none, null, { kind: "written", text: "Live EU" });
  assert.deepEqual(matching([prod, live], "live eu", typeNameIn("es")).map((s) => s.id), ["live"]);
});

test("turning read-only off, or the asking, names each place where agents could change something again", () => {
  const run = { ...none, runCommands: true };
  const listing = {
    servers: [
      server("reads", true, { ...none, readFiles: true }),
      server("runs", true, run, null, PROD_NAME, { ...none, writeFiles: true }),
      server("asks", true, { ...run, approveInApp: true }),
      server("lab", false, { ...none, interactiveShells: true }),
      // Approving each call gives nothing by itself.
      server("nothing", true, { ...none, approveInApp: true }),
    ],
    clusters: [
      { folder: null, id: "shop", access: run, guarded: true, environment: PROD_NAME },
      { folder: null, id: "quiet", access: { ...none, readFiles: true }, guarded: true, environment: PROD_NAME },
    ],
  };
  const named = (places) => places.map((about) => `${about.kind} ${about.kind === "cluster" ? about.cluster.id : about.server.id}`);
  const readOnly = loosened(listing, { kind: "readOnly", on: false });
  assert.deepEqual(named(readOnly), ["server runs", "containers runs", "server asks", "server lab", "cluster shop"]);
  assert.deepEqual(named(readOnly.filter(isGuarded)), ["server runs", "containers runs", "server asks", "cluster shop"]);
  // Where each call is approved anyway, nothing stops being asked about.
  assert.deepEqual(named(loosened(listing, { kind: "approveEveryWrite", on: false })), [
    "server runs",
    "containers runs",
    "server lab",
    "cluster shop",
  ]);
  for (const rule of [
    { kind: "readOnly", on: true },
    { kind: "approveEveryWrite", on: true },
    { kind: "approvalWaitSeconds", seconds: 10 },
    { kind: "approvalNotice", on: false },
  ]) {
    assert.deepEqual(loosened(listing, rule), [], `${rule.kind} loosens nothing`);
  }
});

test("the time left is a clock that never goes under zero", () => {
  assert.equal(clock(120_000), "2:00");
  assert.equal(clock(117_001), "1:58");
  assert.equal(clock(9_000), "0:09");
  assert.equal(clock(600_000), "10:00");
  assert.equal(clock(-5), "0:00");
});
