// The keys and agents page's logic (src/keysPage.ts, SSH-135): what each key and agent says, in
// both languages, and which agents a key may be loaded into.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import {
  agentName,
  agentStatus,
  installQuestions,
  installTargets,
  isPpk,
  keyActions,
  keyFileText,
  keyUseText,
  loadableInto,
  noAgentHelp,
  openSshPathFor,
  passphraseProblem,
  validVariableName,
} from "../src/keysPage.ts";
import { PROD_NAME, typeNameIn } from "./texts.mjs";

const read = { kind: "read", algorithm: "ssh-ed25519", fingerprint: "SHA256:abc" };
const KEYS = [
  { path: "/k/a", file: read, servers: ["Web", "Db"], default: false, unlocked: true, inAgents: ["openSsh"] },
  { path: "/k/b", file: { kind: "missing" }, servers: [], default: true, unlocked: false, inAgents: [] },
  { path: "/k/c", file: { kind: "unreadable" }, servers: [], default: false, unlocked: false, inAgents: [] },
];
const AGENTS = [
  { kind: "openSsh", state: { state: "answering", keys: [{ algorithm: "ssh-ed25519", fingerprint: "SHA256:abc", comment: "", certificate: false }] } },
  { kind: "pageant", state: { state: "notRunning", why: "it does not answer" } },
  { kind: "sshAgent", state: { state: "failed", message: "broken pipe" } },
];

test("every text of the page exists in English and Spanish, with its placeholders", () => {
  const shown = [
    ...KEYS.flatMap((key) => [keyFileText(key), keyUseText(key)]),
    ...AGENTS.flatMap((agent) => [agentName(agent.kind), agentStatus(agent)]),
    noAgentHelp([AGENTS[1]]),
    noAgentHelp([AGENTS[2]]),
  ];
  const fixed = ["keysTitle", "none", "inAgent", "unlocked", "lock", "locked", "load", "loadTitle", "loadBody", "loadConfirm", "loaded", "notLoaded", "agentsTitle", "agentKey", "refresh", "couldNotRead"];
  for (const locale of LOCALES) {
    const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
    for (const part of shown) {
      assert.ok(texts[part.key], `${locale}: ${part.key}`);
      for (const name of Object.keys(part.values)) assert.ok(texts[part.key].includes(`{{${name}}}`), `${locale}: ${part.key} {{${name}}}`);
    }
    for (const key of fixed) assert.ok(texts[`keys.${key}`], `${locale}: keys.${key}`);
    assert.ok(texts["settings.keys"], `${locale}: settings.keys`);
  }
});

test("a key says who uses it: its servers, the default keys, or nobody", () => {
  assert.deepEqual(keyUseText(KEYS[0]).values, { names: "Web, Db" });
  assert.equal(keyUseText(KEYS[1]).key, "keys.default");
  assert.equal(keyUseText(KEYS[2]).key, "keys.unused");
});

test("a key is loaded only into an agent that answers and does not hold it, and never when its file is missing", () => {
  const pageant = { kind: "pageant", state: { state: "answering", keys: [] } };
  assert.deepEqual(loadableInto(KEYS[0], [...AGENTS, pageant]), ["pageant"]);
  assert.deepEqual(loadableInto(KEYS[1], [pageant]), []);
  assert.deepEqual(loadableInto(KEYS[2], [pageant]), ["pageant"]);
  assert.deepEqual(loadableInto(KEYS[2], AGENTS), ["openSsh"]);
  assert.deepEqual(loadableInto(KEYS[2], AGENTS.slice(1)), []);
});

test("with no agent answering the page says how to start the system's own, for this system", () => {
  assert.equal(noAgentHelp(AGENTS), null);
  assert.equal(noAgentHelp([AGENTS[1]])?.key, "keys.noAgentWindows");
  assert.equal(noAgentHelp([AGENTS[2]])?.key, "keys.noAgentUnix");
});

// SSH-164: making, changing, converting and installing a key.
const server = (id, user, environment = null, protocol = "ssh") => ({
  key: { folder: null, id },
  listing: { kind: "server", name: id.toUpperCase(), description: null, tags: [], protocol, host: `${id}.example`, user, environment },
});
const PROD = { kind: "type", id: "prod", name: PROD_NAME, tone: "red", guarded: true };
const english = typeNameIn("en");
const DEV = { kind: "type", id: "dev", name: { kind: "builtIn", id: "dev" }, tone: "green", guarded: false };

