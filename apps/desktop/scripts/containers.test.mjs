// A host's containers in the window, the logic that needs no window (src/containers.ts, SSH-95).
import assert from "node:assert/strict";
import { test } from "node:test";
import { confirmations, containerTab, filtered, stateKey } from "../src/containers.ts";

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
  const host = { kind: "connection", id: 1, key: { folder: null, id: "docker" }, name: "Docker host", host: "h", user: "u", guardedType: null, environment: null, session: { kind: "open", session: 5 }, customName: "mine", remoteTitle: "t", quick: null, container: null };
  const target = { engine: "docker", name: "web", session: "shell" };
  assert.deepEqual(containerTab(host, target, 9, 4), { ...host, id: 4, name: "web", session: { kind: "open", session: 9 }, customName: null, remoteTitle: null, container: target });
});
