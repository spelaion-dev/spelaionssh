// The connections' logic that needs no window (src/connections.ts, SSH-21).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import {
  checkStepText,
  closed,
  displayName,
  EMPTY_FORM,
  errorDetail,
  fieldsOf,
  formOf,
  movedSelection,
  movedStep,
  NO_TABS,
  opened,
  openedQuick,
  quickForm,
  savedQuick,
  SECTIONS,
  sectionOf,
  sectionsFor,
  sectionsSaid,
  sessionOf,
  sortedForList,
  withSession,
} from "../src/connections.ts";

const server = (id, name, host = "h") => ({
  key: { folder: null, id },
  listing: { kind: "server", name, description: null, protocol: "ssh", host },
});
const broken = (id) => ({ key: { folder: null, id }, listing: { kind: "broken", problem: "p" } });

test("the list is sorted by name as the language sorts it, numbers by value, then by id", () => {
  const list = [server("b", "web 10"), server("a", "Web 2"), broken("db"), server("c", "web 2")];
  assert.deepEqual(
    sortedForList(list, "en").map((c) => c.key.id),
    ["db", "a", "c", "b"],
  );
  assert.equal(displayName(broken("x")), "x");
});

test("the arrows, Home and End move the selection inside the list", () => {
  assert.equal(movedSelection("ArrowDown", -1, 3), 0);
  assert.equal(movedSelection("ArrowDown", 2, 3), 2);
  assert.equal(movedSelection("ArrowUp", 0, 3), 0);
  assert.equal(movedSelection("End", 0, 3), 2);
  assert.equal(movedSelection("Home", 2, 3), 0);
  assert.equal(movedSelection("a", 0, 3), null);
  assert.equal(movedSelection("ArrowDown", -1, 0), null);
});

const NOTHING_SAID = {
  name: "",
  description: null,
  tags: null,
  env: null,
  protocol: "ssh",
  host: "h",
  port: null,
  user: null,
  auth: null,
  identityFile: null,
  certificate: null,
  password: null,
  tunnel: null,
  knock: null,
  knockPauseMs: null,
  connectTimeout: null,
  keepaliveInterval: null,
  keepaliveCount: null,
  terminalType: null,
  terminalEncoding: null,
  terminalScheme: null,
  terminalHighlight: null,
  sessionCommand: null,
  sessionStartDirectory: null,
  sessionEnv: null,
  sessionLoginCommands: null,
  agentForwarding: null,
  x11: null,
  filesProtocol: null,
  filesPort: null,
  filesNameEncoding: null,
  sessionLog: null,
  legacyAlgorithms: null,
  forwards: null,
  tools: null,
};

test("a form saves what was typed, trimmed, and nothing for what was left empty", () => {
  const form = {
    ...EMPTY_FORM,
    name: " Web ",
    description: " front ",
    tags: " web, , eu ",
    host: " web-1.example ",
    port: "2222",
    user: " ana ",
    auth: "key",
    password: " keychain ",
    tunnel: { kind: "profile", name: "bastion-eu" },
    terminalEncoding: " iso-8859-1 ",
    sessionEnv: [
      { name: " LANG ", value: "C.UTF-8" },
      { name: "", value: "" },
    ],
    // One login command per line; blank lines left out, a line's own leading spaces kept.
    sessionLoginCommands: "cd /srv\r\n\n  source env.sh  \n",
    agentForwarding: "on",
    x11: "off",
    sessionLog: "on",
  };
  assert.deepEqual(fieldsOf(form), {
    ok: {
      ...NOTHING_SAID,
      name: "Web",
      description: "front",
      tags: ["web", "eu"],
      host: "web-1.example",
      port: 2222,
      user: "ana",
      auth: ["key"],
      password: "keychain",
      tunnel: "bastion-eu",
      terminalEncoding: "iso-8859-1",
      sessionEnv: [{ name: "LANG", value: "C.UTF-8" }],
      sessionLoginCommands: ["cd /srv", "  source env.sh"],
      agentForwarding: true,
      x11: false,
      sessionLog: true,
    },
  });
  assert.deepEqual(fieldsOf({ ...EMPTY_FORM, host: "h" }).ok, NOTHING_SAID);
});

