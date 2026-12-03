// The agents page's logic (src/agents.ts, SSH-64).
import assert from "node:assert/strict";
import { test } from "node:test";
import { asksTwice, capabilitiesOf, folderName, matching, serverKey, snippet, turnsOn, withCapability } from "../src/agents.ts";

const none = { runCommands: false, readFiles: false, writeFiles: false };
const server = (id, guarded, access = none, folder = null, environment = null) => ({ folder, id, access, guarded, environment });

test("a guarded server asks twice to turn a capability on, never to turn one off", () => {
  const prod = server("prod/db", true, { ...none, runCommands: true }, null, "Production");
  assert.equal(asksTwice(prod, withCapability(prod.access, "readFiles", true)), true);
  assert.equal(asksTwice(prod, withCapability(prod.access, "runCommands", false)), false);
  assert.equal(asksTwice(prod, prod.access), false, "saving what it has asks nothing");
  const lab = server("lab", false);
  assert.equal(asksTwice(lab, withCapability(lab.access, "writeFiles", true)), false);
});

test("turning on is any capability on after that was off before", () => {
  assert.equal(turnsOn(none, { ...none, writeFiles: true }), true);
  assert.equal(turnsOn({ ...none, writeFiles: true }, none), false);
  assert.deepEqual(capabilitiesOf({ runCommands: true, readFiles: false, writeFiles: true }), ["runCommands", "writeFiles"]);
});

test("servers are told apart by folder and id, and found by id, folder or type", () => {
  const personal = server("web", false);
  const team = server("web", false, none, "/work/infra", null);
  assert.notEqual(serverKey(personal), serverKey(team));
  assert.equal(folderName("C:\\Users\\ana\\infra\\"), "infra");
  assert.equal(folderName("/work/infra"), "infra");
  const prod = server("db", true, none, null, "Production");
  assert.deepEqual(matching([personal, team, prod], "PROD").map((s) => s.id), ["db"]);
  assert.deepEqual(matching([personal, team, prod], "infra").map((s) => s.folder), ["/work/infra"]);
  assert.equal(matching([personal, team, prod], " ").length, 3);
});

test("each client's snippet starts `spelaionssh mcp`, quoted as its format wants", () => {
  const setup = { command: "C:\\Program Files\\SpelaionSSH\\spelaionssh.exe", args: ["mcp"], found: true };
  assert.equal(snippet("claudeCode", setup), 'claude mcp add spelaionssh -- "C:\\Program Files\\SpelaionSSH\\spelaionssh.exe" mcp');
  assert.deepEqual(JSON.parse(snippet("claudeDesktop", setup)), {
    mcpServers: { spelaionssh: { command: setup.command, args: ["mcp"] } },
  });
  assert.equal(
    snippet("codex", setup),
    '[mcp_servers.spelaionssh]\ncommand = "C:\\\\Program Files\\\\SpelaionSSH\\\\spelaionssh.exe"\nargs = ["mcp"]\n',
  );
  assert.equal(snippet("claudeCode", { command: "spelaionssh", args: ["mcp"], found: false }), "claude mcp add spelaionssh -- spelaionssh mcp");
});