test("the texts of making, changing, converting and installing a key exist in both languages", () => {
  const shown = [
    passphraseProblem("", "", false),
    passphraseProblem("a", "b", false),
    ...installQuestions("/k/a", server("web", "ana", PROD), english),
    ...installQuestions("/k/a", server("web", null), english),
  ];
  const fixed = [
    "generate", "generateTitle", "generatePath", "generateComment", "generateConfirm", "generated",
    "passphrase", "passphraseAgain", "noPassphrase", "noPassphraseHelp",
    "copyPublic", "copied", "publicLine",
    "changePassphrase", "changeTitle", "currentPassphrase", "currentPassphraseHelp", "newPassphrase", "changeConfirm", "changed",
    "saveAsOpenSsh", "saveAsTitle", "saveAsPath", "saveAsConfirm", "savedAs",
    "install", "installTitle", "installServer", "installNoServers", "installConfirm", "installGuardedConfirm", "installed", "installedAlready",
    "variable", "variableHelp", "variableSave", "variableSaved", "variableInvalid", "done", "notChanged",
  ];
  for (const locale of LOCALES) {
    const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
    for (const part of shown) {
      assert.ok(texts[part.key], `${locale}: ${part.key}`);
      for (const name of Object.keys(part.values)) assert.ok(texts[part.key].includes(`{{${name}}}`), `${locale}: ${part.key} {{${name}}}`);
    }
    for (const key of fixed) assert.ok(texts[`keys.${key}`], `${locale}: keys.${key}`);
  }
});

test("installing on a guarded environment asks a second time, naming it; elsewhere once", () => {
  const guarded = installQuestions("/k/id_ed25519", server("db", "root", PROD), english);
  assert.equal(guarded.length, 2);
  assert.deepEqual(guarded[0].values, { file: "/k/id_ed25519", server: "DB", account: "root" });
  assert.deepEqual(guarded[1], { key: "keys.installAskGuarded", values: { server: "DB", environment: "Production" } });
  assert.equal(
    installQuestions("/k/id_ed25519", server("db", "root", PROD), typeNameIn("es"))[1].values.environment,
    "Producción",
    "named in the interface's language",
  );
  assert.equal(installQuestions("/k/a", server("dev", "ana", DEV), english).length, 1, "an environment that is not guarded asks once");
  assert.equal(installQuestions("/k/a", server("web", null), english)[0].key, "keys.installAskNoUser");
});

test("only SSH servers that load are offered to install a key on, by name", () => {
  const tree = {
    connections: [server("zeta", "a"), server("telnet", "a", null, "telnet"), { key: { folder: null, id: "bad" }, listing: { kind: "broken", problem: "x" } }, server("alpha", "a")],
    folders: [],
    teams: [],
  };
  assert.deepEqual(installTargets(tree, "en").map((item) => item.key.id), ["alpha", "zeta"]);
});

test("each key offers what its file allows: a .ppk is saved as OpenSSH, never changed in place", () => {
  assert.deepEqual(keyActions(KEYS[0]), { copy: true, changePassphrase: true, saveAsOpenSsh: false, install: true });
  assert.deepEqual(keyActions({ ...KEYS[0], path: "C:\keys\work.PPK" }), { copy: true, changePassphrase: false, saveAsOpenSsh: true, install: true });
  assert.deepEqual(keyActions(KEYS[1]), { copy: false, changePassphrase: false, saveAsOpenSsh: false, install: false });
  assert.ok(isPpk("a.ppk ") && !isPpk("a.ppk.bak"));
  assert.equal(openSshPathFor("C:\keys\work.ppk"), "C:\keys\work");
  assert.equal(openSshPathFor("/k/.ppk"), "/k/.ppk_openssh");
});

test("a new passphrase is typed twice the same, unless the key is to have none", () => {
  assert.equal(passphraseProblem("", "", true), null);
  assert.equal(passphraseProblem("", "", false)?.key, "keys.passphraseEmpty");
  assert.equal(passphraseProblem("s3cret", "s3cret ", false)?.key, "keys.passphraseMismatch");
  assert.equal(passphraseProblem("s3cret", "s3cret", false), null);
  assert.ok(validVariableName("deploy_key") && validVariableName("work.key") && !validVariableName("1key") && !validVariableName("a b") && !validVariableName(""));
});

// No password field of the page is a controlled input: its text would be in React state, kept
// until the component goes, and seen by React's tools (SSH-223). Each one is read when its form
// is submitted, then emptied (`takeField` in KeyActions.tsx, the same in PromptDialog.tsx).
test("no password field of the page keeps its text in React state", () => {
  const dir = resolve(import.meta.dirname, "../src/components");
  const found = [];
  for (const name of readdirSync(dir).filter((file) => file.endsWith(".tsx"))) {
    const source = readFileSync(resolve(dir, name), "utf8");
    for (const element of source.match(/<input\b[^>]*>/gs) ?? []) {
      if (/type="password"/.test(element) && /\bvalue=\{/.test(element)) found.push(`${name}: ${element.replace(/\s+/g, " ")}`);
    }
  }
  assert.deepEqual(found, []);
  // The scan sees the fields it is meant to see.
  const keyActions = readFileSync(resolve(dir, "KeyActions.tsx"), "utf8");
  assert.ok((keyActions.match(/type="password"/g) ?? []).length >= 4);
});