test("a form without a host, or with a number that is not one, names the field to change", () => {
  assert.deepEqual(fieldsOf({ ...EMPTY_FORM, host: "  " }), { problem: { field: "host" } });
  for (const port of ["0", "65536", "22a", "-1", "2.5", "1e3"]) {
    assert.deepEqual(fieldsOf({ ...EMPTY_FORM, host: "h", port }), { problem: { field: "port" } }, port);
  }
  assert.equal(fieldsOf({ ...EMPTY_FORM, host: "h", port: "65535" }).ok.port, 65535);
  assert.deepEqual(fieldsOf({ ...EMPTY_FORM, host: "h", connectTimeout: "0" }), { problem: { field: "connectTimeout" } });
  assert.deepEqual(fieldsOf({ ...EMPTY_FORM, host: "h", knockPause: "10001" }), { problem: { field: "knockPause" } });
  assert.deepEqual(
    fieldsOf({ ...EMPTY_FORM, host: "h", knock: [{ port: "7000", udp: false }, { port: "x", udp: true }] }),
    { problem: { field: "knock", row: 1 } },
  );
  assert.deepEqual(
    fieldsOf({ ...EMPTY_FORM, host: "h", sessionEnv: [{ name: "", value: "" }, { name: "1A", value: "v" }] }),
    { problem: { field: "sessionEnv", row: 1 } },
  );
  assert.equal(fieldsOf({ ...EMPTY_FORM, host: "h", keepaliveInterval: "0" }).ok.keepaliveInterval, 0);
});

test("a Telnet server saves no user, authentication, key or session options", () => {
  const form = {
    ...EMPTY_FORM,
    protocol: "telnet",
    host: "switch",
    user: "admin",
    auth: "password",
    identityFile: "k",
    password: "prompt",
    sessionCommand: "top",
    sessionStartDirectory: "/srv",
    agentForwarding: "on",
    terminalEncoding: "iso-8859-1",
    filesProtocol: "scp",
    filesPort: "2200",
    filesNameEncoding: "iso-8859-1",
  };
  const { ok } = fieldsOf(form);
  assert.equal(ok.protocol, "telnet");
  for (const field of [
    "user",
    "auth",
    "identityFile",
    "password",
    "sessionCommand",
    "sessionStartDirectory",
    "agentForwarding",
    "filesProtocol",
    "filesPort",
    "filesNameEncoding",
  ]) {
    assert.equal(ok[field], null, field);
  }
  assert.equal(ok.terminalEncoding, "iso-8859-1", "a Telnet server has a terminal");
});

test("a folder's defaults need no host, and keep what its SSH servers take whatever its protocol (CONN-2)", () => {
  const form = { ...EMPTY_FORM, protocol: "telnet", user: "deploy", filesProtocol: "scp", forwardsNone: true };
  const { ok } = fieldsOf(form, "folder");
  assert.equal(ok.protocol, "telnet");
  assert.equal(ok.user, "deploy");
  assert.equal(ok.filesProtocol, "scp");
  assert.deepEqual(ok.forwards, []);
  assert.deepEqual(fieldsOf({ ...form, port: "0" }, "folder"), { problem: { field: "port" } });
  assert.deepEqual(fieldsOf(EMPTY_FORM), { problem: { field: "host" } }, "a server still needs one");
});

test("the start directory round-trips and opens the session section", () => {
  const fields = { ...NOTHING_SAID, sessionStartDirectory: "~/projects/it's here" };
  const form = formOf(fields);
  assert.equal(form.sessionStartDirectory, "~/projects/it's here");
  assert.deepEqual(fieldsOf(form).ok, fields);
  assert.ok(sectionsSaid(fields).has("session"));
  assert.equal(fieldsOf({ ...form, sessionStartDirectory: "  " }).ok.sessionStartDirectory, null);
});

