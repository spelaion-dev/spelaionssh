// The terminal's logic that needs no window (src/terminalFeed.ts, src/sessionState.ts, SSH-20).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import { Feed, parseBatch, SLICE_BYTES } from "../src/terminalFeed.ts";
import { canReconnect, connectedKeys, failureText, isTrouble, noticeText, openSessionCount, refusedKey, sayText, sessionDot, stateText } from "../src/sessionState.ts";
import { keyText } from "../src/connections.ts";

function message(offset, bytes) {
  const out = new Uint8Array(8 + bytes.length);
  const view = new DataView(out.buffer);
  view.setUint32(0, offset % 2 ** 32, true);
  view.setUint32(4, Math.floor(offset / 2 ** 32), true);
  out.set(bytes, 8);
  return out;
}

test("a batch is its offset, little-endian, then its bytes, as a buffer or as an array", () => {
  const big = 5 * 2 ** 32 + 7;
  const asBuffer = parseBatch(message(big, [1, 2, 3]).buffer);
  assert.equal(asBuffer.offset, big);
  assert.deepEqual([...asBuffer.bytes], [1, 2, 3]);
  const asArray = parseBatch([...message(42, [9])]);
  assert.equal(asArray.offset, 42);
  assert.deepEqual([...asArray.bytes], [9]);
  assert.throws(() => parseBatch([1, 2, 3]));
});

/** The view a feed's harness is attached as. */
const VIEW = 7;

/** A feed whose terminal draws when told to, and whose tasks run when told to; its view attached,
 *  unless the test says when. */
function harness({ attached = true } = {}) {
  const written = [];
  const pendingDraws = [];
  const tasks = [];
  const acks = [];
  const pendingAcks = [];
  const feed = new Feed({
    write: (bytes, drawn) => {
      written.push(bytes.length);
      pendingDraws.push(drawn);
    },
    nextTask: (task) => tasks.push(task),
    acknowledge: (view, offset) => {
      assert.equal(view, VIEW);
      acks.push(offset);
      return new Promise((done) => pendingAcks.push(done));
    },
  });
  if (attached) feed.attached(VIEW);
  return { feed, written, pendingDraws, tasks, acks, pendingAcks };
}

/** A feed past its rebuild: the core's (empty) drawing of the screen pushed and drawn. */
function rebuilt() {
  const h = harness();
  h.feed.push({ offset: null, bytes: new Uint8Array(0) });
  h.pendingDraws.shift()();
  h.tasks.shift()();
  h.written.length = 0;
  return h;
}

const flush = () => new Promise((done) => setImmediate(done));

test("xterm.js gets one slice of at most 32 KiB per task, in order", () => {
  const h = rebuilt();
  h.feed.push({ offset: 0, bytes: new Uint8Array(SLICE_BYTES * 2 + 10) });
  assert.deepEqual(h.written, [SLICE_BYTES], "one slice before anything is drawn");
  h.pendingDraws.shift()();
  assert.deepEqual(h.written, [SLICE_BYTES], "the next waits for a new task");
  h.tasks.shift()();
  assert.deepEqual(h.written, [SLICE_BYTES, SLICE_BYTES]);
  h.pendingDraws.shift()();
  h.tasks.shift()();
  assert.deepEqual(h.written, [SLICE_BYTES, SLICE_BYTES, 10]);
});

test("what is acknowledged is what was drawn, one acknowledgement in flight at a time", async () => {
  const h = rebuilt();
  h.feed.push({ offset: 100, bytes: new Uint8Array(10) });
  h.feed.push({ offset: 110, bytes: new Uint8Array(5) });
  assert.deepEqual(h.acks, [], "nothing drawn, nothing acknowledged");
  h.pendingDraws.shift()();
  assert.deepEqual(h.acks, [110]);
  h.tasks.shift()();
  h.pendingDraws.shift()();
  assert.deepEqual(h.acks, [110], "the next waits for the first to be answered");
  h.pendingAcks.shift()();
  await flush();
  assert.deepEqual(h.acks, [110, 115], "and then carries everything drawn meanwhile");
  assert.equal(h.feed.drawnTo, 115);
});

