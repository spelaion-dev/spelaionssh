// The agents page's logic (src/agents.ts, SSH-64).
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  accessAt,
  asksTwice,
  CAPABILITIES,
  capabilitiesOf,
  INSIDE_CAPABILITIES,
  SERVER_SWITCHES,
  clock,
  clusterTarget,
  folderName,
  guardedQuestion,
  isGuarded,
  loosened,
  matching,
  serverKey,
  serverTarget,
  turnsOn,
  withCapability,
} from "../src/agents.ts";
import { sayText } from "../src/sessionState.ts";
import { PROD_NAME, translator, typeNameIn } from "./texts.mjs";

const none = { runCommands: false, readFiles: false, writeFiles: false, interactiveShells: false, approveInApp: false };
const server = (id, guarded, access = none, folder = null, environment = null, containers = none) => ({
  folder,
  id,
  access,
  containers,
  guarded,
  environment,
});

test("a guarded server asks twice to turn a capability on, never to turn one off", () => {
  const prod = server("prod/db", true, { ...none, runCommands: true }, null, PROD_NAME);
  const ask = (next) => asksTwice(prod.guarded, prod.access, next);
  assert.equal(ask(withCapability(prod.access, "readFiles", true)), true);
  assert.equal(ask(withCapability(prod.access, "runCommands", false)), false);
  assert.equal(ask(prod.access), false, "saving what it has asks nothing");
  const lab = server("lab", false);
  assert.equal(asksTwice(lab.guarded, lab.access, withCapability(lab.access, "writeFiles", true)), false);
});

test("a server's containers are switched apart from the server, and ask twice where it does", () => {
  const prod = server("prod/db", true, { ...none, runCommands: true }, "/work/infra", PROD_NAME, none);
  // Turning the containers on looks at what the containers have, not at the server's access.
  const before = accessAt(prod, "containers");
  assert.deepEqual(before, none);
  assert.equal(asksTwice(prod.guarded, before, withCapability(before, "runCommands", true)), true);
  assert.deepEqual(serverTarget(prod, "containers"), { kind: "containers", folder: "/work/infra", id: "prod/db" });
  assert.deepEqual(serverTarget(prod, "server"), { kind: "server", folder: "/work/infra", id: "prod/db" });
  assert.deepEqual(accessAt(prod, "server"), { ...none, runCommands: true });
});

test("a cluster entry is its own target, found by its id, folder or type like a server", () => {
  const shop = { folder: null, id: "shop", access: none, guarded: true, environment: PROD_NAME };
  assert.deepEqual(clusterTarget(shop), { kind: "cluster", folder: null, id: "shop" });
  assert.equal(asksTwice(shop.guarded, shop.access, { ...none, readFiles: true }), true);
  const lab = { folder: "/work/infra", id: "lab", access: none, guarded: false, environment: null };
  assert.deepEqual(matching([shop, lab], "production", typeNameIn("en")).map((c) => c.id), ["shop"]);
  assert.deepEqual(matching([shop, lab], "infra", typeNameIn("en")).map((c) => c.id), ["lab"]);
});

test("turning on is any capability on after that was off before", () => {
  assert.equal(turnsOn(none, { ...none, writeFiles: true }), true);
  assert.equal(turnsOn({ ...none, writeFiles: true }, none), false);
  assert.deepEqual(capabilitiesOf({ ...none, runCommands: true, writeFiles: true }), ["runCommands", "writeFiles"]);
  // Interactive shells (ADR-028) are a capability of their own, turning on asks like the others.
  assert.equal(turnsOn({ ...none, runCommands: true }, { ...none, runCommands: true, interactiveShells: true }), true);
  assert.deepEqual(withCapability(none, "interactiveShells", true), { ...none, interactiveShells: true });
  assert.deepEqual(capabilitiesOf({ ...none, interactiveShells: true }), ["interactiveShells"]);
  // A server's containers and a cluster's pods never offer one.
  assert.equal(INSIDE_CAPABILITIES.includes("interactiveShells"), false);
  assert.equal(CAPABILITIES.includes("interactiveShells"), true);
});