test("the files' protocol, port and name encoding round-trip, and open their section", () => {
  const fields = { ...NOTHING_SAID, filesProtocol: "scp", filesPort: 2200, filesNameEncoding: "iso-8859-1" };
  const form = formOf(fields);
  assert.equal(form.filesProtocol, "scp");
  assert.equal(form.filesPort, "2200");
  assert.deepEqual(fieldsOf(form).ok, fields);
  assert.ok(sectionsSaid(fields).has("files"));
  assert.ok(!sectionsSaid(NOTHING_SAID).has("files"));
  assert.equal(formOf(NOTHING_SAID).filesProtocol, "default");
  assert.equal(fieldsOf({ ...form, filesProtocol: "default" }).ok.filesProtocol, null);
  for (const filesPort of ["0", "65536", "x"]) {
    assert.deepEqual(fieldsOf({ ...form, filesPort }), { problem: { field: "filesPort" } }, filesPort);
  }
});

test("several methods keep their order, and an empty list says nothing", () => {
  const fields = { ...NOTHING_SAID, auth: ["key", "password"] };
  const form = formOf(fields);
  assert.equal(form.auth, "several");
  assert.deepEqual(form.authSteps.map((s) => [s.method, s.on]), [
    ["key", true],
    ["password", true],
    ["agent", false],
    ["keyboardInteractive", false],
  ]);
  assert.deepEqual(fieldsOf(form).ok.auth, ["key", "password"]);
  const reordered = { ...form, authSteps: movedStep(form.authSteps, 1, -1) };
  assert.deepEqual(fieldsOf(reordered).ok.auth, ["password", "key"]);
  const none = { ...form, authSteps: form.authSteps.map((s) => ({ ...s, on: false })) };
  assert.equal(fieldsOf(none).ok.auth, null);
  assert.deepEqual(fieldsOf({ ...form, auth: "agent" }).ok.auth, ["agent"]);
  assert.equal(formOf({ ...fields, auth: ["password"] }).auth, "password");
  assert.equal(formOf({ ...fields, auth: null }).auth, "default");
  assert.deepEqual(movedStep([1, 2, 3], 0, -1), [1, 2, 3], "the first does not go up");
  assert.deepEqual(movedStep([1, 2, 3], 2, 1), [1, 2, 3], "the last does not go down");
});

test("a network profile is the folders', none whatever they say, or one named", () => {
  assert.deepEqual(formOf(NOTHING_SAID).tunnel, { kind: "default" });
  assert.deepEqual(formOf({ ...NOTHING_SAID, tunnel: "" }).tunnel, { kind: "none" });
  assert.deepEqual(formOf({ ...NOTHING_SAID, tunnel: "eu/bastion" }).tunnel, { kind: "profile", name: "eu/bastion" });
  for (const tunnel of [null, "", "eu/bastion"]) {
    assert.equal(fieldsOf(formOf({ ...NOTHING_SAID, tunnel })).ok.tunnel, tunnel);
  }
});

test("a file's knock = [] is kept until a knock is added; its values round-trip", () => {
  const none = formOf({ ...NOTHING_SAID, knock: [] });
  assert.deepEqual(fieldsOf(none).ok.knock, []);
  const two = formOf({ ...NOTHING_SAID, knock: [{ port: 7000, udp: false }, { port: 8000, udp: true }], knockPauseMs: 300 });
  assert.deepEqual(fieldsOf(two).ok.knock, [
    { port: 7000, udp: false },
    { port: 8000, udp: true },
  ]);
  assert.equal(fieldsOf(two).ok.knockPauseMs, 300);
  assert.equal(fieldsOf(formOf(NOTHING_SAID)).ok.knock, null);
});

