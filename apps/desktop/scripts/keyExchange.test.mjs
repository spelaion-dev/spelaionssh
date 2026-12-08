// What a session says of its key exchanges (src/keyExchange.ts, AUTH-10).
import assert from "node:assert/strict";
import { test } from "node:test";
import { exchangeIndicator, exchangeTone, exchangesLine } from "../src/keyExchange.ts";

const t = (key, values) => `${key}${values ? ` ${JSON.stringify(values)}` : ""}`;
const pq = { hop: 1, name: "mlkem768x25519-sha256", postQuantum: true };
const classical = { hop: 2, name: "curve25519-sha256", postQuantum: false };
const old = { hop: 1, name: "diffie-hellman-group14-sha1", postQuantum: false };

test("a session with no key exchange shows no padlock", () => {
  assert.equal(exchangeTone([], []), null);
  assert.equal(exchangesLine(t, []), null);
  assert.equal(exchangeIndicator(t, [], []), null);
});

test("green only when every hop's exchange is post-quantum, amber when one is not", () => {
  assert.equal(exchangeTone([pq], []), "postQuantum");
  assert.equal(exchangeTone([{ ...classical, hop: 1 }], []), "classical");
  // One classical hop is enough: what is recorded there can be read later.
  assert.equal(exchangeTone([pq, classical], []), "classical");
  assert.equal(exchangeTone([pq, { ...pq, hop: 2 }], []), "postQuantum");
});

test("a legacy algorithm is the worst: red, whatever the key exchange is", () => {
  assert.equal(exchangeTone([old], [old.name, "aes256-cbc"]), "legacy");
  // A legacy cipher with a post-quantum exchange is still legacy.
  assert.equal(exchangeTone([pq], ["3des-cbc"]), "legacy");
});

test("a route of several hops says which hop, a direct one only the exchange", () => {
  assert.match(exchangesLine(t, [pq]), /^shell:session\.exchangePostQuantum/);
  const line = exchangesLine(t, [pq, classical]);
  assert.equal(line.split("; ").length, 2);
  assert.match(line, /exchangeAtHop .*"hop":1.*exchangePostQuantum/);
  assert.match(line, /exchangeAtHop .*"hop":2.*exchangeClassical/);
});

test("the padlock's label and detail follow the tone and name what was agreed", () => {
  const good = exchangeIndicator(t, [pq], []);
  assert.equal(good.tone, "postQuantum");
  assert.equal(good.label, "shell:session.keyExchangePostQuantum");
  assert.match(good.detail, /keyExchangePostQuantumDetail.*mlkem768x25519-sha256/);
  const mixed = exchangeIndicator(t, [pq, classical], []);
  assert.equal(mixed.tone, "classical");
  assert.equal(mixed.label, "shell:session.keyExchangeClassical");
  assert.match(mixed.detail, /keyExchangeClassicalDetail.*mlkem768x25519-sha256.*curve25519-sha256/);
  const weak = exchangeIndicator(t, [old], [old.name, "aes256-cbc"]);
  assert.equal(weak.tone, "legacy");
  assert.equal(weak.label, "shell:session.keyExchangeLegacy");
  assert.match(weak.detail, /keyExchangeLegacyDetail.*diffie-hellman-group14-sha1, aes256-cbc/);
});
