// A host's containers in the window, the logic that needs no window (src/containers.ts, SSH-95).
import assert from "node:assert/strict";
import { test } from "node:test";
import { filesInside, hasFiles } from "../src/connections.ts";
import { confirmations, confirmationsOf, containerFilesTab, containerTab, filtered, localContainerTab, placeOf, stateKey, THIS_MACHINE } from "../src/containers.ts";

const container = (name, image, state) => ({ id: `id-${name}`, name, image, state: { state }, status: "", labels: {} });
const LIST = [container("web", "nginx:1", "running"), container("db", "postgres:16", "exited"), container("job", "busybox", "created")];

test("a filter keeps the containers whose name, image or state hold every word", () => {
  assert.deepEqual(filtered(LIST, "").map((c) => c.name), ["web", "db", "job"]);
  assert.deepEqual(filtered(LIST, "POST").map((c) => c.name), ["db"]);
  assert.deepEqual(filtered(LIST, "running web").map((c) => c.name), ["web"]);
  assert.deepEqual(filtered(LIST, "web exited").map((c) => c.name), []);
});

test("a state is a text of the interface, and one this version does not know is the engine's word", () => {
  assert.deepEqual(stateKey({ state: "running" }), { key: "containers.state.running", values: {} });
  assert.deepEqual(stateKey({ state: "other", text: "hibernating" }), { key: "containers.state.other", values: { state: "hibernating" } });
});

test("a change asks once, and twice on a guarded server", () => {
  assert.equal(confirmations(false), 1);
  assert.equal(confirmations(true), 2);
});

test("a container's session is a tab of its host's connection, named after the container", () => {
  const host = { kind: "connection", id: 1, key: { folder: null, id: "docker" }, name: "Docker host", host: "h", user: "u", guardedType: null, environment: null, session: { kind: "open", session: 5 }, customName: "mine", remoteTitle: "t", quick: null, container: null, pod: null };
  const target = { engine: "docker", name: "web", session: "shell", on: "host" };
  assert.deepEqual(containerTab(host, target, 9, 4), { ...host, id: 4, name: "web", session: { kind: "open", session: 9 }, customName: null, remoteTitle: null, container: target });
});

test("this machine's containers ask once, and open on this machine", () => {
  const host = { kind: "connection", id: 1, key: { folder: null, id: "docker" }, name: "Docker host", guardedType: "Production" };
  assert.equal(confirmationsOf({ kind: "host", tab: host }), 2);
  assert.equal(confirmationsOf({ kind: "host", tab: { ...host, guardedType: null } }), 1);
  assert.equal(confirmationsOf({ kind: "local" }), 1);
  assert.equal(placeOf({ kind: "host", tab: host }), "host");
  assert.equal(placeOf({ kind: "local" }), "local");
});

test("a local container's session is a tab of no connection, named after the container", () => {
  const target = { engine: "podman", name: "db", session: "logs", on: "local" };
  const tab = localContainerTab(target, 7, 3);
  assert.equal(tab.id, 3);
  assert.equal(tab.name, "db");
  assert.deepEqual(tab.session, { kind: "open", session: 7 });
  assert.deepEqual(tab.container, target);
  assert.equal(tab.key, THIS_MACHINE);
  assert.equal(tab.guardedType, null);
  assert.equal(tab.quick, null);
  // A split or a duplicate of it is the same container again, still on this machine.
  assert.deepEqual(containerTab(tab, target, 8, 4), { ...tab, id: 4, session: { kind: "open", session: 8 } });
});

test("no configuration id can be this machine's key", () => {
  assert.ok(THIS_MACHINE.id.includes(":"));
  assert.equal(THIS_MACHINE.folder, null);
});

test("a container's files are a tab of their own with no terminal, which shows files and splits into its shell", () => {
  const host = { kind: "connection", id: 1, key: { folder: null, id: "docker" }, name: "Docker host", host: "h", protocol: "ssh", user: "u", guardedType: null, environment: null, session: { kind: "open", session: 5 }, customName: "mine", remoteTitle: "t", quick: null, container: null, pod: null, filesPanel: true };
  const tab = containerFilesTab(host, { engine: "podman", name: "web" }, 4);
  assert.deepEqual(tab, { ...host, id: 4, name: "web", session: { kind: "noTerminal" }, customName: null, remoteTitle: null, container: { engine: "podman", name: "web", session: "shell", on: "host" }, pod: null, filesPanel: false });
  assert.equal(hasFiles(tab), true, "a container's tab shows the container's files");
  assert.equal(hasFiles(containerTab(host, { engine: "docker", name: "web", session: "shell", on: "host" }, 9, 5)), true, "and so does its shell's, beside it");
  const local = localContainerTab({ engine: "docker", name: "db", session: "shell", on: "local" }, 7, 6);
  assert.equal(hasFiles(local), false, "this machine's containers have no files to show yet");
  assert.deepEqual(filesInside(tab), { kind: "container", engine: "podman", name: "web" });
});
