// "Import from OpenSSH…"'s page logic (SSH-167): the preview and the report, in both languages.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import { noteText, previewSummary, serverText, writtenTexts } from "../src/importOpenssh.ts";

const PREVIEW = {
  file: "/home/ana/.ssh/config",
  servers: [
    { id: "openssh/web", alias: "web", line: 5, host: "w.example", user: "ana", port: 2222, profile: "openssh/bastion" },
    { id: "openssh/db", alias: "db", line: 12, host: "db.example", user: null, port: null, profile: null },
  ],
  profiles: [{ name: "openssh/bastion", hops: ["b.example"] }],
  notes: [
    { line: 9, host: "web", message: "Compression: the app has no field for it" },
    { line: 20, host: null, message: "Match: evaluated by ssh when it connects" },
    { line: null, host: "db", message: "a host reached only through a pattern" },
    { line: null, host: null, message: "nothing else" },
  ],
};
const DONE = { written: ["/p/servers/openssh/web.toml"], kept: ["/p/servers/openssh/db.toml"], failed: [{ path: "/p/x.toml", message: "denied" }] };

test("the preview and the report say every server, profile and line, in both languages", () => {
  const shown = [
    previewSummary(PREVIEW),
    previewSummary({ ...PREVIEW, servers: [] }),
    ...PREVIEW.servers.map(serverText),
    ...PREVIEW.notes.map(noteText),
    ...writtenTexts(DONE),
  ];
  const fixed = ["menu", "title", "file", "fileHelp", "read", "reading", "servers", "profiles", "report", "reportNone", "confirm", "close", "profileHops"];
  for (const locale of LOCALES) {
    const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
    for (const part of shown) {
      assert.ok(texts[part.key], `${locale}: ${part.key}`);
      for (const name of Object.keys(part.values)) assert.ok(texts[part.key].includes(`{{${name}}}`), `${locale}: ${part.key} {{${name}}}`);
    }
    for (const key of fixed) assert.ok(texts[`import.${key}`], `${locale}: import.${key}`);
  }
});

test("a server says where it goes and through which profile; a note its line and host", () => {
  assert.deepEqual(serverText(PREVIEW.servers[0]).values, { id: "openssh/web", line: "5", target: "ana@w.example:2222", profile: "openssh/bastion" });
  assert.deepEqual(serverText(PREVIEW.servers[1]), { key: "import.server", values: { id: "openssh/db", line: "12", target: "db.example" } });
  assert.deepEqual(PREVIEW.notes.map((note) => noteText(note).key), ["import.noteLineHost", "import.noteLine", "import.noteHost", "import.note"]);
  assert.equal(previewSummary({ ...PREVIEW, servers: [] }).key, "import.nothing");
  assert.deepEqual(previewSummary(PREVIEW).values, { file: "/home/ana/.ssh/config", servers: "2", profiles: "1" });
  assert.deepEqual(writtenTexts(DONE).map((part) => part.key), ["import.written", "import.kept", "import.failed"]);
});