test("the sections the file says something in open; the rest stay closed", () => {
  assert.deepEqual([...sectionsSaid(NOTHING_SAID)], ["general"]);
  assert.deepEqual(
    [...sectionsSaid({ ...NOTHING_SAID, user: "ana", tunnel: "", terminalType: "vt100", keepaliveCount: 5 })],
    ["general", "authentication", "route", "terminal", "session"],
  );
});

test("each step of a connection test names its part and how it went", () => {
  const text = (part, outcome) => checkStepText({ part, outcome });
  assert.deepEqual(text({ kind: "proxy", host: "p", port: 1080 }, { kind: "reached" }), {
    part: { key: "check.proxy", values: { address: "p:1080" } },
    outcome: { key: "check.reached", values: {} },
  });
  const unreachable = { kind: "unreachable", place: { kind: "hop", hop: { number: 2, host: "b2" } }, detail: "no route" };
  assert.deepEqual(text({ kind: "hop", number: 2, host: "b2", port: 22 }, { kind: "failed", failure: unreachable }), {
    part: { key: "check.hop", values: { number: "2", address: "b2:22" } },
    outcome: {
      key: "check.failed",
      values: {},
      lists: { detail: [{ key: "session.failure.unreachableHop", values: { hop: "2", host: "b2", detail: "no route" } }] },
    },
  });
  assert.equal(text({ kind: "server", host: "s", port: 22 }, { kind: "notTried" }).outcome.key, "check.notTried");
});

test("the step of a profile's program says that it ended, or why not and what it wrote", () => {
  const part = { kind: "program", profile: "vpn", program: "vpn-up" };
  assert.deepEqual(checkStepText({ part, outcome: { kind: "reached" }, said: null }), {
    part: { key: "check.program", values: { program: "vpn-up" } },
    outcome: { key: "check.ran", values: {} },
  });
  const failure = { kind: "profileProgram", profile: "vpn", program: "vpn-up", problem: { kind: "exited", code: 3 } };
  const detail = [{ key: "session.failure.profileProgram.exited", values: { profile: "vpn", program: "vpn-up", code: "3" } }];
  assert.deepEqual(checkStepText({ part, outcome: { kind: "failed", failure }, said: "no route" }).outcome, {
    key: "check.failedSaid",
    values: { said: "no route" },
    lists: { detail },
  });
  assert.deepEqual(checkStepText({ part, outcome: { kind: "failed", failure }, said: null }).outcome, {
    key: "check.failed",
    values: {},
    lists: { detail },
  });
});

test("the step of a server's own tool says that it ended, or why not and what it wrote", () => {
  const part = { kind: "tool", name: "vpn" };
  assert.deepEqual(checkStepText({ part, outcome: { kind: "reached" }, said: null }), {
    part: { key: "check.tool", values: { tool: "vpn" } },
    outcome: { key: "check.ran", values: {} },
  });
  const failure = { kind: "beforeConnect", tool: "vpn", problem: { kind: "exited", code: 3 } };
  assert.deepEqual(checkStepText({ part, outcome: { kind: "failed", failure }, said: "no route" }).outcome, {
    key: "check.failedSaid",
    values: { said: "no route" },
    lists: { detail: [{ key: "session.failure.beforeConnect.exited", values: { tool: "vpn", code: "3" } }] },
  });
});

test("each open adds an active tab; closing the active one activates its neighbour", () => {
  let tabs = opened(NO_TABS, server("a", "A", "a.example"), 1);
  tabs = opened(tabs, server("b", "B"), 2);
  tabs = opened(tabs, server("a", "A"), 3);
  assert.deepEqual(tabs.tabs.map((t) => t.id), [1, 2, 3]);
  assert.equal(tabs.active, 3);
  assert.equal(tabs.tabs[0].host, "a.example");
  assert.deepEqual(tabs.tabs[0].session, { kind: "opening" });
  tabs = { ...tabs, active: 2 };
  tabs = closed(tabs, 2);
  assert.equal(tabs.active, 3, "the one after it");
  tabs = closed(tabs, 3);
  assert.equal(tabs.active, 1, "the one before it");
  assert.deepEqual(closed(tabs, 99), tabs);
});