test("a stopped feed writes and acknowledges nothing more", () => {
  const h = rebuilt();
  h.feed.push({ offset: 0, bytes: new Uint8Array(SLICE_BYTES + 1) });
  h.feed.stop();
  h.pendingDraws.shift()();
  h.tasks.shift()?.();
  assert.deepEqual(h.written, [SLICE_BYTES]);
  assert.deepEqual(h.acks, []);
  h.feed.push({ offset: 9, bytes: new Uint8Array(1) });
  assert.deepEqual(h.written, [SLICE_BYTES]);
});

test("nothing is acknowledged until the core's drawing of the screen is drawn (ADR-020)", async () => {
  const h = harness();
  // The replay, then the drawing, as the core sends them on attaching.
  h.feed.push({ offset: 0, bytes: new Uint8Array(100) });
  h.feed.push({ offset: null, bytes: new Uint8Array(40) });
  h.pendingDraws.shift()();
  assert.deepEqual(h.acks, [], "the replay is drawn, the screen is not: the view must not speak yet");
  h.tasks.shift()();
  assert.deepEqual(h.written, [100, 40], "the drawing is written like a batch");
  h.pendingDraws.shift()();
  assert.deepEqual(h.acks, [100], "drawn: where the live stream starts is acknowledged");
  assert.equal(h.feed.drawnTo, 100, "the drawing moves nothing in the stream");
  const parsed = parseBatch(message(0, [1]));
  assert.equal(parsed.offset, 0);
  const all = new Uint8Array([255, 255, 255, 255, 255, 255, 255, 255, 7]);
  assert.deepEqual(parseBatch(all), { offset: null, bytes: all.subarray(8) });
});

test("a screen drawn before the core names the view is acknowledged once it does (SSH-391)", async () => {
  const h = harness({ attached: false });
  const draw = () => {
    h.pendingDraws.shift()();
    h.tasks.shift()();
  };
  // A shell at its prompt: its output, the screen, and nothing after them.
  h.feed.push({ offset: 0, bytes: new Uint8Array(100) });
  h.feed.push({ offset: null, bytes: new Uint8Array(40) });
  draw();
  draw();
  assert.deepEqual(h.acks, [], "there is no view to acknowledge for yet");
  h.feed.attached(VIEW);
  assert.deepEqual(h.acks, [100], "sent without waiting for more output, which may never come");
  // One in flight at a time, and never back, as with any other.
  h.feed.push({ offset: 100, bytes: new Uint8Array(5) });
  draw();
  assert.deepEqual(h.acks, [100]);
  h.pendingAcks.shift()();
  await flush();
  assert.deepEqual(h.acks, [100, 105]);
});

test("a view named before its screen is drawn still waits for the drawing (ADR-020, SSH-391)", () => {
  const h = harness({ attached: false });
  h.feed.push({ offset: 0, bytes: new Uint8Array(100) });
  h.feed.push({ offset: null, bytes: new Uint8Array(40) });
  h.pendingDraws.shift()();
  h.tasks.shift()();
  h.feed.attached(VIEW);
  assert.deepEqual(h.acks, [], "the screen is not drawn: the view must not speak yet");
  h.pendingDraws.shift()();
  assert.deepEqual(h.acks, [100]);
});

test("a feed stopped before its view was named acknowledges nothing (SSH-391)", () => {
  const h = harness({ attached: false });
  h.feed.push({ offset: 0, bytes: new Uint8Array(100) });
  h.feed.push({ offset: null, bytes: new Uint8Array(0) });
  h.pendingDraws.shift()();
  h.tasks.shift()();
  h.pendingDraws.shift()();
  h.feed.stop();
  h.feed.attached(VIEW);
  assert.deepEqual(h.acks, []);
});

const stored = { host: "web-1", file: "/home/ops/.ssh/known_hosts", line: 7 };
const changed = { kind: "hostKeyChanged", stored };
const revoked = { kind: "hostKeyRevoked", stored };

