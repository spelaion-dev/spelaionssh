// What a session says of its key exchanges, host keys and logins (src/keyExchange.ts, AUTH-10,
// ADR-029): the colour is the key exchanges' alone, and pointed at, the padlock reads each hop's
// three parts in English and Spanish, as the core gave them.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten } from "./check-i18n.mjs";
import { exchangeIndicator, exchangeTone, exchangesLine, hostKeyText, loginText } from "../src/keyExchange.ts";

const t = (key, values) => `${key}${values ? ` ${JSON.stringify(values)}` : ""}`;
const HYBRID = "ssh-mldsa44-ed25519";
const classicalHost = { kind: "key", algorithm: "ssh-ed25519", postQuantum: false };
const hybridHost = { kind: "key", algorithm: HYBRID, postQuantum: true };
const classicalLogin = { kind: "key", algorithm: "ssh-ed25519", postQuantum: false };
const parts = { hostKey: classicalHost, login: classicalLogin };
const pq = { hop: 1, name: "mlkem768x25519-sha256", postQuantum: true, ...parts };
const classical = { hop: 2, name: "curve25519-sha256", postQuantum: false, ...parts };
const old = { hop: 1, name: "diffie-hellman-group14-sha1", postQuantum: false, ...parts };
const agreed = (hops, throughout = false) => ({ hops, throughout });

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
const en = translator("en");
const es = translator("es");