test("a tab shows its server's environment type by name and tone, guarded or not (SSH-131)", () => {
  const typed = (environment) => ({
    key: { folder: null, id: "web" },
    listing: { kind: "server", name: "Web", description: null, protocol: "ssh", host: "h", environment },
  });
  const builtIn = { kind: "builtIn", id: "prod" };
  const prod = opened(NO_TABS, typed({ kind: "type", id: "prod", name: builtIn, tone: "red", guarded: true }), 1).tabs[0];
  assert.deepEqual(prod.environment, { name: builtIn, tone: "red" });
  assert.deepEqual(prod.guardedType, builtIn);
  // An unguarded type shows the same way: only asking makes a type guarded.
  const written = { kind: "written", text: "Staging" };
  const staging = opened(NO_TABS, typed({ kind: "type", id: "staging", name: written, tone: "red", guarded: false }), 1).tabs[0];
  assert.deepEqual(staging.environment, { name: written, tone: "red" });
  assert.equal(staging.guardedType, null);
  for (const environment of [null, { kind: "unknown", label: "x" }, { kind: "broken", label: "x", problem: "p" }]) {
    assert.equal(opened(NO_TABS, typed(environment), 1).tabs[0].environment, null);
  }
});

test("a tab gets its session once the core opened it, or says why it was refused", () => {
  let tabs = opened(opened(NO_TABS, server("a", "A"), 1), server("b", "B"), 2);
  assert.equal(sessionOf(tabs.tabs[0]), null, "still opening");
  tabs = withSession(tabs, 1, { kind: "open", session: 7 });
  tabs = withSession(tabs, 2, { kind: "refused", message: "no" });
  assert.equal(sessionOf(tabs.tabs[0]), 7);
  assert.equal(sessionOf(tabs.tabs[1]), null);
  assert.deepEqual(tabs.tabs[1].session, { kind: "refused", message: "no" });
});

test("every error's text exists in English and Spanish, with its placeholders", () => {
  const errors = [
    { kind: "internal", command: "c" },
    { kind: "noPersonalFolder" },
    { kind: "notFound" },
    { kind: "notPersonal" },
    { kind: "unreadable", reason: { kind: "stateStopped" } },
    { kind: "notSaved", reason: { kind: "io", file: "f", detail: "d" } },
    { kind: "notDeleted", reason: { kind: "hostLineGone", file: "f", line: 3 } },
    { kind: "notOpened", reason: { kind: "programNotOnPath", program: "p" } },
    { kind: "notTested", reason: { kind: "missingVariables", names: ["a", "b"] } },
    { kind: "invalidSetting", field: "f", reason: { kind: "fontSize", found: 99 } },
    { kind: "keyNotLoaded", reason: { kind: "agentNotHere", agent: "pageant" } },
    { kind: "teamFolderUntrusted", folder: "f" },
    { kind: "teamFolderChanged", folder: "f" },
    { kind: "folderNotOpened", reason: { kind: "notTeamFolder", path: "p" } },
    { kind: "trustNotRecorded", reason: { kind: "folderNotOpen", folder: "f" } },
    { kind: "changedSinceShown", item: "i" },
    { kind: "teamFolderReadOnly", folder: "f" },
    { kind: "transferNotDone", reason: { kind: "passphraseTooShort", min: 12 } },
    { kind: "teamFolderUnreachable", folder: "f" },
  ];
  for (const locale of LOCALES) {
    const path = resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`);
    const texts = flatten(JSON.parse(readFileSync(path, "utf8")));
    for (const error of errors) {
      const { key, values, lists = {} } = errorDetail(error);
      assert.ok(texts[key], `${locale}: ${key}`);
      for (const name of [...Object.keys(values), ...Object.keys(lists)]) {
        assert.ok(texts[key].includes(`{{${name}}}`), `${locale}: ${key} {{${name}}}`);
      }
    }
  }
  // What the system said stays as it came, inside a sentence of ours.
  assert.deepEqual(errorDetail({ kind: "notSaved", reason: { kind: "io", file: "x.toml", detail: "Access is denied." } }).values, {
    file: "x.toml",
    detail: "Access is denied.",
  });
  // A connection test's steps too.
  const steps = [
    [{ kind: "tool", name: "vpn" }, { kind: "reached" }],
    [{ kind: "program", profile: "vpn", program: "vpn-up" }, { kind: "reached" }],
    [{ kind: "proxy", host: "p", port: 1 }, { kind: "reached" }],
    [
      { kind: "hop", number: 1, host: "h", port: 22 },
      { kind: "failed", failure: { kind: "hostKeyRejected", hop: { number: 1, host: "h" } } },
    ],
    [{ kind: "server", host: "s", port: 22 }, { kind: "notTried" }],
  ];
  for (const locale of LOCALES) {
    const path = resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`);
    const texts = flatten(JSON.parse(readFileSync(path, "utf8")));
    for (const [part, outcome] of steps) {
      for (const { key, values, lists = {} } of Object.values(checkStepText({ part, outcome }))) {
        assert.ok(texts[key], `${locale}: ${key}`);
        for (const name of [...Object.keys(values), ...Object.keys(lists)]) {
          assert.ok(texts[key].includes(`{{${name}}}`), `${locale}: ${key} {{${name}}}`);
        }
      }
    }
  }
});