test("every state has a text in English and Spanish, and trouble is failed or lost", () => {
  const states = [
    { state: "connecting", stage: { kind: "proxy" } },
    { state: "connecting", stage: { kind: "hop", index: 0, total: 1 } },
    { state: "connecting", stage: { kind: "hop", index: 1, total: 3 } },
    { state: "connecting", stage: { kind: "opening" } },
    { state: "connected" },
    { state: "disconnected", reason: { kind: "ended", exit_status: null } },
    { state: "disconnected", reason: { kind: "ended", exit_status: 1 } },
    { state: "disconnected", reason: { kind: "lost", message: "m" } },
    { state: "failed", failure: { stage: { kind: "opening" }, kind: { kind: "authentication", hop: { number: 1, host: "web-1" }, user: "ops", tried: [{ kind: "password" }] }, message: "m" } },
    { state: "closed" },
    { state: "failed", failure: { stage: { kind: "hop", index: 0, total: 1 }, kind: { kind: "cancelled" }, message: "cancelled" } },
    { state: "failed", failure: { stage: { kind: "hop", index: 1, total: 2 }, kind: changed, message: "m" } },
    { state: "failed", failure: { stage: { kind: "hop", index: 0, total: 1 }, kind: revoked, message: "m" } },
  ];
  for (const locale of LOCALES) {
    const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
    for (const state of states) {
      const { key, values } = stateText(state);
      assert.ok(texts[key], `${locale}: ${key}`);
      for (const name of Object.keys(values)) assert.ok(texts[key].includes(`{{${name}}}`), `${locale}: ${key} {{${name}}}`);
    }
  }
  assert.deepEqual(stateText(states[2]).values, { hop: "2", total: "3" }, "hops counted from 1");
  assert.deepEqual(
    states.filter(isTrouble).map((s) => s.state),
    ["disconnected", "failed", "failed", "failed", "failed"],
  );
});

test("a changed or revoked key is a blocking error naming its file and line, in both languages", () => {
  const failed = (kind) => ({ state: "failed", failure: { stage: { kind: "hop", index: 1, total: 2 }, kind, message: "m" } });
  for (const locale of LOCALES) {
    const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
    for (const kind of [changed, revoked]) {
      const refused = refusedKey(failed(kind));
      assert.ok(refused);
      for (const { key, values } of [refused.title, refused.body, refused.where, refused.todo]) {
        assert.ok(texts[key], `${locale}: ${key}`);
        for (const name of Object.keys(values)) assert.ok(texts[key].includes(`{{${name}}}`), `${locale}: ${key} {{${name}}}`);
      }
      assert.deepEqual(refused.where.values, { file: stored.file, line: "7" });
      assert.deepEqual(refused.title.values, { host: "web-1" });
      assert.deepEqual(refused.body.values, { hop: "2" }, "hops counted from 1");
    }
  }
  // Any other failure, or any other state, is not one.
  assert.equal(refusedKey(failed({ kind: "hostKeyRejected" })), null);
  assert.equal(refusedKey(failed({ kind: "cancelled" })), null);
  assert.equal(refusedKey({ state: "connected" }), null);
});

test("a tab offers to reconnect only a session that is disconnected or failed (TERM-6)", () => {
  const offered = [
    { state: "disconnected", reason: { kind: "lost", message: "m" } },
    { state: "disconnected", reason: { kind: "ended", exit_status: 0 } },
    { state: "failed", failure: { stage: { kind: "opening" }, kind: "unreachable", message: "m" } },
  ];
  const not = [
    { state: "connecting", stage: { kind: "opening" } },
    { state: "connected" },
    { state: "closed" },
    undefined,
  ];
  for (const state of offered) assert.equal(canReconnect(state), true, JSON.stringify(state));
  for (const state of not) assert.equal(canReconnect(state), false, JSON.stringify(state));
});

