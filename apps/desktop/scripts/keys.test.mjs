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
  CURVES,
  curveName,
  DEFAULT_CHOICE,
  DEFAULT_FORMATS,
  formatsFor,
  formatsProblem,
  HYBRID_AGENTS,
  installQuestions,
  installTargets,
  isHybrid,
  isPpk,
  KEY_TYPES,
  keyActions,
  keyFilesFor,
  keyFileStem,
  keyFileText,
  keyKindOf,
  keyTypeOf,
  keyTypeTexts,
  keyUseText,
  loadableInto,
  loadedActions,
  newPassphraseProblem,
  noAgentHelp,
  offersPpk,
  openSshPathFor,
  passphraseProblem,
  pathAfterTypeChange,
  ppkPathFor,
  publicPathFor,
  settingOf,
  validVariableName,
} from "../src/keysPage.ts";
import { PROD_NAME, typeNameIn } from "./texts.mjs";

const read = { kind: "read", algorithm: "ssh-ed25519", fingerprint: "SHA256:abc", keyType: "Ed25519", hybrid: false };
const hybridRead = { kind: "read", algorithm: "ssh-mldsa44-ed25519", fingerprint: "SHA256:pq", keyType: "ML-DSA-44 + Ed25519", hybrid: true };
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
    HYBRID_AGENTS,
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
    for (const element of source.match(/<input\b(?:[^>{]|\{[^}]*\})*>/gs) ?? []) {
      // A password field, written as such or shown and hidden by an eye (`type={shown ? … : "password"}`).
      const password = /type="password"/.test(element) || /type=\{[^}]*"password"[^}]*\}/.test(element);
      if (password && /\bvalue=\{/.test(element)) found.push(`${name}: ${element.replace(/\s+/g, " ")}`);
    }
  }
  assert.deepEqual(found, []);
  // The scan sees the fields it is meant to see.
  const keyActions = readFileSync(resolve(dir, "KeyActions.tsx"), "utf8");
  assert.ok((keyActions.match(/type="password"/g) ?? []).length >= 4);
  assert.ok((keyActions.match(/type=\{shown \? "text" : "password"\}/g) ?? []).length >= 2, "the generator's two fields, with their eye");
  assert.ok(!/<input\b(?:[^>{]|\{[^}]*\})*type=\{shown[^>]*value=\{/s.test(keyActions), "the eye's fields are not controlled either");
});

// ------------------------------------------------------------------- the key generator (SSH-265)

test("the generator offers Ed25519 first and by default, the post-quantum hybrid key beside it, ECDSA on three curves, and RSA at 3072 bits by default", () => {
  assert.deepEqual([...KEY_TYPES], ["ed25519", "mldsa44Ed25519", "ecdsa", "rsa"]);
  assert.deepEqual(keyKindOf({ ...DEFAULT_CHOICE, type: "mldsa44Ed25519" }), { kind: "mldsa44Ed25519" });
  assert.deepEqual(DEFAULT_CHOICE, { type: "ed25519", curve: "p256", bits: 3072 });
  assert.deepEqual([...CURVES], ["p256", "p384", "p521"]);
  assert.deepEqual(CURVES.map(curveName), ["P-256", "P-384", "P-521"]);
  assert.deepEqual(keyKindOf(DEFAULT_CHOICE), { kind: "ed25519" });
  assert.deepEqual(keyKindOf({ ...DEFAULT_CHOICE, type: "ecdsa", curve: "p384" }), { kind: "ecdsa", curve: "p384" });
  assert.deepEqual(keyKindOf({ ...DEFAULT_CHOICE, type: "rsa" }), { kind: "rsa", bits: 3072 });
  assert.deepEqual(keyKindOf({ ...DEFAULT_CHOICE, type: "rsa", bits: 4096 }), { kind: "rsa", bits: 4096 });
});

test("a new key's file is proposed by its type, and proposed again only while the person has not typed one", () => {
  assert.deepEqual(KEY_TYPES.map(keyFileStem), ["id_ed25519", "id_mldsa44_ed25519", "id_ecdsa", "id_rsa"]);
  assert.equal(pathAfterTypeChange("~/.ssh/id_ed25519", "~/.ssh/id_ed25519", "~/.ssh/id_rsa"), "~/.ssh/id_rsa");
  assert.equal(pathAfterTypeChange("", "~/.ssh/id_ed25519", "~/.ssh/id_rsa"), "~/.ssh/id_rsa", "an emptied field takes the new one");
  assert.equal(pathAfterTypeChange("~/.ssh/deploy", "~/.ssh/id_ed25519", "~/.ssh/id_rsa"), "~/.ssh/deploy", "never over what the person typed");
});