test("a quick connection opens its own tab, is saved into the editor's form, and the tab becomes the saved one", () => {
  const target = { text: "ana@web-1:2222", protocol: "ssh", user: "ana", host: "web-1", port: 2222 };
  let tabs = openedQuick(NO_TABS, target, 9, 1);
  const tab = tabs.tabs[0];
  assert.equal(tabs.active, 1);
  assert.equal(tab.name, "ana@web-1:2222");
  assert.deepEqual(tab.session, { kind: "open", session: 9 });
  assert.equal(tab.quick, target);
  assert.ok(tab.key.id.startsWith("quick:"), "no saved connection's key");
  const form = quickForm(target);
  assert.deepEqual([form.name, form.protocol, form.host, form.port, form.user], ["web-1", "ssh", "web-1", "2222", "ana"]);
  assert.equal(quickForm({ ...target, port: null }).port, "", "the protocol's own port stays unsaid");
  tabs = savedQuick(tabs, 1, { folder: null, id: "web-1" }, "web-1");
  assert.deepEqual(tabs.tabs[0].key, { folder: null, id: "web-1" });
  assert.equal(tabs.tabs[0].quick, null);
  assert.deepEqual(tabs.tabs[0].session, { kind: "open", session: 9 }, "the session goes on");
  const telnet = quickForm({ text: "telnet://sw", protocol: "telnet", user: null, host: "sw", port: null });
  assert.deepEqual([telnet.protocol, telnet.user], ["telnet", ""]);
});

test("the legacy algorithms switch is saved for an SSH server, and never for a Telnet one", () => {
  const on = { ...EMPTY_FORM, host: "old-switch", legacy: "on" };
  assert.equal(fieldsOf(on).ok.legacyAlgorithms, true);
  assert.equal(fieldsOf({ ...on, legacy: "off" }).ok.legacyAlgorithms, false);
  assert.equal(fieldsOf({ ...on, legacy: "default" }).ok.legacyAlgorithms, null);
  assert.equal(fieldsOf({ ...on, protocol: "telnet" }).ok.legacyAlgorithms, null);
  assert.equal(formOf({ ...NOTHING_SAID, legacyAlgorithms: true }).legacy, "on");
  assert.deepEqual([...sectionsSaid({ ...NOTHING_SAID, legacyAlgorithms: true })], ["general", "route"]);
});