test("what a session's options did has a text in every language, and a forwarded agent warns", () => {
  const forwarded = noticeText({ notice: "agentForwarded" });
  assert.equal(forwarded.key, "session.agentForwarded");
  assert.equal(forwarded.warning, true);
  assert.equal(noticeText({ notice: "agentForwardingRefused" }).warning, false);
  const env = noticeText({ notice: "envRefused", names: ["LANG", "TZ"] });
  assert.deepEqual(env.values, { names: "LANG, TZ" });
  assert.equal(env.warning, false);
  const x11 = noticeText({ notice: "x11Forwarded", display: ":0" });
  assert.equal(x11.warning, true);
  assert.deepEqual(x11.values, { display: ":0" });
  assert.equal(noticeText({ notice: "x11Refused" }).warning, false);
  const missing = noticeText({ notice: "x11Unavailable", display: null, why: "nothing answers at :0" });
  assert.deepEqual(missing.values, { why: "nothing answers at :0" });
  for (const locale of ["en", "es"]) {
    const texts = JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8"));
    for (const key of ["agentForwarded", "agentForwardingRefused", "envRefused", "x11Forwarded", "x11Refused", "x11Unavailable"]) {
      assert.ok(texts.session[key], `${locale}: session.${key}`);
    }
    assert.ok(texts.session.envRefused.includes("{{names}}"), locale);
  }
});

