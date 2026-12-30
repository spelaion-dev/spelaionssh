// The review of agents' proposed connections, its page logic (SSH-276, ADR-035 §6): each flag
// and the flags summed at the top, the connections by folder with their type sortable, what a
// connection reaches, and what adding did, in both languages.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import { errorDetail } from "../src/connections.ts";
import {
  acceptedTexts,
  byFolder,
  flagSummary,
  flagText,
  folderOf,
  nextOrder,
  personalFolders,
  reachesText,
  tickedByDefault,
  unreadableText,
} from "../src/proposals.ts";
import { destinationRuleSaid } from "../src/reasons.ts";
import { sayText } from "../src/sessionState.ts";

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

const DEV = { kind: "type", id: "dev", name: "Development", tone: "green", guarded: false };
const PROD = { kind: "type", id: "prod", name: "Production", tone: "red", guarded: true };

function connection(item, id, environment, flags = [], ticked = flags.length === 0) {
  return {
    item,
    id,
    name: id.split("/").pop(),
    profile: null,
    reaches: { kind: "ssh", host: `10.0.0.${item}`, port: 22, user: "ana", route: [] },
    environment,
    flags,
    ticked,
  };
}

const PASSWORD = { kind: "password", reference: "directory", from: "agents/vault/_folder.toml" };

const CONNECTIONS = [
  connection(0, "agents/web-1", PROD),
  connection(1, "agents/vault/db", DEV, [PASSWORD]),
  connection(2, "agents/vault/cache", DEV, [PASSWORD, { kind: "sameHostAndPort", connection: { folder: null, id: "db" } }]),
  connection(3, "agents/web-2", DEV, [{ kind: "noType" }]),
  connection(4, "agents/web-3", { kind: "none" }, [{ kind: "noType" }]),
];

test("every kind of flag reads whole in each language, with where it is set when it is inherited", () => {
  const flags = [
    PASSWORD,
    { kind: "password", reference: "directory", from: null },
    { kind: "agentForwarding", from: "agents/_folder.toml" },
    { kind: "x11", from: null },
    { kind: "loginCommands", count: 3, from: "agents/_folder.toml" },
    { kind: "command" },
    { kind: "beforeConnect", tool: "vpn-up", from: null },
    { kind: "forwardsWithSession", ports: [8080, 5432], from: null },
    { kind: "toolOpens", tool: "winscp", from: "agents/_folder.toml" },
    { kind: "sameHostAndPort", connection: { folder: "team", id: "db" } },
    { kind: "sameName", connection: { folder: null, id: "web" } },
    { kind: "unknownProfile", name: "bastion" },
    { kind: "unknownType", id: "staging" },
    { kind: "noType" },
    { kind: "typeCannotBeTold" },
    { kind: "missingVariable", name: "region" },
    { kind: "runsProfileProgram", profile: "vpn/office", program: "tailscale" },
  ];
  for (const locale of LOCALES) {
    const t = translator(locale);
    for (const flag of flags) {
      const line = sayText(t, flagText(flag));
      assert.ok(!line.includes("{{"), `${locale} ${flag.kind}: ${line}`);
      if (flag.from) assert.ok(line.includes(flag.from), `${locale} ${flag.kind}: ${line}`);
    }
    assert.ok(sayText(t, flagText(flags[7])).includes("8080, 5432"));
    assert.ok(sayText(t, flagText(flags[9])).includes("db (team)"));
    const program = sayText(t, flagText(flags.at(-1)));
    assert.ok(program.includes("vpn/office") && program.includes("tailscale"), program);
  }
});

test("the flags at the top count connections, once each, by kind and by what tells them apart", () => {
  const en = translator("en");
  const said = flagSummary(CONNECTIONS).map((line) => sayText(en, line));
  assert.deepEqual(said, [
    "Connections that would send the password directory: 2",
    "Connections with the same host and port as one of yours: 1",
    "Connections with no environment type: 2",
  ]);
  // Two passwords are two lines; the same one twice on a connection counts it once.
  const other = connection(5, "agents/x", DEV, [PASSWORD, PASSWORD, { kind: "password", reference: "other", from: null }]);
  assert.deepEqual(
    flagSummary([other]).map((line) => line.values),
    [
      { reference: "directory", count: "1" },
      { reference: "other", count: "1" },
    ],
  );
  for (const locale of LOCALES) {
    for (const line of flagSummary(CONNECTIONS)) assert.ok(!sayText(translator(locale), line).includes("{{"));
  }
});

