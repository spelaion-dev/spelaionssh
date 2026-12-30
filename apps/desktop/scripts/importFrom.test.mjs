// The imports' page logic (SSH-167, SSH-70): each source's own texts, the preview and the
// report, in both languages.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import { errorDetail } from "../src/connections.ts";
import { IMPORT_SOURCES, noteReasonText, noteText, previewSummary, serverText, sourceKey, writtenTexts } from "../src/importFrom.ts";
import { idProblemSaid } from "../src/reasons.ts";
import { sayText } from "../src/sessionState.ts";

const PREVIEW = {
  file: "/home/ana/.ssh/config",
  folder: "openssh",
  servers: [
    { id: "openssh/web", alias: "web", line: 5, host: "w.example", user: "ana", port: 2222, profile: "openssh/bastion" },
    { id: "openssh/db", alias: "db", line: 12, host: "db.example", user: null, port: null, profile: null },
    // From PuTTY's folder of sessions: no line to name.
    { id: "putty/app", alias: "app", line: null, host: "app.example", user: "ana", port: null, profile: "putty/via-http-proxy" },
    { id: "putty/web", alias: "web", line: null, host: "web.example", user: null, port: null, profile: null },
  ],
  profiles: [{ name: "openssh/bastion", hops: ["b.example"] }],
  notes: [
    { line: 9, host: "web", reason: { kind: "noField", written: "Compression yes", block: { kind: "host", patterns: "web" } } },
    { line: 20, host: null, reason: { kind: "matchBlock" } },
    { line: null, host: "db", reason: { kind: "telnetUser" } },
    { line: null, host: null, reason: { kind: "nodeContents" } },
  ],
};
const DONE = {
  folder: "putty",
  written: ["/p/servers/putty/web.toml"],
  kept: ["/p/servers/putty/db.toml"],
  failed: [
    { path: "/p/servers/putty/app.toml", error: { kind: "notSaved", reason: { kind: "importProfileNotWritten", profile: "putty/via-socks-x" } } },
    { path: "/p/x.toml", error: { kind: "refused", reason: { kind: "invalidId", id: "putty/con", problem: "reserved" } } },
  ],
  cleared: [{ id: "putty/web", agents: true, password: "removed" }],
  passwordsLeft: ["~/tunnel/putty/via-proxy/proxy/password"],
};

/** A `t` of one language, as i18next fills `{{placeholders}}`; a missing key or value fails. */
function translator(locale) {
  const all = texts(locale);
  return (key, values = {}) => {
    const text = all[key.replace(/^shell:/, "")];
    assert.ok(text, `${locale}: ${key}`);
    return text.replace(/\{\{(\w+)\}\}/g, (_, name) => {
      assert.ok(name in values, `${locale}: ${key} has no value for {{${name}}}`);
      return String(values[name]);
    });
  };
}

const bindings = readFileSync(resolve(import.meta.dirname, "../src/bindings.ts"), "utf8");