test("a server's highlighting rules are its own choice, none, or a folder's and the settings'", () => {
  const saved = (terminalHighlight, rest = {}) => fieldsOf({ ...EMPTY_FORM, host: "h", ...rest, terminalHighlight }).ok.terminalHighlight;
  assert.equal(saved({ kind: "default" }), null);
  assert.deepEqual(saved({ kind: "none" }), []);
  assert.deepEqual(saved({ kind: "chosen", rules: ["warn", "error"] }), ["warn", "error"]);
  assert.deepEqual(saved({ kind: "chosen", rules: ["warn"] }, { protocol: "telnet" }), ["warn"]);
  assert.deepEqual(saved({ kind: "chosen", rules: ["warn"] }, { protocol: "local" }), ["warn"]);
  const read = (terminalHighlight) => formOf({ ...NOTHING_SAID, terminalHighlight }).terminalHighlight;
  assert.deepEqual(read(null), { kind: "default" });
  assert.deepEqual(read([]), { kind: "none" });
  assert.deepEqual(read(["gone", "warn"]), { kind: "chosen", rules: ["gone", "warn"] });
  for (const list of [[], ["warn"]]) {
    assert.deepEqual([...sectionsSaid({ ...NOTHING_SAID, terminalHighlight: list })], ["general", "terminal"]);
  }
});

test("a server's color scheme is saved by its id, and empty leaves a folder's or the default", () => {
  assert.equal(fieldsOf({ ...EMPTY_FORM, host: "h", terminalScheme: " prod-red " }).ok.terminalScheme, "prod-red");
  assert.equal(fieldsOf({ ...EMPTY_FORM, host: "h" }).ok.terminalScheme, null);
  assert.equal(formOf({ ...NOTHING_SAID, terminalScheme: "prod-red" }).terminalScheme, "prod-red");
  assert.deepEqual([...sectionsSaid({ ...NOTHING_SAID, terminalScheme: "prod-red" })], ["general", "terminal"]);
});

test("a server's tools round-trip by name, are checked by row, open their section, and stay on a Telnet server", () => {
  const tools = [
    { name: "rdp", port: 3390, open: true, scheme: null, path: null },
    { name: "browser", port: null, open: false, scheme: "https", path: "/ui?x=1" },
  ];
  const fields = { ...NOTHING_SAID, tools };
  const form = formOf(fields);
  assert.deepEqual(form.tools[1], { name: "browser", port: "", open: false, scheme: "https", path: "/ui?x=1" });
  assert.deepEqual(fieldsOf({ ...form, host: "h" }).ok.tools, tools);
  assert.ok(sectionsSaid(fields).has("tools"));
  assert.ok(!sectionsSaid(NOTHING_SAID).has("tools"));
  for (const bad of [
    { name: "RDP", port: "", open: false, scheme: "", path: "" },
    { name: "rdp", port: "0", open: false, scheme: "", path: "" },
    { name: "browser", port: "", open: false, scheme: "", path: "ui" },
    { name: "browser", port: "", open: false, scheme: "", path: "/a b" },
    { name: "browser", port: "", open: false, scheme: "", path: '/a"b' },
  ]) {
    assert.deepEqual(fieldsOf({ ...form, host: "h", tools: [bad] }).problem, { field: "tool", row: 0 }, JSON.stringify(bad));
  }
  assert.deepEqual(fieldsOf({ ...form, host: "h", protocol: "telnet" }).ok.tools, tools, "a device's web page opens in the browser too");
  assert.deepEqual(fieldsOf({ ...formOf({ ...NOTHING_SAID, tools: [] }), host: "h" }).ok.tools, [], "tools = [] is kept");
  assert.equal(fieldsOf({ ...formOf(NOTHING_SAID), host: "h" }).ok.tools, null);
});

