// External tools' page logic (SSH-128, ADR-018): a tool's name and why it cannot start, a
// started tool's state, the palette's entries for the servers' tools, and the person's own
// tools as Settings' Tools types them, in both languages.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import {
  EMPTY_OWN_TOOL,
  isToolRunning,
  openerOf,
  ownToolRowOf,
  ownToolsOf,
  PALETTE_TOOLS,
  paletteEntries,
  setupText,
  takesWebPage,
  toolName,
  toolOfForward,
  toolStateText,
  toolsOf,
} from "../src/tools.ts";

const READY = { kind: "ready" };
const server = (id, tools, name = id) => ({
  key: { folder: null, id },
  listing: { kind: "server", name, description: null, tags: [], protocol: "ssh", host: `${id}.lab`, user: null, environment: null, tools },
});
const tool = (name, extra = {}) => ({ name, opens: false, builtIn: ["rdp", "vnc", "browser"].includes(name), setup: READY, ...extra });
const WIN = server("win", [tool("vnc"), tool("rdp", { opens: true })], "Win 1");
const WEB = server("web", [tool("browser"), tool("winbox", { setup: { kind: "notSetUp" } })]);
const BROKEN = { key: { folder: null, id: "broken" }, listing: { kind: "broken", problem: {} } };
const run = (id, state, name = "rdp") => ({ id, key: { folder: null, id: "win" }, tool: name, state });
const RUNS = [
  run(1, { kind: "starting" }),
  run(2, { kind: "running", forward: 7 }),
  run(3, { kind: "running", forward: null }, "winbox"),
  run(4, { kind: "ended", code: null }),
  run(5, { kind: "ended", code: 2 }),
  run(6, { kind: "failed", message: "mstsc.exe could not start" }),
];
const FORWARDS = [
  { id: 7, owner: { kind: "connection", key: { folder: null, id: "win" } }, forward: { via: "server", forward: { kind: "local", port: 51234, toHost: "win.lab", toPort: 3389 } }, state: { kind: "listening", port: 51234 } },
];

test("every tool's name, problem and state is a sentence in English and Spanish, with its values", () => {
  const shown = [
    ...["rdp", "vnc", "browser"].map((name) => toolName(name, true)),
    toolName("winbox", false),
    setupText({ kind: "notSetUp" }),
    setupText({ kind: "programMissing", program: "vncviewer.exe" }),
    ...RUNS.map((r) => toolStateText(r, FORWARDS)),
  ];
  const fixed = ["title", "help", "inherited", "tool", "port", "scheme", "path", "invalid", "add", "remove", "opens", "opensTerminal", "opensHelp", "withProblem", "openIn", "opensIn", "paletteEntry", "started", "runLabel", "stop", "forwardFor", "loading", "intro", "boundary", "fileProblem", "ownTitle", "ownNumber", "noneOwn", "name", "nameInvalid", "duplicate", "program", "programHelp", "programRequired", "timeLimit", "timeLimitInvalid", "args", "argsHelp", "addOwn", "removeOwn", "save", "all", "whoseApp", "whoseOwn", "ready"];
  for (const locale of LOCALES) {
    const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
    for (const part of shown) {
      assert.ok(texts[part.key], `${locale}: ${part.key}`);
      for (const name of Object.keys(part.values)) assert.ok(texts[part.key].includes(`{{${name}}}`), `${locale}: ${part.key} {{${name}}}`);
    }
    for (const key of fixed) assert.ok(texts[`tools.${key}`], `${locale}: tools.${key}`);
    for (const key of ["startTool", "changeTool", "readTools", "saveTools"]) assert.ok(texts[`errors.actions.${key}`], `${locale}: ${key}`);
    assert.ok(texts["settings.tools"], `${locale}: settings.tools`);
  }
});

test("the app's tools are named in the person's language, a person's tool as written, even one that takes an app's name", () => {
  assert.deepEqual(toolName("rdp", true), { key: "tools.builtIn.rdp", values: {} });
  assert.deepEqual(toolName("rdp", false), { key: "tools.own", values: { name: "rdp" } });
  assert.deepEqual(toolName("winbox", true), { key: "tools.own", values: { name: "winbox" } });
});

