// The page's logic that needs no window (docs/agent-map/desktop-and-terminal.md, "Tests").
// Node runs the TypeScript sources directly, by stripping their types.
import assert from "node:assert/strict";
import { test } from "node:test";
import { chosenLanguage, systemLanguage } from "../src/language.ts";
import { AGENTS, CONNECTIONS, CONTAINERS, HIDDEN, KUBERNETES, pressed, toggled } from "../src/sidePanel.ts";

test("the interface takes the first of the system's languages that it has", () => {
  assert.equal(systemLanguage(["es-ES", "en-US"]), "es");
  assert.equal(systemLanguage(["es-419"]), "es");
  assert.equal(systemLanguage(["fr-FR", "es-MX", "en"]), "es");
  assert.equal(systemLanguage(["en-GB", "es"]), "en");
  assert.equal(systemLanguage(["ES"]), "es");
});

test("a system in neither language gets English", () => {
  assert.equal(systemLanguage(["fr-FR", "de"]), "en");
  assert.equal(systemLanguage([]), "en");
  assert.equal(systemLanguage(["estonian-like-but-not-es"]), "en");
});

test("Ctrl+B hides the side panel and brings it back", () => {
  assert.equal(toggled(CONNECTIONS), HIDDEN);
  assert.equal(toggled(HIDDEN), CONNECTIONS);
  assert.equal(toggled(CONTAINERS), HIDDEN);
  assert.equal(toggled(KUBERNETES), HIDDEN);
  assert.equal(toggled(AGENTS), CONNECTIONS);
});

test("the MCP agents page stands in place of the side panel and leaves for the connections when pressed again", () => {
  assert.equal(pressed(CONNECTIONS, "agents"), AGENTS);
  assert.equal(pressed(HIDDEN, "agents"), AGENTS);
  assert.equal(pressed(AGENTS, "agents"), CONNECTIONS);
  assert.equal(pressed(AGENTS, "transfers").kind, "transfers");
});

test("this machine's containers are a view of the side panel, hidden when pressed again", () => {
  assert.equal(pressed(CONNECTIONS, "containers"), CONTAINERS);
  assert.equal(pressed(CONNECTIONS, "kubernetes"), KUBERNETES);
  assert.equal(pressed(KUBERNETES, "kubernetes"), HIDDEN);
  assert.equal(pressed(CONTAINERS, "containers"), HIDDEN);
  assert.equal(pressed(CONTAINERS, "connections"), CONNECTIONS);
});

test("the settings choose the language, or leave it to the system", () => {
  assert.equal(chosenLanguage("system", ["es-ES", "en"]), "es");
  assert.equal(chosenLanguage("system", ["fr"]), "en");
  assert.equal(chosenLanguage("en", ["es-ES"]), "en");
  assert.equal(chosenLanguage("es", ["en-US"]), "es");
});
