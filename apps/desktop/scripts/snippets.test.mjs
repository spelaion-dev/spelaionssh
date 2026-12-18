// The snippets' logic that needs no window (src/snippets.ts, SSH-73, WORK-9).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten } from "./check-i18n.mjs";
import { bindings } from "../src/keymap.ts";
import {
  boundSnippets,
  buttons,
  draftOf,
  EMPTY_SNIPPET,
  formOf,
  keysProblem,
  lineProblem,
  matching,
  matchingOffered,
  offeredAll,
  offeredKey,
  refusedSnippetText,
  sessionsFor,
  sourceOf,
  valueRefusalText,
} from "../src/snippets.ts";

const snippet = (id, name, line = "uptime", keys = null, button = false) => ({ id, name, description: null, line, keys, button });
const commands = bindings({});

test("the library is searched by every word of the name", () => {
  const library = [snippet("a", "Disk free"), snippet("b", "Free memory"), snippet("c", "Uptime")];
  assert.deepEqual(
    matching(library, "free").map((s) => s.id),
    ["a", "b"],
  );
  assert.deepEqual(
    matching(library, "FREE disk").map((s) => s.id),
    ["a"],
  );
  assert.equal(matching(library, "").length, 3);
});

test("a snippet's keys are a shortcut no command, pane or other snippet has", () => {
  const library = [snippet("a", "Uptime", "uptime", "Ctrl+Alt+U")];
  assert.equal(keysProblem("", commands, library, null), null);
  assert.equal(keysProblem("Ctrl+Alt+J", commands, library, null), null);
  assert.deepEqual(keysProblem("J", commands, library, null), { kind: "invalid" });
  assert.deepEqual(keysProblem("Ctrl+Shift+W", commands, library, null), { kind: "reserved" });
  const [command, keys] = [...commands].find(([, own]) => own !== "");
  assert.deepEqual(keysProblem(keys, commands, library, null), { kind: "command", command });
  assert.deepEqual(keysProblem("Ctrl+Alt+U", commands, library, null), { kind: "snippet", name: "Uptime" });
  // Its own keys are not taken by itself.
  assert.equal(keysProblem("Ctrl+Alt+U", commands, library, "a"), null);
});

test("only usable keys are bound, the first snippet keeping keys two have, a command keeping its own", () => {
  const [, commandKeys] = [...commands].find(([, own]) => own !== "");
  const library = [
    snippet("a", "A", "a", "Ctrl+Alt+U"),
    snippet("b", "B", "b", "Ctrl+Alt+U"),
    snippet("c", "C", "c", commandKeys),
    snippet("d", "D", "d", "Ctrl+Shift+W"),
    snippet("e", "E", "e", null, true),
  ];
  const bound = boundSnippets(library, commands);
  assert.deepEqual([...bound.keys()], ["Ctrl+Alt+U"]);
  assert.equal(bound.get("Ctrl+Alt+U").id, "a");
  assert.deepEqual(
    buttons(library).map((s) => s.id),
    ["e"],
  );
});

test("a snippet goes to the session in front, its group, or the sessions ticked", () => {
  assert.deepEqual(sessionsFor("session", 4, [4, 7], [1]), [4]);
  assert.deepEqual(sessionsFor("session", null, [], [1]), []);
  assert.deepEqual(sessionsFor("group", 4, [4, 7], [1]), [4, 7]);
  assert.deepEqual(sessionsFor("chosen", 4, [4, 7], [1, 9, 1]), [1, 9]);
});

test("a line is one line, with only the server's variables and $$ for a dollar", () => {
  assert.equal(lineProblem("echo ${server.host}:${server.port} $HOME $$((1+1)) $${PATH}"), null);
  assert.equal(lineProblem("printf 'a\tb'"), null);
  assert.deepEqual(lineProblem("  "), { field: "line", why: "empty" });
  assert.deepEqual(lineProblem("ls\nuptime"), { field: "line", why: "lineBreak" });
  assert.deepEqual(lineProblem("echo \u001b[2J"), { field: "line", why: "lineBreak" });
  assert.deepEqual(lineProblem("echo ${server.host"), { field: "line", why: "unclosed" });
  assert.deepEqual(lineProblem("echo ${HOME}"), { field: "line", why: "unknown", variable: "HOME" });
  assert.deepEqual(lineProblem("echo ${server.password}"), { field: "line", why: "unknown", variable: "server.password" });
});