test("a tool that cannot start says what is missing; one that can says nothing", () => {
  assert.equal(setupText(READY), null);
  assert.equal(setupText({ kind: "notSetUp" }).key, "tools.setup.notSetUp");
  assert.deepEqual(setupText({ kind: "programMissing", program: "xfreerdp" }).values, { program: "xfreerdp" });
});

test("a server's tools and the one that opens instead of a terminal; none for a file that does not load", () => {
  assert.equal(openerOf(WIN).name, "rdp");
  assert.equal(openerOf(WEB), null);
  assert.deepEqual(toolsOf(BROKEN), []);
  assert.equal(openerOf(BROKEN), null);
});

test("a started tool's state names the forward that carries it, the core's reason as it is", () => {
  assert.deepEqual(toolStateText(RUNS[1], FORWARDS), { key: "tools.state.runningThrough", values: { port: "51234" } });
  assert.equal(toolStateText(RUNS[1], []).key, "tools.state.running", "a forward not listed yet");
  assert.equal(toolStateText(RUNS[3], FORWARDS).key, "tools.state.ended");
  assert.deepEqual(toolStateText(RUNS[4], FORWARDS).values, { code: "2" });
  assert.deepEqual(toolStateText(RUNS[5], FORWARDS).values, { message: "mstsc.exe could not start" });
  assert.deepEqual(RUNS.map(isToolRunning), [true, true, true, false, false, false]);
  assert.equal(toolOfForward(FORWARDS[0], RUNS).id, 2);
  assert.equal(toolOfForward({ ...FORWARDS[0], id: 8 }, RUNS), null);
});

test("the palette lists a server's tools only once something is typed, matching every word, and at most a page of them", () => {
  const name = (connection) => connection.listing.name;
  const shown = (t) => ({ rdp: "Remote Desktop", vnc: "VNC", browser: "Browser" })[t.name] ?? t.name;
  assert.deepEqual(paletteEntries([WIN, WEB, BROKEN], "", name, shown), []);
  assert.deepEqual(paletteEntries([WIN, WEB], "win remote", name, shown).map((e) => `${e.key.id}:${e.tool.name}`), ["win:rdp"]);
  assert.deepEqual(paletteEntries([WIN, WEB], "web", name, shown).map((e) => e.tool.name), ["browser", "winbox"], "one not set up is listed too");
  assert.deepEqual(paletteEntries([WIN, WEB], "rdp", name, shown).map((e) => e.tool.name), ["rdp"], "by its own name too");
  const many = Array.from({ length: 30 }, (_, i) => server(`s${i}`, [tool("rdp")]));
  assert.equal(paletteEntries(many, "rdp", name, shown).length, PALETTE_TOOLS);
});

test("Settings' Tools: one argument per line, numbers checked, a name once, and what the file says comes back as typed", () => {
  const item = { name: "winbox", program: "C:/Tools/winbox.exe", args: ["{host}:{port}", "--title", "{name} [{tags}]"], port: 8291, timeLimit: null };
  const row = ownToolRowOf(item);
  assert.equal(row.args, "{host}:{port}\n--title\n{name} [{tags}]");
  assert.deepEqual(ownToolsOf([row]).ok, [item]);
  assert.deepEqual(ownToolsOf([{ ...row, args: "a\r\n\r\nb c\n" }]).ok[0].args, ["a", "b c"], "a line is one argument, spaces and all");
  for (const [bad, field] of [
    [{ ...row, name: "Win Box" }, "name"],
    [{ ...row, program: " " }, "program"],
    [{ ...row, port: "70000" }, "port"],
    [{ ...row, timeLimit: "0" }, "timeLimit"],
  ]) {
    assert.deepEqual(ownToolsOf([bad]).problem, { row: 0, field });
  }
  assert.deepEqual(ownToolsOf([row, row]).problem, { row: 1, field: "duplicate" });
  assert.deepEqual(ownToolsOf([EMPTY_OWN_TOOL]).problem, { row: 0, field: "name" });
  assert.ok(takesWebPage(["url.dll,FileProtocolHandler", "{scheme}://{host}:{port}{path}"]));
  assert.ok(!takesWebPage(["/v:{host}:{port}"]));
});