test("approval in the app is a server's box alone, and turning it off on a guarded one asks twice", () => {
  // ADR-034: it gives agents nothing, so it is no capability; turning it on never asks, turning it
  // off lets their calls through unapproved, which asks as turning a capability on does.
  assert.equal(CAPABILITIES.includes("approveInApp"), false);
  assert.equal(INSIDE_CAPABILITIES.includes("approveInApp"), false);
  assert.equal(SERVER_SWITCHES.includes("approveInApp"), true);
  const asked = { ...none, runCommands: true, approveInApp: true };
  assert.deepEqual(withCapability({ ...none, runCommands: true }, "approveInApp", true), asked);
  assert.equal(turnsOn({ ...none, runCommands: true }, asked), false);
  assert.equal(turnsOn(asked, { ...none, runCommands: true }), true);
  assert.equal(asksTwice(true, asked, { ...none, runCommands: true }), true);
  assert.equal(asksTwice(false, asked, { ...none, runCommands: true }), false);
  assert.deepEqual(capabilitiesOf(asked), ["runCommands"]);
});

const kinds = {
  server: { kind: "server", server: server("db", true) },
  containers: { kind: "containers", server: server("db", true) },
  cluster: { kind: "cluster", cluster: { folder: null, id: "shop", access: none, guarded: true, environment: PROD_NAME } },
};
const read = { ...none, runCommands: true, readFiles: true };

/** What the two dialogs say, in one language: their title, their paragraphs and their last button. */
function asked(locale, about, endsApproval, next, rules = { readOnly: false, approveEveryWrite: false }) {
  const say = (text) => sayText(translator(locale), text);
  return ["first", "second"].map((step) => {
    const question = guardedQuestion({ about, endsApproval, next, step }, { server: "db", environment: "Production" }, rules);
    return { title: say(question.title), body: question.body.map(say), confirm: say(question.confirm) };
  });
}

test("turning agents on where it is guarded asks, twice, whether to turn them on", () => {
  for (const [about, title, es] of [
    ["server", "Turn agents on for a guarded server?", "¿Activar los agentes en un servidor protegido?"],
    ["containers", "Turn agents on for a guarded server?", "¿Activar los agentes en un servidor protegido?"],
    ["cluster", "Turn agents on for a guarded cluster?", "¿Activar los agentes en un clúster protegido?"],
  ]) {
    assert.deepEqual(asked("en", kinds[about], false, read), [
      {
        title,
        body: ["db is of the type Production, which asks before anything runs or changes. Agents would be able to: Run commands, Read files."],
        confirm: "Continue",
      },
      {
        title: "Confirm again",
        body: ["What agents will be able to do on db (Production), with everything its account may do: Run commands, Read files. Turn it on?"],
        confirm: "Turn on for agents",
      },
    ]);
    const [first, second] = asked("es", kinds[about], false, read);
    assert.equal(first.title, es);
    assert.deepEqual(second, {
      title: "Confirma de nuevo",
      body: ["Lo que los agentes podrán hacer en db (Production), con todo lo que pueda hacer su cuenta: Ejecutar comandos, Leer archivos. ¿Activarlo?"],
      confirm: "Activar para los agentes",
    });
  }
});