test("a server's forwards round-trip, are checked by row, open their section, and never go on a Telnet server", () => {
  const forwards = [
    { kind: "local", port: 15432, toHost: "db", toPort: 5432, withSession: true },
    { kind: "dynamic", port: 1080, toHost: null, toPort: null, withSession: false },
  ];
  const fields = { ...NOTHING_SAID, forwards };
  const form = formOf(fields);
  assert.deepEqual(form.forwards[1], { kind: "dynamic", port: "1080", toHost: "", toPort: "", withSession: false });
  assert.equal(form.forwards[0].withSession, true, "one that starts with the session says so");
  assert.deepEqual(fieldsOf({ ...form, host: "h" }).ok.forwards, forwards);
  assert.ok(sectionsSaid(fields).has("forwards"));
  assert.ok(!sectionsSaid(NOTHING_SAID).has("forwards"));
  const missing = { ...form, host: "h", forwards: [{ kind: "remote", port: "8080", toHost: "", toPort: "80", withSession: false }] };
  assert.deepEqual(fieldsOf(missing).problem, { field: "forward", row: 0 });
  assert.deepEqual(fieldsOf({ ...form, host: "h", forwards: [{ kind: "local", port: "70000", toHost: "a", toPort: "1", withSession: false }] }).problem, { field: "forward", row: 0 });
  assert.equal(fieldsOf({ ...form, host: "h", protocol: "telnet" }).ok.forwards, null);
  assert.deepEqual(fieldsOf({ ...formOf({ ...NOTHING_SAID, forwards: [] }), host: "h" }).ok.forwards, [], "forwards = [] is kept");
});

test("a save problem shows the tab that holds its field, for each section that can have one (SSH-269)", () => {
  const ssh = { ...EMPTY_FORM, host: "h" };
  const forward = { kind: "local", port: "x", toHost: "a", toPort: "1", withSession: false };
  const tool = { name: "rdp", port: "0", open: false, scheme: "", path: "" };
  const cases = [
    [{ ...EMPTY_FORM, host: " " }, "general"],
    [{ ...ssh, port: "x" }, "general"],
    [{ ...ssh, connectTimeout: "0" }, "route"],
    [{ ...ssh, knock: [{ port: "x", udp: false }] }, "route"],
    [{ ...ssh, knockPause: "10001" }, "route"],
    [{ ...ssh, sessionEnv: [{ name: "1A", value: "v" }] }, "session"],
    [{ ...ssh, keepaliveInterval: "x" }, "session"],
    [{ ...ssh, keepaliveCount: "x" }, "session"],
    [{ ...ssh, filesPort: "65536" }, "files"],
    [{ ...ssh, forwards: [forward] }, "forwards"],
    [{ ...ssh, tools: [tool] }, "tools"],
  ];
  for (const [form, section] of cases) {
    const checked = fieldsOf(form);
    assert.ok("problem" in checked, `${section}: ${JSON.stringify(checked)}`);
    assert.equal(sectionOf(checked.problem), section, JSON.stringify(checked.problem));
    // The tab is there to show: the protocol has that section.
    assert.ok(sectionsFor(form.protocol).includes(section), section);
  }
  // Telnet's problems are in tabs Telnet has.
  const telnet = { ...EMPTY_FORM, protocol: "telnet", host: "h" };
  for (const form of [{ ...telnet, host: "" }, { ...telnet, connectTimeout: "0" }, { ...telnet, keepaliveCount: "x" }]) {
    const checked = fieldsOf(form);
    assert.ok("problem" in checked, JSON.stringify(form));
    assert.ok(sectionsFor("telnet").includes(sectionOf(checked.problem)), JSON.stringify(checked.problem));
  }
});

test("a section a protocol has no fields in has no tab, and the tabs keep the sections' order (SSH-269)", () => {
  assert.deepEqual(sectionsFor("ssh"), SECTIONS);
  assert.deepEqual(sectionsFor("telnet"), ["general", "route", "terminal", "session", "tools"]);
  assert.deepEqual(sectionsFor("local"), ["general", "terminal", "tools"]);
  for (const protocol of ["ssh", "telnet", "local"]) {
    const tabs = sectionsFor(protocol);
    assert.equal(tabs[0], "general", protocol);
    assert.deepEqual(tabs, SECTIONS.filter((section) => tabs.includes(section)), protocol);
  }
});