/** The kinds a union of the bindings names, so a new one with no example here fails. */
function kindsOf(type) {
  const bindings = readFileSync(resolve(import.meta.dirname, "../src/bindings.ts"), "utf8");
  const start = bindings.indexOf(`export type ${type} =`);
  assert.ok(start >= 0, type);
  const end = bindings.indexOf("\nexport type", start + 1);
  const body = bindings.slice(start, end).replace(/\/\*[\s\S]*?\*\//g, "");
  return new Set([...body.matchAll(/kind: "(\w+)"/g)].map((match) => match[1]));
}

test("a session with no key exchange shows no padlock", () => {
  assert.equal(exchangeTone([], []), null);
  assert.equal(exchangesLine(t, []), null);
  assert.equal(exchangeIndicator(t, agreed([]), []), null);
});

test("green only when every hop's exchange is post-quantum, amber when one is not", () => {
  assert.equal(exchangeTone([pq], []), "postQuantum");
  assert.equal(exchangeTone([{ ...classical, hop: 1 }], []), "classical");
  // One classical hop is enough: what is recorded there can be read later.
  assert.equal(exchangeTone([pq, classical], []), "classical");
  assert.equal(exchangeTone([pq, { ...pq, hop: 2 }], []), "postQuantum");
});

test("the colour is the key exchanges' alone: a classical host key or login keeps it green", () => {
  const hybridEverywhere = { ...pq, hostKey: hybridHost, login: { kind: "key", algorithm: HYBRID, postQuantum: true } };
  assert.equal(exchangeTone([pq], []), "postQuantum");
  assert.equal(exchangeTone([hybridEverywhere], []), "postQuantum");
  assert.equal(exchangeTone([{ ...hybridEverywhere, postQuantum: false }], []), "classical");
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

test("the padlock's label follows the tone, and its detail says what it means and each hop's parts", () => {
  const good = exchangeIndicator(t, agreed([pq]), []);
  assert.equal(good.tone, "postQuantum");
  assert.equal(good.label, "shell:session.keyExchangePostQuantum");
  const lines = good.detail.split("\n");
  assert.deepEqual(lines.length, 2);
  assert.match(lines[0], /^shell:session\.keyExchangePostQuantumDetail$/);
  assert.match(lines[1], /^shell:session\.hopParts .*mlkem768x25519-sha256.*hostKeyClassical.*loginKeyClassical/);
  const mixed = exchangeIndicator(t, agreed([pq, classical]), []);
  assert.equal(mixed.tone, "classical");
  assert.equal(mixed.label, "shell:session.keyExchangeClassical");
  const [meaning, first, second] = mixed.detail.split("\n");
  assert.equal(meaning, "shell:session.keyExchangeClassicalDetail");
  assert.match(first, /hopPartsAt .*"hop":1.*mlkem768x25519-sha256/);
  assert.match(second, /hopPartsAt .*"hop":2.*curve25519-sha256/);
  const weak = exchangeIndicator(t, agreed([old]), [old.name, "aes256-cbc"]);
  assert.equal(weak.tone, "legacy");
  assert.equal(weak.label, "shell:session.keyExchangeLegacy");
  assert.match(weak.detail, /keyExchangeLegacyDetail.*diffie-hellman-group14-sha1, aes256-cbc/);
});

test("post-quantum throughout is said only when the core says so", () => {
  const without = exchangeIndicator(t, agreed([pq], false), []);
  assert.doesNotMatch(without.detail, /postQuantumThroughout/);
  const withIt = exchangeIndicator(t, agreed([pq], true), []);
  assert.match(withIt.detail.split("\n").at(-1), /^shell:session\.postQuantumThroughout$/);
});

/** Every host key the core can say, one of each kind: the case, what it reads in English and
 *  in Spanish. */
const HOST_KEYS = [
  ["a hybrid host key", hybridHost, `${HYBRID}, post-quantum`, `${HYBRID}, poscuántica`],
  ["a classical host key", classicalHost, "ssh-ed25519, not post-quantum", "ssh-ed25519, no poscuántica"],
  [
    "a certificate with a hybrid authority",
    { kind: "certificate", algorithm: HYBRID, authority: HYBRID, postQuantum: true },
    `a certificate of a ${HYBRID} key from a ${HYBRID} authority, post-quantum`,
    `un certificado de una clave ${HYBRID} de una autoridad ${HYBRID}, poscuántico`,
  ],
  [
    "a certificate with a classical authority",
    { kind: "certificate", algorithm: HYBRID, authority: "ssh-ed25519", postQuantum: false },
    `a certificate of a ${HYBRID} key from a ssh-ed25519 authority, not post-quantum`,
    `un certificado de una clave ${HYBRID} de una autoridad ssh-ed25519, no poscuántico`,
  ],
  [
    "a pinned hybrid key under a classical authority",
    { kind: "classicalAuthorityTrusted", algorithm: HYBRID },
    `${HYBRID}, not post-quantum while a classical certificate authority is trusted for this host`,
    `${HYBRID}, no poscuántica mientras se confíe en una autoridad de certificación clásica para este host`,
  ],
];

/** Every login the core can say, one of each kind. */
const LOGINS = [
  ["a hybrid key", { kind: "key", algorithm: HYBRID, postQuantum: true }, `key ${HYBRID}, post-quantum`, `clave ${HYBRID}, poscuántica`],
  ["a classical key", classicalLogin, "key ssh-ed25519, not post-quantum", "clave ssh-ed25519, no poscuántica"],
  [
    "a certificate with a hybrid authority",
    { kind: "certificate", algorithm: HYBRID, authority: HYBRID, postQuantum: true },
    `a certificate of a ${HYBRID} key from a ${HYBRID} authority, post-quantum`,
    `un certificado de una clave ${HYBRID} de una autoridad ${HYBRID}, poscuántico`,
  ],
  [
    "a certificate with a classical authority",
    { kind: "certificate", algorithm: "ssh-ed25519", authority: "ssh-ed25519", postQuantum: false },
    "a certificate of a ssh-ed25519 key from a ssh-ed25519 authority, not post-quantum",
    "un certificado de una clave ssh-ed25519 de una autoridad ssh-ed25519, no poscuántico",
  ],
  ["a password", { kind: "password" }, "a password, with no key of yours", "una contraseña, sin clave tuya"],
  [
    "keyboard-interactive",
    { kind: "keyboardInteractive" },
    "the server's questions, with no key of yours",
    "las preguntas del servidor, sin clave tuya",
  ],
];

test("every kind of host key and login the bindings name has a case here", () => {
  assert.deepEqual(new Set(HOST_KEYS.map(([, part]) => part.kind)), kindsOf("HostKeyItem"));
  assert.deepEqual(new Set(LOGINS.map(([, part]) => part.kind)), kindsOf("LoginItem"));
});

test("each host key reads right in English and Spanish", () => {
  for (const [what, hostKey, english, spanish] of HOST_KEYS) {
    assert.equal(hostKeyText(en, hostKey), english, what);
    assert.equal(hostKeyText(es, hostKey), spanish, what);
  }
});

test("each login reads right in English and Spanish", () => {
  for (const [what, login, english, spanish] of LOGINS) {
    assert.equal(loginText(en, login), english, what);
    assert.equal(loginText(es, login), spanish, what);
  }
});

test("a hop's three parts read as one line in each language, with its number on a route of several", () => {
  const hop = { ...pq, hostKey: hybridHost, login: { kind: "password" } };
  const one = exchangeIndicator(en, agreed([hop], true), []).detail.split("\n");
  assert.deepEqual(one, [
    "Every key exchange is post-quantum: a recording of this session cannot be read later by breaking classical cryptography alone.",
    `Key exchange: mlkem768x25519-sha256, post-quantum. Host key: ${HYBRID}, post-quantum. Your login: a password, with no key of yours.`,
    "Every key exchange, host key and key of yours is post-quantum: the session is post-quantum throughout.",
  ]);
  const spanish = exchangeIndicator(es, agreed([hop], true), []).detail.split("\n");
  assert.deepEqual(spanish, [
    "Todos los intercambios de claves son poscuánticos: una grabación de esta sesión no podrá leerse más adelante rompiendo solo la criptografía clásica.",
    `Intercambio de claves: mlkem768x25519-sha256, poscuántico. Clave del host: ${HYBRID}, poscuántica. Tu inicio de sesión: una contraseña, sin clave tuya.`,
    "Todos los intercambios de claves, claves de host y claves tuyas son poscuánticos: la sesión es poscuántica de principio a fin.",
  ]);
  const route = exchangeIndicator(en, agreed([pq, classical]), []).detail.split("\n");
  assert.equal(
    route[2],
    "Hop 2: key exchange curve25519-sha256, not post-quantum; host key ssh-ed25519, not post-quantum; your login key ssh-ed25519, not post-quantum.",
  );
  assert.match(exchangeIndicator(es, agreed([pq, classical]), []).detail.split("\n")[1], /^Salto 1: intercambio de claves mlkem768x25519-sha256, poscuántico; clave del host ssh-ed25519, no poscuántica; tu inicio de sesión clave ssh-ed25519, no poscuántica\.$/);
});

test("no text calls a session safe against quantum computers", () => {
  for (const locale of ["en", "es"]) {
    const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
    for (const [key, text] of Object.entries(texts)) {
      assert.doesNotMatch(text, /quantum[- ](safe|proof)|seguro? (frente|contra) (los )?(ordenadores|computadores) cuánticos/i, `${locale}: ${key}`);
    }
  }
});