// SSH-178: every kind of failure, with the values it carries.
const hop = { number: 2, host: "web-1" };
const FAILURES = [
  { kind: "hostKeyRejected", hop },
  {
    kind: "authentication",
    hop,
    user: "ops",
    tried: [{ kind: "key", path: "/home/ops/.ssh/id_ed25519" }, { kind: "key", path: null }, { kind: "agent" }, { kind: "password" }, { kind: "keyboardInteractive" }],
  },
  { kind: "authentication", hop, user: "ops", tried: [] },
  { kind: "unreachable", place: { kind: "hop", hop }, detail: "Connection refused (os error 111)" },
  { kind: "unreachable", place: { kind: "device", host: "switch-1", port: 23 }, detail: "Connection refused (os error 111)" },
  { kind: "timeout", hop, seconds: 15 },
  ...["unreachable", "rejected", "target", "timeout", "protocol"].map((problem) => ({ kind: "proxy", proxy: "socks5://proxy:1080", problem, detail: "general failure" })),
  { kind: "sessionRefused", hop, open: 10 },
  { kind: "cancelled" },
  { kind: "other", detail: "early eof" },
  // SSH-206: the transport's and the core's own conditions, typed.
  { kind: "notForwarded", hop, detail: "Channel open failure: administratively prohibited" },
  { kind: "unknownEncoding", encoding: "klingon-8" },
  { kind: "secretsStopped" },
  { kind: "noTerminal", detail: "The system cannot find the file specified. (os error 2)" },
  { kind: "programDidNotStart", program: "C:/tools/pwsh.exe", detail: "Access is denied. (os error 5)" },
  { kind: "hostKeyChanged", stored },
  { kind: "hostKeyRevoked", stored },
  // SSH-96: a container saved as a connection, not opened.
  ...["noAnswer", "noEngine"].map((kind) => ({ kind: "savedContainer", problem: { kind, engine: "podman" } })),
  { kind: "savedContainer", problem: { kind: "noEngines" } },
  { kind: "savedContainer", problem: { kind: "engineSaid", engine: "docker", detail: "permission denied while trying to connect" } },
  ...[{ kind: "name", name: "gone" }, { kind: "label", label: "tier=web" }].flatMap((by) => [
    { kind: "savedContainer", problem: { kind: "notFound", engine: "docker", by, containers: ["app", "idle"] } },
    { kind: "savedContainer", problem: { kind: "notFound", engine: "docker", by, containers: [] } },
    { kind: "savedContainer", problem: { kind: "several", by, containers: ["app", "talker"] } },
  ]),
  // SSH-236: what failed at a hop, on the route, connecting to a hop, or reading a password.
  { kind: "hop", hop, problem: { kind: "said", detail: "early eof" } },
  { kind: "hop", hop, problem: { kind: "key", problem: { kind: "wrongPassphrase", path: "/home/ops/.ssh/id_rsa", asked: 3 } } },
  {
    kind: "hop",
    hop,
    problem: {
      kind: "knownHostsLine",
      file: "/home/ops/.ssh/known_hosts",
      line: 4,
      problem: { kind: "certificate", problem: { kind: "notForHost", host: "web-1", principals: ["db-1", "db-2"] } },
    },
  },
  { kind: "hop", hop, problem: { kind: "channel", step: { kind: "ask", request: { kind: "subsystem", name: "sftp" } }, detail: "Failure" } },
  { kind: "hop", hop, problem: { kind: "refused", request: { kind: "variable", name: "LANG" } } },
  { kind: "route", problem: { kind: "down", hop, problem: { kind: "connectionEnded" } } },
  { kind: "route", problem: { kind: "knockThroughProxy" } },
  {
    kind: "connect",
    hop,
    problem: {
      kind: "noCommonAlgorithm",
      algorithm: "keyExchange",
      server: ["diffie-hellman-group1-sha1"],
      ours: ["curve25519-sha256"],
      legacy: ["diffie-hellman-group1-sha1"],
      switch: "off",
    },
  },
  {
    kind: "connect",
    hop,
    problem: { kind: "noCommonAlgorithm", algorithm: "cipher", server: ["3des-cbc"], ours: ["aes256-gcm@openssh.com"], legacy: [], switch: null },
  },
  {
    kind: "connect",
    hop,
    problem: {
      kind: "commandSaid",
      problem: { kind: "command", problem: { kind: "notLaunched", program: "cloudflared", detail: "Access is denied. (os error 5)" } },
      said: "tunnel closed",
    },
  },
  {
    kind: "secrets",
    problem: {
      kind: "program",
      whose: { kind: "hop", number: 2, host: "web-1" },
      program: "command",
      how: { kind: "exited", program: "pass", status: "exit code: 1" },
      output: "gpg: decryption failed",
    },
  },
  { kind: "secrets", problem: { kind: "keychain", whose: { kind: "proxy", host: "proxy.corp" }, problem: { kind: "unavailable" } } },
  { kind: "coreClosing" },
  { kind: "updateInstalling" },
  { kind: "beforeConnect", tool: "vpn-up", problem: { kind: "programMissing", missing: { kind: "notOnPath", program: "openvpn" } } },
  { kind: "beforeConnect", tool: "vpn-up", problem: { kind: "didNotStart", program: "openvpn", detail: "Access is denied. (os error 5)" } },
  { kind: "beforeConnect", tool: "vpn-up", problem: { kind: "arguments", problem: { kind: "becomesOption", argument: "-x" } } },
  { kind: "beforeConnect", tool: "vpn-up", problem: { kind: "onlyWhenStarted", connection: "web" } },
  { kind: "beforeConnect", tool: "vpn-up", problem: { kind: "notStopped", seconds: 60 } },
  { kind: "beforeConnect", tool: "vpn-up", problem: { kind: "notHeld", detail: "Access is denied. (os error 5)" } },
  ...[
    { kind: "exited", code: 3 },
    { kind: "ended" },
    { kind: "timedOut", seconds: 30 },
    { kind: "notStopped", seconds: 30 },
    { kind: "notStarted", detail: "Access is denied. (os error 5)" },
    { kind: "notHeld", detail: "Access is denied. (os error 5)" },
    { kind: "programMissing", missing: { kind: "notOnPath", program: "openvpn" } },
    { kind: "didNotStart", program: "openvpn", detail: "Access is denied. (os error 5)" },
    { kind: "onlyWhenStarted", connection: "web" },
    { kind: "notDefined" },
  ].map((problem) => ({ kind: "profileProgram", profile: "office", program: "openvpn", problem })),
];

/** A `t` over a locale's texts that fails on a key it lacks and leaves no placeholder. */
function translator(locale) {
  const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
  return (key, values = {}) => {
    const text = texts[key.replace(/^shell:/, "")];
    assert.ok(text !== undefined, `${locale}: no text for ${key}`);
    return text.replace(/\{\{(\w+)\}\}/g, (_, name) => {
      assert.ok(name in values, `${locale}: ${key} has no value for {{${name}}}`);
      return values[name];
    });
  };
}

