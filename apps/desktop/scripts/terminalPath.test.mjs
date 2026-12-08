// What a terminal says of paths (src/terminalPath.ts, SSH-58, FILE-7).
import assert from "node:assert/strict";
import { test } from "node:test";
import { LONGEST_PATH, SNIPPET_SHELLS, reportedDirectory, resolvedPath, snippet, textAsPath } from "../src/terminalPath.ts";

test("an OSC 7 report names its directory, its escapes decoded as UTF-8", () => {
  assert.equal(reportedDirectory("file://web-1/home/ana"), "/home/ana");
  assert.equal(reportedDirectory("file:///srv"), "/srv");
  assert.equal(reportedDirectory("FILE://web-1/"), "/");
  // The bash and zsh snippets' output for /tmp/a b/it's/é%.
  assert.equal(reportedDirectory("file://web-1/tmp/a%20b/it%27s/%C3%A9%25"), "/tmp/a b/it's/é%");
  // The sh snippet's, as it is: a space, a quote and a lone % are kept.
  assert.equal(reportedDirectory("file://web-1/tmp/a b/it's/100%"), "/tmp/a b/it's/100%");
  assert.equal(reportedDirectory("file://web-1/tmp/é"), "/tmp/é");
});

test("what is not a directory's report is not followed", () => {
  for (const data of [
    "",
    "/home/ana",
    "file://web-1",
    "file:relative/path",
    "http://web-1/home",
    "kitty-shell-cwd://web-1/home",
    "file://web-1/tmp/%FF",
    "file://web-1/tmp/a%0Ab",
    "file://web-1/tmp/a\nb",
    "file://web-1/tmp/a\u0007b",
    `file://web-1/${"a".repeat(LONGEST_PATH)}`,
  ]) {
    assert.equal(reportedDirectory(data), null, JSON.stringify(data));
  }
});

test("a selection is a path when it is one line, trimmed", () => {
  assert.equal(textAsPath("  /var/log/app.log \n"), "/var/log/app.log");
  assert.equal(textAsPath("logs/it's here.txt"), "logs/it's here.txt");
  assert.equal(textAsPath("$(rm -rf ~); echo"), "$(rm -rf ~); echo");
  for (const text of ["", "   \n", "/a\n/b", "/a\r\nb", "/tmp/\u0000x", "/tmp/\u001b[31m", "a".repeat(LONGEST_PATH + 1)]) {
    assert.equal(textAsPath(text), null, JSON.stringify(text));
  }
});

test("a relative path is taken from the shell's directory, else from where the explorer opened", () => {
  assert.equal(resolvedPath("/etc/hosts", "/srv", "/home/ana"), "/etc/hosts");
  assert.equal(resolvedPath("app.log", "/var/log", "/home/ana"), "/var/log/app.log");
  assert.equal(resolvedPath("../conf", "/srv/app", "/home/ana"), "/srv/app/../conf");
  assert.equal(resolvedPath("app.log", "/", "/home/ana"), "/app.log");
  assert.equal(resolvedPath("notes.txt", null, "/home/ana"), "/home/ana/notes.txt");
  assert.equal(resolvedPath("~", "/srv", "/home/ana"), ".");
  assert.equal(resolvedPath("~/", "/srv", "/home/ana"), ".");
  assert.equal(resolvedPath("~/notes.txt", "/srv", "/home/ana"), "notes.txt");
  // Another account's home is not looked up: it is a name in the shell's directory.
  assert.equal(resolvedPath("~bob/x", "/srv", "/home/ana"), "/srv/~bob/x");
});

test("each shell has a snippet that reports OSC 7", () => {
  for (const shell of SNIPPET_SHELLS) {
    const text = snippet(shell);
    assert.ok(text.includes(String.raw`\033]7;file://%s%s\007`), shell);
    assert.match(text, /__spelaion_cwd/, shell);
  }
  assert.match(snippet("bash"), /PROMPT_COMMAND=/);
  assert.match(snippet("zsh"), /add-zsh-hook precmd/);
  assert.match(snippet("sh"), /^PS1=/m);
});