test("the private key and its OpenSSH public line are saved by default, and a key with no private file is refused", () => {
  assert.deepEqual(DEFAULT_FORMATS, { openssh: true, ppk: false, publicOpenssh: true, publicRfc4716: false });
  assert.deepEqual(keyFilesFor(" ~/.ssh/id_ecdsa ", DEFAULT_FORMATS), ["~/.ssh/id_ecdsa", "~/.ssh/id_ecdsa.pub"]);
  const all = { openssh: true, ppk: true, publicOpenssh: true, publicRfc4716: true };
  assert.deepEqual(keyFilesFor("/k/id", all), ["/k/id", "/k/id.ppk", "/k/id.pub", "/k/id.rfc4716.pub"]);
  assert.equal(formatsProblem(DEFAULT_FORMATS), null);
  assert.equal(formatsProblem({ ...all, openssh: false }), null, "PuTTY alone is a private file");
  assert.equal(formatsProblem({ openssh: false, ppk: false, publicOpenssh: true, publicRfc4716: true })?.key, "keys.formatsNoPrivate");
});

test("generating is refused while the two passphrases differ, and none needs to be confirmed", () => {
  assert.equal(newPassphraseProblem("", "", false)?.key, "keys.noPassphraseConfirmNeeded");
  assert.equal(newPassphraseProblem("", "", true), null);
  assert.equal(newPassphraseProblem("s3cret", "s3cre", true)?.key, "keys.passphraseMismatch", "confirming none does not let two different ones through");
  assert.equal(newPassphraseProblem("s3cret", "", false)?.key, "keys.passphraseMismatch");
  assert.equal(newPassphraseProblem("s3cret", "s3cret", false), null);
});

test("an advanced setting is a whole number within its range; PuTTY's passes may be left to PuTTY's rule", () => {
  assert.deepEqual(settingOf(" 16 ", 1, 1024, false), { ok: true, value: 16 });
  assert.deepEqual(settingOf("", 1, 1024, true), { ok: true, value: null });
  for (const typed of ["", "0", "1025", "1.5", "-3", "16k", "1e3"]) {
    const setting = settingOf(typed, 1, 1024, false);
    assert.equal(setting.ok, false, typed);
    if (!setting.ok) assert.deepEqual(setting.problem, { key: "keys.settingNumber", values: { min: "1", max: "1024" } });
  }
});

test("saving a loaded key proposes a file beside it, by format, and offers what its format allows", () => {
  assert.equal(ppkPathFor(" ~/.ssh/id_rsa "), "~/.ssh/id_rsa.ppk");
  assert.equal(ppkPathFor("C:/keys/work.PPK"), "C:/keys/work_converted.ppk", "never the file itself");
  assert.equal(publicPathFor("~/.ssh/id_rsa", "openSsh"), "~/.ssh/id_rsa.pub");
  assert.equal(publicPathFor("C:/keys/work.ppk", "rfc4716"), "C:/keys/work.rfc4716.pub");
  assert.deepEqual(loadedActions("openSsh", false), { changeComment: true, changePassphrase: true, saveAsOpenSsh: false, saveAsPpk: true });
  assert.deepEqual(loadedActions("ppk", false), { changeComment: true, changePassphrase: true, saveAsOpenSsh: true, saveAsPpk: false });
  assert.deepEqual(loadedActions("other", false), { changeComment: false, changePassphrase: false, saveAsOpenSsh: true, saveAsPpk: true });
  assert.deepEqual(loadedActions("openSsh", true), { changeComment: true, changePassphrase: true, saveAsOpenSsh: false, saveAsPpk: false }, "PuTTY has no hybrid key");
});

test("the keys list shows each readable key's type and size", () => {
  assert.equal(keyTypeOf(KEYS[0]), "Ed25519");
  assert.equal(keyTypeOf({ ...KEYS[0], file: { ...read, keyType: "ECDSA P-384" } }), "ECDSA P-384");
  assert.equal(keyTypeOf(KEYS[1]), null);
  assert.equal(keyTypeOf(KEYS[2]), null);
});