/** The kinds a union of the bindings names, so a new one with no example here fails. */
function kindsOf(type) {
  const start = bindings.indexOf(`export type ${type} =`);
  assert.ok(start >= 0, type);
  const end = bindings.indexOf("\nexport type", start + 1);
  const body = bindings.slice(start, end).replace(/\/\*[\s\S]*?\*\//g, "");
  return new Set([...body.matchAll(/kind: "(\w+)"/g)].map((match) => match[1]));
}

/** The names of a union of plain strings, such as `"a" | "b"`. */
function namesOf(type) {
  const start = bindings.indexOf(`export type ${type} =`);
  assert.ok(start >= 0, type);
  const line = bindings.slice(start, bindings.indexOf("\n", start));
  return new Set([...line.matchAll(/"(\w+)"/g)].map((match) => match[1]));
}

const PROXIES = [
  { kind: "telnet" },
  { kind: "localCommand", command: "plink -nc %host:%port gw" },
  { kind: "sshCommand" },
  { kind: "unknownMethod", number: 9 },
  { kind: "unknownType", written: "SOCKS 6" },
  { kind: "noHost" },
  { kind: "sshProxyNoHost" },
  { kind: "sessionNoHost", session: "gw session" },
  { kind: "sessionNotSsh", session: "console session", protocol: "telnet" },
  { kind: "jumpServerNoHost" },
  { kind: "circle", session: "loop session" },
  { kind: "tooManyJumps", most: 16 },
];
const FORWARDS = [
  { kind: "notAForward" },
  { kind: "listensOn", address: "0.0.0.0" },
  { kind: "notAPort", port: "80x" },
  { kind: "notHostPort", destination: "db" },
  { kind: "noHost", destination: ":5432" },
];
const JUMPS = [
  { kind: "notAJump", spec: "b@" },
  { kind: "circle", name: "loop.example" },
  { kind: "proxyCommand", name: "old.example" },
];
const SETTINGS = ["remoteCommand", "compression", "tcpKeepalives", "localUserName", "userNameFromEnvironment", "manualHostKeys", "proxyExcludeList", "proxyLocalhost", "proxyDns", "noShell", "noPty", "gssapi", "sshVersion"];
const PATHS = ["environmentVariable", "token"];

/** Every reason of the report (SSH-248), and the values its line must keep as the source wrote
 *  them. */
const REASONS = [
  [{ kind: "quoteNotClosed" }, []],
  [{ kind: "matchBlock" }, []],
  [{ kind: "include", files: "~/.ssh/config.d/*" }, ["~/.ssh/config.d/*"]],
  [{ kind: "hostNameToken", value: "%r.example" }, ["%r.example"]],
  [{ kind: "userToken", value: "%u-ops" }, ["%u-ops"]],
  [{ kind: "identityAgent", value: "~/.1password/agent.sock" }, ["~/.1password/agent.sock"]],
  [{ kind: "onlyFirst", keyword: "IdentityFile", value: "~/.ssh/id_other" }, ["IdentityFile", "~/.ssh/id_other"]],
  ...PATHS.map((problem) => [{ kind: "path", keyword: "CertificateFile", value: "${HOME}/c.pub", problem }, ["CertificateFile", "${HOME}/c.pub"]]),
  [{ kind: "noHostMatched", patterns: "*.prod !web-2.prod" }, ["*.prod !web-2.prod"]],
  [{ kind: "runsAProgram", written: "LocalCommand echo hi", block: { kind: "global" } }, ["LocalCommand echo hi"]],
  [{ kind: "noField", written: "Ciphers aes128-cbc", block: { kind: "host", patterns: "legacy !x" } }, ["Ciphers aes128-cbc", "legacy !x"]],
  [{ kind: "proxyCommand", command: "nc %h %p" }, ["nc %h %p"]],
  [{ kind: "notANumber", keyword: "ConnectTimeout", value: "soon" }, ["ConnectTimeout", "soon"]],
  [{ kind: "notYesOrNo", keyword: "ForwardAgent", value: "maybe" }, ["ForwardAgent", "maybe"]],
  ...JUMPS.map((problem) => [{ kind: "proxyJump", value: "a,b@", problem }, ["a,b@", ...Object.values(problem).slice(1)]]),
  [{ kind: "notAPort", value: "70000" }, ["70000"]],
  [{ kind: "invalidId", id: "openssh/con", problem: "reserved" }, ["openssh/con"]],
  [{ kind: "hostIdTaken", id: "openssh/web" }, ["openssh/web"]],
  [{ kind: "sessionIdTaken", id: "putty/web" }, ["putty/web"]],
  [{ kind: "connectionIdTaken", id: "winsshterm/eu/web" }, ["winsshterm/eu/web"]],
  [{ kind: "renamed", id: "putty/web-1" }, ["putty/web-1"]],
  [{ kind: "noHost" }, []],
  ...PROXIES.map((problem) => [{ kind: "proxy", problem }, Object.values(problem).slice(1).map(String)]),
  ...PROXIES.map((problem) => [{ kind: "jumpSession", session: "outer gw", problem }, ["outer gw", ...Object.values(problem).slice(1).map(String)]]),
  [{ kind: "deletesKey", key: "-HKEY_CURRENT_USER\\Software\\X" }, ["-HKEY_CURRENT_USER\\Software\\X"]],
  [{ kind: "insideSession", key: "HKEY_CURRENT_USER\\S\\web\\Sub" }, ["HKEY_CURRENT_USER\\S\\web\\Sub"]],
  [{ kind: "notASession", key: "HKEY_CURRENT_USER\\Other" }, ["HKEY_CURRENT_USER\\Other"]],
  [{ kind: "defaultSettings" }, []],
  [{ kind: "otherProtocol", protocol: "serial" }, ["serial"]],
  [{ kind: "proxyPassword" }, []],
  [{ kind: "socks4ProxyPassword" }, ["SOCKS4"]],
  [{ kind: "sshProxyPassword" }, []],
  [{ kind: "telnetUser" }, []],
  [{ kind: "codePage", page: "ISO-8859-1:1998 (Latin-1, West Europe)" }, ["ISO-8859-1:1998 (Latin-1, West Europe)"]],
  [{ kind: "sessionLog", file: "&H-&Y&M&D.log" }, ["&H-&Y&M&D.log"]],
  [{ kind: "packetLog" }, []],
  ...FORWARDS.map((problem) => [{ kind: "forward", key: "L0.0.0.0:80x", value: "db", problem }, ["L0.0.0.0:80x", "db", ...Object.values(problem).slice(1)]]),
  ...SETTINGS.map((setting) => [{ kind: "setting", setting }, []]),
  [{ kind: "otherSettings", count: 42 }, ["42"]],
  [{ kind: "notANode", tag: "Folder" }, ["Folder"]],
  [{ kind: "nodeType", written: "Group" }, ["Group"]],
  [{ kind: "launchTool", tool: "WinSCP" }, ["WinSCP"]],
  [{ kind: "storedPassword" }, []],
  [{ kind: "x11", value: "sometimes" }, ["sometimes"]],
  [{ kind: "filesProtocol", protocol: "FTP" }, ["FTP"]],
  [{ kind: "unknownAttributes", names: ["Color", "Font"] }, ["Color", "Font"]],
  [{ kind: "nodeContents" }, []],
  [{ kind: "version", version: "2" }, ["2"]],
];

function texts(locale) {
  return flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
}

test("the preview and the report say every server, profile and line, in both languages", () => {
  const shown = [
    previewSummary(PREVIEW),
    previewSummary({ ...PREVIEW, servers: [] }),
    ...PREVIEW.servers.map(serverText),
  ];
  const fixed = ["read", "reading", "servers", "profiles", "report", "reportNone", "confirmOne", "confirmMany", "close", "profileHops"];
  for (const locale of LOCALES) {
    const all = texts(locale);
    for (const part of shown) {
      assert.ok(all[part.key], `${locale}: ${part.key}`);
      for (const name of Object.keys(part.values)) assert.ok(all[part.key].includes(`{{${name}}}`), `${locale}: ${part.key} {{${name}}}`);
    }
    for (const key of fixed) assert.ok(all[`import.${key}`], `${locale}: import.${key}`);
  }
});

test("each source has its own menu entry, title, field, help and example, in both languages", () => {
  assert.deepEqual(IMPORT_SOURCES, ["openssh", "putty", "winsshterm"]);
  for (const locale of LOCALES) {
    const all = texts(locale);
    for (const source of IMPORT_SOURCES) {
      for (const part of ["menu", "title", "file", "fileHelp", "filePlaceholder"]) {
        assert.ok(all[sourceKey(source, part)], `${locale}: ${sourceKey(source, part)}`);
      }
      assert.ok(all[`palette.commands.import_${source}`], `${locale}: the palette's import_${source}`);
    }
  }
});

test("a server says where it goes and through which profile; its line when the source has lines", () => {
  assert.deepEqual(serverText(PREVIEW.servers[0]), {
    key: "import.serverLineVia",
    values: { id: "openssh/web", line: "5", target: "ana@w.example:2222", profile: "openssh/bastion" },
  });
  assert.deepEqual(serverText(PREVIEW.servers[1]), { key: "import.serverLine", values: { id: "openssh/db", line: "12", target: "db.example" } });
  assert.deepEqual(serverText(PREVIEW.servers[2]), { key: "import.serverVia", values: { id: "putty/app", target: "ana@app.example", profile: "putty/via-http-proxy" } });
  assert.deepEqual(serverText(PREVIEW.servers[3]), { key: "import.server", values: { id: "putty/web", target: "web.example" } });
  assert.deepEqual(PREVIEW.notes.map((note) => noteText(note, idProblemSaid).key), ["import.noteLineHost", "import.noteLine", "import.noteHost", "import.note"]);
  assert.equal(previewSummary({ ...PREVIEW, servers: [] }).key, "import.nothing");
  assert.deepEqual(previewSummary(PREVIEW).values, { file: "/home/ana/.ssh/config", servers: "4", profiles: "1" });
  assert.deepEqual(writtenTexts(DONE, errorDetail)[0], { key: "import.written", values: { count: "1", folder: "putty" } });
  assert.deepEqual(writtenTexts(DONE, errorDetail).map((part) => part.key), ["import.written", "import.kept", "import.failed", "import.failed", "left.accessAt", "left.passwordAt", "import.passwordsLeft"]);
});

test("every reason of the report has an example here, down to each kind it holds", () => {
  const given = (list) => new Set(list.map(([reason]) => reason.kind));
  assert.deepEqual(given(REASONS), kindsOf("NoteReasonItem"));
  assert.deepEqual(new Set(PROXIES.map((problem) => problem.kind)), kindsOf("ImportProxyProblemItem"));
  assert.deepEqual(new Set(FORWARDS.map((problem) => problem.kind)), kindsOf("ImportForwardProblemItem"));
  assert.deepEqual(new Set(JUMPS.map((problem) => problem.kind)), kindsOf("JumpProblemItem"));
  assert.deepEqual(new Set(SETTINGS), namesOf("PuttySettingItem"));
  assert.deepEqual(new Set(PATHS), namesOf("ImportPathProblemItem"));
  assert.deepEqual(kindsOf("OpensshBlockItem"), new Set(["global", "host"]));
  assert.ok(REASONS.some(([reason]) => reason.block?.kind === "global"));
  assert.ok(REASONS.some(([reason]) => reason.block?.kind === "host"));
});

test("every line of the report reads whole in English and Spanish, with the source's words as written", () => {
  for (const locale of LOCALES) {
    const t = translator(locale);
    for (const [reason, values] of REASONS) {
      for (const [line, host] of [
        [3, "web"],
        [3, null],
        [null, "web"],
        [null, null],
      ]) {
        const said = sayText(t, noteText({ line, host, reason }, idProblemSaid));
        assert.doesNotMatch(said, /\{\{/, `${locale}: ${said}`);
        for (const value of [...values, ...(line === null ? [] : [String(line)]), ...(host === null ? [] : [host])]) {
          assert.ok(said.includes(value), `${locale}: ${JSON.stringify(reason)} says ${value}: ${said}`);
        }
      }
    }
  }
  // Spanish says it in Spanish: no line is the English one.
  const en = translator("en");
  const es = translator("es");
  for (const [reason] of REASONS) {
    const text = noteReasonText(reason, idProblemSaid);
    assert.notEqual(sayText(es, text), sayText(en, text), JSON.stringify(reason));
  }
});

test("a file not written says why in each language, with its values", () => {
  for (const locale of LOCALES) {
    const said = writtenTexts(DONE, errorDetail).map((part) => sayText(translator(locale), part));
    assert.ok(said[2].includes("/p/servers/putty/app.toml") && said[2].includes("putty/via-socks-x"), `${locale}: ${said[2]}`);
    assert.ok(said[4].includes("putty/web") && said[5].includes("putty/web"), `${locale}: ${said[4]} ${said[5]}`);
    assert.ok(said[6].includes("~/tunnel/putty/via-proxy/proxy/password"), `${locale}: ${said[6]}`);
    assert.ok(said[3].includes("/p/x.toml") && said[3].includes("putty/con"), `${locale}: ${said[3]}`);
  }
});
