// The imports' page logic (SSH-167, SSH-70): each source's own texts, the preview and the
// report, in both languages.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import { IMPORT_SOURCES, noteText, previewSummary, serverText, sourceKey, writtenTexts } from "../src/importFrom.ts";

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
    { line: 9, host: "web", message: "Compression: the app has no field for it" },
    { line: 20, host: null, message: "Match: evaluated by ssh when it connects" },
    { line: null, host: "db", message: "a host reached only through a pattern" },
    { line: null, host: null, message: "nothing else" },
  ],
};
const DONE = { folder: "putty", written: ["/p/servers/putty/web.toml"], kept: ["/p/servers/putty/db.toml"], failed: [{ path: "/p/x.toml", message: "denied" }] };

function texts(locale) {
  return flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
}

test("the preview and the report say every server, profile and line, in both languages", () => {
  const shown = [
    previewSummary(PREVIEW),
    previewSummary({ ...PREVIEW, servers: [] }),
    ...PREVIEW.servers.map(serverText),
    ...PREVIEW.notes.map(noteText),
    ...writtenTexts(DONE),
  ];
  const fixed = ["read", "reading", "servers", "profiles", "report", "reportNone", "confirm", "close", "profileHops"];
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
  assert.deepEqual(PREVIEW.notes.map((note) => noteText(note).key), ["import.noteLineHost", "import.noteLine", "import.noteHost", "import.note"]);
  assert.equal(previewSummary({ ...PREVIEW, servers: [] }).key, "import.nothing");
  assert.deepEqual(previewSummary(PREVIEW).values, { file: "/home/ana/.ssh/config", servers: "4", profiles: "1" });
  assert.deepEqual(writtenTexts(DONE)[0], { key: "import.written", values: { count: "1", folder: "putty" } });
  assert.deepEqual(writtenTexts(DONE).map((part) => part.key), ["import.written", "import.kept", "import.failed"]);
});