test("every kind of failure reads in English and Spanish, with its values", () => {
  for (const locale of LOCALES) {
    const t = translator(locale);
    for (const kind of FAILURES) {
      const line = sayText(t, failureText(kind));
      assert.ok(!line.includes("{{"), `${locale} ${kind.kind}: ${line}`);
      if (kind.hop) assert.ok(line.includes("2") && line.includes("web-1"), `${locale} ${kind.kind}: the hop counted from 1 and its host: ${line}`);
      if (kind.detail) assert.ok(line.includes(kind.detail), `${locale} ${kind.kind}: what the system said, as it said it: ${line}`);
    }
  }
  // Spanish has no English sentence left around the values.
  const es = translator("es");
  for (const kind of FAILURES) {
    const line = sayText(es, failureText(kind));
    for (const english of ["Could not", "hop ", "Tried", "the key", "did not", "proxy did", "Not connected"]) {
      assert.ok(!line.includes(english), `es ${kind.kind}: ${line}`);
    }
  }
});

test("a saved container that was not opened names what it looked for and the containers there are", () => {
  for (const locale of LOCALES) {
    const t = translator(locale);
    for (const kind of FAILURES.filter((failure) => failure.kind === "savedContainer")) {
      const line = sayText(t, failureText(kind));
      const problem = kind.problem;
      if (problem.engine) assert.ok(line.includes(problem.engine), `${locale}: ${line}`);
      if (problem.detail) assert.ok(line.includes(problem.detail), `${locale}: ${line}`);
      if (problem.by) assert.ok(line.includes(problem.by.name ?? problem.by.label), `${locale}: ${line}`);
      if (problem.containers?.length) assert.ok(line.includes(problem.containers.join(", ")), `${locale}: ${line}`);
    }
  }
});

test("the ways of logging in that were tried are each worded, in order", () => {
  const en = sayText(translator("en"), failureText(FAILURES[1]));
  assert.equal(
    en,
    "Could not log in as ops at hop 2 (web-1). Tried: the key /home/ops/.ssh/id_ed25519, no key file, the SSH agent, the password, the server's questions.",
  );
  const es = sayText(translator("es"), failureText(FAILURES[1]));
  assert.equal(
    es,
    "No se pudo iniciar sesión como ops en el salto 2 (web-1). Se probó: la clave /home/ops/.ssh/id_ed25519, ningún archivo de clave, el agente SSH, la contraseña, las preguntas del servidor.",
  );
});

test("only a connected session has a green dot, and a connecting one an amber dot (SSH-196)", () => {
  assert.equal(sessionDot({ state: "connected" }, false), "connected");
  assert.equal(sessionDot({ state: "connecting", stage: { kind: "proxy" } }, false), "connecting");
  assert.equal(sessionDot(undefined, true), "connecting", "a tab still opening its session");
  assert.equal(sessionDot(undefined, false), null);
  assert.equal(sessionDot({ state: "closed" }, false), null);
  assert.equal(sessionDot({ state: "disconnected", reason: { kind: "ended", status: 0 } }, false), null);
  assert.equal(sessionDot({ state: "failed", failure: { kind: "other" } }, false), null);
});

test("the tree marks the connections whose sessions the core says are connected, in any window", () => {
  const web = { folder: null, id: "web" };
  const db = { folder: null, id: "db" };
  const team = { folder: "C:/team", id: "web" };
  const states = new Map([
    [1, { state: "connected" }],
    [2, { state: "connecting", stage: { kind: "proxy" } }],
    [3, { state: "closed" }],
    [4, { state: "connected" }],
    [5, { state: "connected" }],
  ]);
  const connections = new Map([
    [1, web],
    [2, db],
    [3, db],
    [4, null],
    [5, team],
  ]);
  const keys = connectedKeys(states, connections);
  assert.deepEqual([...keys].sort(), [keyText(team), keyText(web)].sort(), "db is only connecting, or closed");
  assert.equal(openSessionCount(states), 3, "a session with no saved connection counts too");
  assert.equal(connectedKeys(states, new Map()).size, 0, "a session the core has not said the connection of");
});