test("turning the person's approval off where it is guarded asks, twice, about that and never about turning agents on", () => {
  for (const [about, title, es] of [
    ["server", "Turn off your approval on a guarded server?", "¿Desactivar tu aprobación en un servidor protegido?"],
    ["containers", "Turn off your approval on a guarded server?", "¿Desactivar tu aprobación en un servidor protegido?"],
    ["cluster", "Turn off your approval on a guarded cluster?", "¿Desactivar tu aprobación en un clúster protegido?"],
  ]) {
    assert.deepEqual(asked("en", kinds[about], true, read), [
      {
        title,
        body: [
          "db is of the type Production, which asks before anything runs or changes. Agents already have access there: Run commands, Read files.",
          "Their commands, files written and input typed will then run without your approval in the app.",
        ],
        confirm: "Continue",
      },
      {
        title: "Confirm again",
        body: ["Agents will no longer wait for your approval on db (Production). What they may do there: Run commands, Read files. Turn approval off?"],
        confirm: "Turn off approval",
      },
    ]);
    assert.deepEqual(asked("es", kinds[about], true, read), [
      {
        title: es,
        body: [
          "db es del tipo Production, que pregunta antes de que algo se ejecute o cambie. Los agentes ya tienen acceso ahí: Ejecutar comandos, Leer archivos.",
          "Sus comandos, archivos escritos y texto tecleado se ejecutarán entonces sin tu aprobación en la app.",
        ],
        confirm: "Continuar",
      },
      {
        title: "Confirma de nuevo",
        body: ["Los agentes dejarán de esperar tu aprobación en db (Production). Lo que pueden hacer ahí: Ejecutar comandos, Leer archivos. ¿Desactivar la aprobación?"],
        confirm: "Desactivar la aprobación",
      },
    ]);
  }
});

test("turning the approval off where agents may do nothing says so, and leaves no list empty", () => {
  const [first, second] = asked("en", kinds.server, true, none);
  assert.deepEqual(first.body, [
    "db is of the type Production, which asks before anything runs or changes. Agents may do nothing there now: this counts once you turn something on for them.",
    "Their commands, files written and input typed will then run without your approval in the app.",
  ]);
  assert.deepEqual(second.body, ["Agents will no longer wait for your approval on db (Production). They may do nothing there now. Turn approval off?"]);
  const [primero, segundo] = asked("es", kinds.server, true, none);
  assert.deepEqual(primero.body, [
    "db es del tipo Production, que pregunta antes de que algo se ejecute o cambie. Los agentes no pueden hacer nada ahí ahora: esto cuenta en cuanto les actives algo.",
    "Sus comandos, archivos escritos y texto tecleado se ejecutarán entonces sin tu aprobación en la app.",
  ]);
  assert.deepEqual(segundo.body, ["Los agentes dejarán de esperar tu aprobación en db (Production). Ahora no pueden hacer nada ahí. ¿Desactivar la aprobación?"]);
});

test("with every write asked about, or every agent read-only, turning one approval off says what will happen", () => {
  const everyWrite = { readOnly: false, approveEveryWrite: true };
  const [first, second] = asked("en", kinds.server, true, read, everyWrite);
  assert.equal(
    first.body[1],
    "While “Ask me before every agent's write” is on, their commands, files written and input typed still wait for your approval in the app. With both off, they will run without it.",
  );
  assert.deepEqual(second.body, [
    "Agents will still wait for your approval on db (Production), but only while “Ask me before every agent's write” is on. What they may do there: Run commands, Read files. Turn approval off?",
  ]);
  const readOnly = "Every agent is read-only now: none runs a command, writes a file or types anything until you turn that off.";
  const [once, again] = asked("en", kinds.server, true, read, { readOnly: true, approveEveryWrite: false });
  assert.deepEqual(once.body.slice(1), [readOnly, "Their commands, files written and input typed will then run without your approval in the app."]);
  assert.equal(again.body[1], readOnly);

  for (const locale of ["en", "es"]) {
    const name = translator(locale)("mcpPage.security.approveEveryWrite");
    for (const next of [read, none]) {
      for (const rules of [everyWrite, { readOnly: true, approveEveryWrite: true }]) {
        const said = asked(locale, kinds.server, true, next, rules).map((question) => question.body.join(" "));
        for (const body of said) {
          assert.ok(body.includes(name), `${locale}: the option is named as its box is: ${body}`);
          assert.equal(body.includes(translator(locale)("agents.confirmReadOnly")), rules.readOnly);
        }
        assert.ok(!said[0].includes(translator(locale)("agents.confirmEndsApproval")));
        assert.ok(!said[1].includes(locale === "en" ? "no longer wait" : "dejarán de esperar"));
      }
    }
  }
  // Turning agents on says the same whatever holds for every one of them.
  assert.deepEqual(asked("en", kinds.server, false, read, everyWrite), asked("en", kinds.server, false, read));
});