test("the form saves trimmed, or says its first problem", () => {
  assert.deepEqual(draftOf(EMPTY_SNIPPET, commands, [], null), { problem: { field: "name" } });
  assert.deepEqual(draftOf({ ...EMPTY_SNIPPET, name: "x" }, commands, [], null), { problem: { field: "line", why: "empty" } });
  assert.deepEqual(draftOf({ ...EMPTY_SNIPPET, name: "x", line: "ls", keys: "K" }, commands, [], null), {
    problem: { field: "keys", problem: { kind: "invalid" } },
  });
  assert.deepEqual(draftOf({ name: " Up ", description: " d ", line: " uptime", keys: " Ctrl+Alt+U ", button: true }, commands, [], null), {
    ok: { name: "Up", description: "d", line: " uptime", keys: "Ctrl+Alt+U", button: true },
  });
  const saved = snippet("a", "Up", "uptime", "Ctrl+Alt+U", true);
  assert.deepEqual(formOf(saved), { name: "Up", description: "", line: "uptime", keys: "Ctrl+Alt+U", button: true });
});

/** A `t` of one language, as i18next fills `{{placeholders}}`; a missing key or value fails. */
function translator(locale) {
  const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
  return (key, values = {}) => {
    const text = texts[key.replace(/^shell:/, "")];
    assert.ok(text, `${locale}: ${key}`);
    return text.replace(/\{\{(\w+)\}\}/g, (_, name) => {
      assert.ok(name in values, `${locale}: ${key} has no value for {{${name}}}`);
      return String(values[name]);
    });
  };
}

test("a value someone else wrote that cannot go into a line names the server, the variable and why, in each language (SSH-238, SSH-245)", () => {
  for (const locale of ["en", "es"]) {
    const t = translator(locale);
    const said = valueRefusalText(t, "x; id", "name", { kind: "character", codePoint: 0x3b });
    assert.ok(said.includes("x; id") && said.includes("${server.name}") && said.includes("U+003B"), said);
    for (const reason of [{ kind: "empty" }, { kind: "leadingDash" }, { kind: "leadingAt" }, { kind: "onlyDots" }, { kind: "character", codePoint: 0x435 }]) {
      const text = valueRefusalText(t, "web-1", "tags", reason);
      assert.ok(text.includes("web-1") && text.includes("${server.tags}"), text);
    }
    assert.ok(valueRefusalText(t, "w", "host", { kind: "character", codePoint: 0x435 }).includes("U+0435"));
    // A send with a refused value goes to no session, and names every refused one.
    const whole = refusedSnippetText(t, [
      { session: 1, name: "x; id", field: "name", reason: { kind: "character", codePoint: 0x3b } },
      { session: 2, name: "web-2", field: "host", reason: { kind: "onlyDots" } },
    ]);
    assert.ok(whole.includes("x; id") && whole.includes("web-2") && whole.includes("${server.host}"), whole);
  }
  assert.notEqual(
    valueRefusalText(translator("en"), "w", "name", { kind: "empty" }),
    valueRefusalText(translator("es"), "w", "name", { kind: "empty" }),
  );
});

const team = (id, name, line = "uptime", folder = "/repos/ops") => ({ folder, folderName: "ops", id, name, description: null, line });

test("a team folder's snippet is sent by its folder and id, never by a line the page gives (ADR-031)", () => {
  const own = snippet("restart", "Restart", "systemctl restart app");
  const theirs = team("restart", "Restart", "systemctl restart app");
  assert.deepEqual(sourceOf({ kind: "own", snippet: own }), { kind: "own", line: "systemctl restart app" });
  assert.deepEqual(sourceOf({ kind: "team", snippet: theirs }), { kind: "team", folder: "/repos/ops", id: "restart" });
  // The same id in the person's folder and a team's, or in two teams', are different snippets.
  const keys = new Set(
    offeredAll([own], [theirs, team("restart", "Restart", "x", "/repos/web")]).map((offered) => offeredKey(offered)),
  );
  assert.equal(keys.size, 3);
});

test("the person's snippets come first, then the team folders', all searched by name", () => {
  const offered = offeredAll([snippet("a", "Disk free")], [team("b", "Free memory"), team("c", "Uptime")]);
  assert.deepEqual(
    offered.map((one) => one.kind),
    ["own", "team", "team"],
  );
  assert.deepEqual(
    matchingOffered(offered, "free").map((one) => one.snippet.id),
    ["a", "b"],
  );
});

test("a team folder's snippet has no keys and no button: none is bound or pinned", () => {
  const theirs = [team("u", "Uptime")];
  assert.equal(boundSnippets(theirs, commands).size, 0);
  assert.deepEqual(buttons(theirs), []);
});
