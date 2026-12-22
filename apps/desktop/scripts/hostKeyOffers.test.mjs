// What a session says of the post-quantum host keys its servers proved (src/hostKeyOffers.ts,
// ADR-029, SSH-219).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { offerId, offersShown, offerText } from "../src/hostKeyOffers.ts";

const offer = (hop, fingerprint, place = { kind: "appFile" }) => ({ hop, host: `host-${hop}`, port: 22, fingerprint, place });
const LOCALES = ["en", "es"].map((locale) =>
  JSON.parse(readFileSync(new URL(`../src/locales/${locale}/shell.json`, import.meta.url), "utf8")),
);
/** A text as each locale says it, with its values in place. */
const said = ({ key, values }) =>
  LOCALES.map((locale) => {
    const text = key.split(".").reduce((table, part) => table[part], locale);
    return text.replace(/{{(\w+)}}/g, (_, name) => values[name] ?? assert.fail(`${key} has no ${name}`));
  });

test("before it is added, an offer names the host, the key and the SpelaionDB versions that will refuse it", () => {
  for (const text of said(offerText(offer(1, "SHA256:abc")))) {
    for (const part of ["host-1", "SHA256:abc", "SpelaionDB", "0.21.0"]) assert.ok(text.includes(part), `${part}: ${text}`);
  }
});

test("a team's host names the team's file, and says the same of SpelaionDB", () => {
  const place = { kind: "teamFile", file: "/team/.spelaion/known_hosts", line: "host-1 ssh-mldsa44-ed25519 AAAA" };
  for (const text of said(offerText(offer(1, "SHA256:abc", place)))) {
    for (const part of ["host-1", "SHA256:abc", place.file, "SpelaionDB", "0.21.0"]) assert.ok(text.includes(part), `${part}: ${text}`);
  }
});

test("an offer dismissed stays dismissed when another hop's comes, and a new key of its hop shows", () => {
  const dismissed = new Set([offerId(offer(1, "SHA256:abc"))]);
  const offers = [offer(1, "SHA256:abc"), offer(2, "SHA256:abc")];
  assert.deepEqual(offersShown(offers, new Set()), offers);
  assert.deepEqual(offersShown(offers, dismissed), [offers[1]]);
  assert.deepEqual(offersShown([offer(1, "SHA256:def")], dismissed), [offer(1, "SHA256:def")]);
});
