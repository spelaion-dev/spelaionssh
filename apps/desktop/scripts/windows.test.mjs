// Several windows' logic that needs no window (src/windows.ts, SSH-41): what of a tab moves,
// the tab it becomes in the other window, and a tab dropped outside its window.
import assert from "node:assert/strict";
import { test } from "node:test";
import { movedOf, newestOnly, outsideWindow, tabOfMoved } from "../src/windows.ts";

const tab = (session) => ({
  kind: "connection",
  id: 7,
  key: { folder: null, id: "prod/web" },
  name: "Web",
  host: "web.internal",
  user: "ana",
  protocol: "ssh",
  guardedType: { kind: "builtIn", id: "prod" },
  environment: { name: { kind: "builtIn", id: "prod" }, tone: "red" },
  session,
  customName: "my web",
  remoteTitle: "vim notes.txt",
  quick: null,
  container: null,
  pod: null,
  filesPanel: true,
});

test("an open session moves with its names, title and files panel, and becomes the same tab there", () => {
  const moved = movedOf(tab({ kind: "open", session: 42 }));
  assert.deepEqual(moved, {
    session: 42,
    key: { folder: null, id: "prod/web" },
    name: "Web",
    host: "web.internal",
    user: "ana",
    protocol: "ssh",
    guardedType: { kind: "builtIn", id: "prod" },
    environment: { name: { kind: "builtIn", id: "prod" }, tone: "red" },
    customName: "my web",
    remoteTitle: "vim notes.txt",
    quick: null,
    container: null,
    pod: null,
    filesPanel: true,
    tellWhenDone: false,
  });
  // Under the other window's own id, its session already open: nothing reconnects.
  assert.deepEqual(tabOfMoved(moved, 3), { ...tab({ kind: "open", session: 42 }), id: 3 });
});

test("a session the person asked to be told about is still watched in the other window", () => {
  assert.equal(movedOf(tab({ kind: "open", session: 42 }), true).tellWhenDone, true);
});

test("a container's session moves with its container, so a split there opens it again", () => {
  for (const on of ["host", "local"]) {
    const container = { engine: "docker", name: "app", session: "shell", on };
    const moved = movedOf({ ...tab({ kind: "open", session: 9 }), container });
    assert.deepEqual(moved.container, container);
    assert.deepEqual(tabOfMoved(moved, 4).container, container);
  }
});

test("a pod's session moves with its pod, so a split there opens it again", () => {
  const pod = { context: "test", namespace: "spelaion-panes", pod: "trio-1", container: null, session: "logs" };
  const moved = movedOf({ ...tab({ kind: "open", session: 9 }), pod });
  assert.deepEqual(moved.pod, pod);
  assert.deepEqual(tabOfMoved(moved, 4).pod, pod);
});

test("a tab whose session is not open stays where it is", () => {
  assert.equal(movedOf(tab({ kind: "opening" })), null);
  assert.equal(movedOf(tab({ kind: "refused", message: "no" })), null);
});

test("a tab dropped outside its window goes to a new one", () => {
  assert.equal(outsideWindow(10, 10, 800, 600), false);
  assert.equal(outsideWindow(799, 599, 800, 600), false);
  for (const [x, y] of [[-1, 10], [10, -1], [800, 10], [10, 600]]) {
    assert.equal(outsideWindow(x, y, 800, 600), true, `${x},${y}`);
  }
});

test("the core is told the newest alone, one at a time, and nothing twice", async () => {
  const sent = [];
  const answers = [];
  const tell = newestOnly((value) => {
    sent.push(value);
    return new Promise((done, failed) => answers.push({ done, failed }));
  });
  const settled = () => new Promise((done) => setImmediate(done));
  tell(["a"]);
  tell(["a", "b"]);
  tell(["b"]);
  assert.deepEqual(sent, [["a"]], "the second waits for the answer to the first");
  answers[0].done();
  await settled();
  assert.deepEqual(sent, [["a"], ["b"]]);
  // As it was before, while the last is on its way: it has to be said again.
  tell(["a"]);
  // A core that refuses does not stop the next.
  answers[1].failed(new Error("refused"));
  await settled();
  assert.deepEqual(sent, [["a"], ["b"], ["a"]]);
  answers[2].done();
  await settled();
  tell(["a"]);
  assert.equal(sent.length, 3, "nothing changed");
});