test("the connections go by folder in the order first met, their type sorted on demand", () => {
  const name = (environment) => (environment.kind === "type" ? environment.name : "");
  assert.equal(folderOf("agents/vault/db"), "agents/vault");
  assert.equal(folderOf("web"), "");
  const call = byFolder(CONNECTIONS, "call", name, "en");
  assert.deepEqual(
    call.map((group) => [group.folder, group.connections.map((c) => c.item)]),
    [
      ["agents", [0, 3, 4]],
      ["agents/vault", [1, 2]],
    ],
  );
  assert.deepEqual(
    byFolder(CONNECTIONS, "ascending", name, "en")[0].connections.map((c) => c.item),
    [4, 3, 0],
  );
  assert.deepEqual(
    byFolder(CONNECTIONS, "descending", name, "en")[0].connections.map((c) => c.item),
    [0, 3, 4],
  );
  assert.equal(nextOrder("call"), "ascending");
  assert.equal(nextOrder("ascending"), "descending");
  assert.equal(nextOrder("descending"), "call");
});

test("the ticks the review arrives with are the core's", () => {
  assert.deepEqual([...tickedByDefault(CONNECTIONS)].sort(), [0]);
  const kept = connection(6, "agents/y", DEV, [{ kind: "sameName", connection: { folder: null, id: "y" } }], true);
  assert.deepEqual([...tickedByDefault([kept])], [6]);
});

test("what a connection reaches reads with its route, or why it does not resolve", () => {
  const en = translator("en");
  const es = translator("es");
  const ssh = { kind: "ssh", host: "web", port: 2222, user: "ana", route: ["proxy.example:3128", "ops@bastion:22"] };
  assert.equal(sayText(en, reachesText(ssh, errorDetail)), "ana@web:2222 via proxy.example:3128 → ops@bastion:22");
  assert.equal(sayText(es, reachesText(ssh, errorDetail)), "ana@web:2222 a través de proxy.example:3128 → ops@bastion:22");
  assert.equal(sayText(en, reachesText({ kind: "telnet", host: "switch", port: 23, route: [] }, errorDetail)), "switch:23");
  const unresolved = { kind: "notResolved", error: { kind: "notOpened", reason: { kind: "noProfile", name: "bastion" } } };
  for (const locale of LOCALES) {
    const line = sayText(translator(locale), reachesText(unresolved, errorDetail));
    assert.ok(line.includes("bastion"), `${locale}: ${line}`);
    assert.ok(!line.includes("{{"), `${locale}: ${line}`);
  }
});

test("what adding did reads in each language, each item not added with why", () => {
  const accepted = {
    added: [
      { folder: null, id: "agents/web-1" },
      { folder: null, id: "agents/vault/db" },
    ],
    notAdded: [
      { item: 2, why: { kind: "kept" } },
      { item: 3, why: { kind: "notWritten", error: { kind: "notSaved", reason: { kind: "keyWrongPassphrase", path: "/k" } } } },
      { item: 4, why: { kind: "missing" } },
    ],
    cleared: [{ id: "agents/web-1", agents: true, password: "none" }],
  };
  const en = acceptedTexts(accepted, "agents", errorDetail).map((line) => sayText(translator("en"), line));
  assert.equal(en[0], "Connections added under agents: 2.");
  assert.equal(en.length, 5);
  assert.equal(en[4], "Agent access left from before at these paths was removed: agents/web-1.");
  assert.ok(en[2].includes("3") && en[2].includes("/k"), en[2]);
  for (const locale of LOCALES) {
    for (const line of acceptedTexts(accepted, "agents", errorDetail)) {
      const said = sayText(translator(locale), line);
      assert.ok(!said.includes("{{"), `${locale}: ${said}`);
    }
  }
  assert.equal(unreadableText([]), null);
  assert.equal(sayText(translator("en"), unreadableText([1, 4])).startsWith("Items 1, 4 "), true);
});

test("why a destination cannot hold them reads in each language", () => {
  const rules = [
    { kind: "absolute" },
    { kind: "underscore" },
    { kind: "tooDeep" },
    { kind: "notAFolder", problem: "reserved" },
    { kind: "other", rule: "a rule" },
  ];
  for (const locale of LOCALES) {
    for (const rule of rules) {
      const line = sayText(translator(locale), destinationRuleSaid(rule));
      assert.ok(line.length > 0 && !line.includes("{{"), `${locale} ${rule.kind}: ${line}`);
    }
  }
});

test("a destination is picked from the personal folders, sorted, never a team's", () => {
  assert.deepEqual(
    personalFolders(
      [
        { team: null, path: "prod" },
        { team: "ops", path: "shared" },
        { team: null, path: "" },
        { team: null, path: "Agents" },
      ],
      "en",
    ),
    ["Agents", "prod"],
  );
});