test("servers are told apart by folder and id, and found by id, folder or type", () => {
  const personal = server("web", false);
  const team = server("web", false, none, "/work/infra", null);
  assert.notEqual(serverKey(personal), serverKey(team));
  assert.equal(folderName("C:\\Users\\ana\\infra\\"), "infra");
  assert.equal(folderName("/work/infra"), "infra");
  const prod = server("db", true, none, null, PROD_NAME);
  const english = typeNameIn("en");
  assert.deepEqual(matching([personal, team, prod], "PRODUCTION", english).map((s) => s.id), ["db"]);
  assert.deepEqual(matching([personal, team, prod], "infra", english).map((s) => s.folder), ["/work/infra"]);
  assert.equal(matching([personal, team, prod], " ", english).length, 3);
  // A built-in type by its name in the interface's language (ADR-027); a written one as written.
  assert.deepEqual(matching([personal, team, prod], "producción", typeNameIn("es")).map((s) => s.id), ["db"]);
  const live = server("live", true, none, null, { kind: "written", text: "Live EU" });
  assert.deepEqual(matching([prod, live], "live eu", typeNameIn("es")).map((s) => s.id), ["live"]);
});

test("turning read-only off, or the asking, names each place where agents could change something again", () => {
  const run = { ...none, runCommands: true };
  const listing = {
    servers: [
      server("reads", true, { ...none, readFiles: true }),
      server("runs", true, run, null, PROD_NAME, { ...none, writeFiles: true }),
      server("asks", true, { ...run, approveInApp: true }),
      server("lab", false, { ...none, interactiveShells: true }),
      // Approving each call gives nothing by itself.
      server("nothing", true, { ...none, approveInApp: true }),
    ],
    clusters: [
      { folder: null, id: "shop", access: run, guarded: true, environment: PROD_NAME },
      { folder: null, id: "quiet", access: { ...none, readFiles: true }, guarded: true, environment: PROD_NAME },
    ],
  };
  const named = (places) => places.map((about) => `${about.kind} ${about.kind === "cluster" ? about.cluster.id : about.server.id}`);
  const readOnly = loosened(listing, { kind: "readOnly", on: false });
  assert.deepEqual(named(readOnly), ["server runs", "containers runs", "server asks", "server lab", "cluster shop"]);
  assert.deepEqual(named(readOnly.filter(isGuarded)), ["server runs", "containers runs", "server asks", "cluster shop"]);
  // Where each call is approved anyway, nothing stops being asked about.
  assert.deepEqual(named(loosened(listing, { kind: "approveEveryWrite", on: false })), [
    "server runs",
    "containers runs",
    "server lab",
    "cluster shop",
  ]);
  for (const rule of [
    { kind: "readOnly", on: true },
    { kind: "approveEveryWrite", on: true },
    { kind: "approvalWaitSeconds", seconds: 10 },
    { kind: "approvalNotice", on: false },
  ]) {
    assert.deepEqual(loosened(listing, rule), [], `${rule.kind} loosens nothing`);
  }
});

test("the time left is a clock that never goes under zero", () => {
  assert.equal(clock(120_000), "2:00");
  assert.equal(clock(117_001), "1:58");
  assert.equal(clock(9_000), "0:09");
  assert.equal(clock(600_000), "10:00");
  assert.equal(clock(-5), "0:00");
});
