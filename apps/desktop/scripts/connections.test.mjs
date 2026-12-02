// The connections' logic that needs no window (src/connections.ts, SSH-21).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import {
  closed,
  displayName,
  EMPTY_FORM,
  errorDetail,
  fieldsOf,
  formOf,
  movedSelection,
  NO_TABS,
  opened,
  sessionOf,
  sortedForList,
  withSession,
} from "../src/connections.ts";

const server = (id, name, host = "h") => ({
  key: { folder: null, id },
  listing: { kind: "server", name, description: null, protocol: "ssh", host },
});
const broken = (id) => ({ key: { folder: null, id }, listing: { kind: "broken", problem: "p" } });

test("the list is sorted by name as the language sorts it, numbers by value, then by id", () => {
  const list = [server("b", "web 10"), server("a", "Web 2"), broken("db"), server("c", "web 2")];
  assert.deepEqual(
    sortedForList(list, "en").map((c) => c.key.id),
    ["db", "a", "c", "b"],
  );
  assert.equal(displayName(broken("x")), "x");
});

test("the arrows, Home and End move the selection inside the list", () => {
  assert.equal(movedSelection("ArrowDown", -1, 3), 0);
  assert.equal(movedSelection("ArrowDown", 2, 3), 2);
  assert.equal(movedSelection("ArrowUp", 0, 3), 0);
  assert.equal(movedSelection("End", 0, 3), 2);
  assert.equal(movedSelection("Home", 2, 3), 0);
  assert.equal(movedSelection("a", 0, 3), null);
  assert.equal(movedSelection("ArrowDown", -1, 0), null);
});

test("a form saves what was typed, trimmed, and nothing for what was left empty", () => {
  const form = { ...EMPTY_FORM, name: " Web ", host: " web-1.example ", port: "2222", user: " ana ", auth: "key" };
  assert.deepEqual(fieldsOf(form, null), {
    ok: {
      name: "Web",
      protocol: "ssh",
      host: "web-1.example",
      port: 2222,
      user: "ana",
      auth: ["key"],
      identityFile: null,
    },
  });
  assert.deepEqual(fieldsOf({ ...EMPTY_FORM, host: "h" }, null).ok, {
    name: "",
    protocol: "ssh",
    host: "h",
    port: null,
    user: null,
    auth: null,
    identityFile: null,
  });
});

test("a form without a host, or with a port that is not one, names the field to change", () => {
  assert.deepEqual(fieldsOf({ ...EMPTY_FORM, host: "  " }, null), { problem: { field: "host" } });
  for (const port of ["0", "65536", "22a", "-1", "2.5", "1e3"]) {
    assert.deepEqual(fieldsOf({ ...EMPTY_FORM, host: "h", port }, null), { problem: { field: "port" } }, port);
  }
  assert.equal(fieldsOf({ ...EMPTY_FORM, host: "h", port: "65535" }, null).ok.port, 65535);
});

test("a Telnet server saves no user, authentication or key", () => {
  const form = { ...EMPTY_FORM, protocol: "telnet", host: "switch", user: "admin", auth: "password", identityFile: "k" };
  const { ok } = fieldsOf(form, null);
  assert.equal(ok.protocol, "telnet");
  assert.equal(ok.user, null);
  assert.equal(ok.auth, null);
  assert.equal(ok.identityFile, null);
});

test("several methods in the file are kept until another choice is made", () => {
  const fields = { name: "", protocol: "ssh", host: "h", port: null, user: null, auth: ["key", "password"], identityFile: null };
  const form = formOf(fields);
  assert.equal(form.auth, "asFile");
  assert.deepEqual(fieldsOf(form, fields.auth).ok.auth, ["key", "password"]);
  assert.deepEqual(fieldsOf({ ...form, auth: "agent" }, fields.auth).ok.auth, ["agent"]);
  assert.equal(formOf({ ...fields, auth: ["password"] }).auth, "password");
  assert.equal(formOf({ ...fields, auth: null }).auth, "default");
  assert.equal(formOf({ ...fields, port: 2222 }).port, "2222");
});

test("each open adds an active tab; closing the active one activates its neighbour", () => {
  let tabs = opened(NO_TABS, server("a", "A", "a.example"), 1);
  tabs = opened(tabs, server("b", "B"), 2);
  tabs = opened(tabs, server("a", "A"), 3);
  assert.deepEqual(tabs.tabs.map((t) => t.id), [1, 2, 3]);
  assert.equal(tabs.active, 3);
  assert.equal(tabs.tabs[0].host, "a.example");
  assert.deepEqual(tabs.tabs[0].session, { kind: "opening" });
  tabs = { ...tabs, active: 2 };
  tabs = closed(tabs, 2);
  assert.equal(tabs.active, 3, "the one after it");
  tabs = closed(tabs, 3);
  assert.equal(tabs.active, 1, "the one before it");
  assert.deepEqual(closed(tabs, 99), tabs);
});

test("a tab gets its session once the core opened it, or says why it was refused", () => {
  let tabs = opened(opened(NO_TABS, server("a", "A"), 1), server("b", "B"), 2);
  assert.equal(sessionOf(tabs.tabs[0]), null, "still opening");
  tabs = withSession(tabs, 1, { kind: "open", session: 7 });
  tabs = withSession(tabs, 2, { kind: "refused", message: "no" });
  assert.equal(sessionOf(tabs.tabs[0]), 7);
  assert.equal(sessionOf(tabs.tabs[1]), null);
  assert.deepEqual(tabs.tabs[1].session, { kind: "refused", message: "no" });
});

test("every error's text exists in English and Spanish, with its placeholders", () => {
  const errors = [
    { kind: "internal", command: "c" },
    { kind: "noPersonalFolder" },
    { kind: "notFound" },
    { kind: "notPersonal" },
    { kind: "unreadable", detail: "d" },
    { kind: "notSaved", detail: "d" },
    { kind: "notDeleted", detail: "d" },
    { kind: "notOpened", detail: "d" },
    { kind: "notMoved", detail: "d" },
    { kind: "invalidSetting", field: "f", detail: "d" },
  ];
  for (const locale of LOCALES) {
    const path = resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`);
    const texts = flatten(JSON.parse(readFileSync(path, "utf8")));
    for (const error of errors) {
      const { key, values } = errorDetail(error);
      assert.ok(texts[key], `${locale}: ${key}`);
      for (const name of Object.keys(values)) assert.ok(texts[key].includes(`{{${name}}}`), `${locale}: ${key} {{${name}}}`);
    }
  }
  assert.deepEqual(errorDetail({ kind: "notSaved", detail: "x.toml:3: wrong" }).values, { detail: "x.toml:3: wrong" });
});