test("the generator's and the key view's texts exist in both languages, with their placeholders", () => {
  const shown = [
    ...KEY_TYPES.flatMap((type) => [keyTypeTexts(type).name, keyTypeTexts(type).help]),
    formatsProblem({ openssh: false, ppk: false, publicOpenssh: false, publicRfc4716: false }),
    newPassphraseProblem("", "", false),
    newPassphraseProblem("a", "b", false),
    settingOf("x", 1, 2, false).problem,
  ];
  const fixed = {
    loadFile: [], loadFileTitle: [], loadFilePath: [], loadFilePassphraseHelp: [], loadFileConfirm: [], loadFileDone: ["file"],
    browse: [], showPassphrase: [], hidePassphrase: [], typeLabel: [], curveLabel: [], bitsLabel: [], bits: ["bits"],
    noPassphraseWarning: [], noPassphraseConfirm: [], formatsLabel: [], formatOpenSsh: [], formatPpk: [],
    formatPublicOpenSsh: [], formatPublicRfc4716: [], filesWritten: ["files"], advanced: [],
    bcryptRounds: [], bcryptRoundsHelp: ["rounds"], argon2Memory: [], argon2MemoryHelp: ["memory"],
    argon2Passes: [], argon2PassesHelp: [], argon2PassesAuto: [], argon2Parallelism: [], argon2ParallelismHelp: ["lanes"],
    generating: [], generatedFiles: ["files"], commentLabel: [], noComment: [], sha256Label: [], md5Label: [], randomartLabel: [],
    savePublic: [], savePublicTitle: [], publicFormatLabel: [], publicFormatOpenSsh: [], publicFormatRfc4716: [], publicSaved: ["file"],
    changeComment: [], changeCommentTitle: [], changeCommentConfirm: [], commentChanged: ["file"], saveAsPpk: [], saveAsPpkTitle: [],
  };
  for (const locale of LOCALES) {
    const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
    for (const part of shown) {
      assert.ok(texts[part.key], `${locale}: ${part.key}`);
      for (const name of Object.keys(part.values)) assert.ok(texts[part.key].includes(`{{${name}}}`), `${locale}: ${part.key} {{${name}}}`);
    }
    for (const [key, values] of Object.entries(fixed)) {
      assert.ok(texts[`keys.${key}`], `${locale}: keys.${key}`);
      for (const name of values) assert.ok(texts[`keys.${key}`].includes(`{{${name}}}`), `${locale}: keys.${key} {{${name}}}`);
    }
    for (const setting of ["bcryptRounds", "argon2Memory", "argon2Passes", "argon2Parallelism"]) {
      assert.ok(texts[`errors.reason.kdfSetting.${setting}`], `${locale}: errors.reason.kdfSetting.${setting}`);
    }
  }
});

// ---------------------------------------------------------- post-quantum hybrid keys (SSH-220)

test("a hybrid key is never saved as PuTTY's .ppk, whatever was ticked", () => {
  assert.deepEqual(KEY_TYPES.filter((type) => !offersPpk(type)), ["mldsa44Ed25519"]);
  const all = { openssh: true, ppk: true, publicOpenssh: true, publicRfc4716: true };
  assert.deepEqual(formatsFor("mldsa44Ed25519", all), { ...all, ppk: false });
  assert.deepEqual(formatsFor("ed25519", all), all);
  assert.equal(formatsProblem(formatsFor("mldsa44Ed25519", { ...all, openssh: false }))?.key, "keys.formatsNoPrivate", "a .ppk alone saves no hybrid key");
  assert.deepEqual(keyFilesFor("/k/id", formatsFor("mldsa44Ed25519", all)), ["/k/id", "/k/id.pub", "/k/id.rfc4716.pub"]);
});

test("a hybrid key is never offered to Pageant, and says why", () => {
  const pageant = { kind: "pageant", state: { state: "answering", keys: [] } };
  const openSsh = { kind: "openSsh", state: { state: "answering", keys: [] } };
  const hybrid = { path: "/k/pq", file: hybridRead, servers: [], default: false, unlocked: false, inAgents: [] };
  assert.equal(isHybrid(hybrid), true);
  assert.equal(isHybrid(KEYS[0]), false);
  assert.equal(isHybrid(KEYS[1]), false);
  assert.deepEqual(loadableInto(hybrid, [openSsh, pageant]), ["openSsh"]);
  assert.deepEqual(loadableInto(hybrid, [pageant]), []);
  assert.deepEqual(loadableInto({ ...hybrid, file: read }, [openSsh, pageant]), ["openSsh", "pageant"]);
  for (const locale of LOCALES) {
    const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
    for (const name of ["Pageant", "KeePassXC"]) assert.ok(texts[HYBRID_AGENTS.key].includes(name), `${locale}: ${name}`);
    const help = texts["keys.type.mldsa44Ed25519Help"];
    for (const name of ["OpenSSH 10.6", "Bitvise 9.67", "Go", "Dropbear", "libssh", "PuTTY", "Pageant", "KeePassXC"]) {
      assert.ok(help.includes(name), `${locale}: the hybrid key's help names ${name}`);
    }
  }
});
