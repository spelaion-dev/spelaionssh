// The known hosts page's logic (src/knownHosts.ts, SSH-132).
import assert from "node:assert/strict";
import { test } from "node:test";
import { matches, pageOf } from "../src/knownHosts.ts";

const line = (n, kind, hosts, fingerprint = `SHA256:fp${n}`) => ({
  line: n,
  text: `${hosts} ssh-ed25519 K${n}`,
  kind,
  hosts,
  algorithm: "ssh-ed25519",
  fingerprint,
  problem: null,
});

const listing = {
  app: { file: "/app/known_hosts", problem: null, lines: [line(1, "key", "web"), line(2, "certAuthority", "*.lab"), line(3, "revoked", "old"), line(4, "unknown", "x")] },
  user: { file: "/home/ana/.ssh/known_hosts", problem: null, lines: [line(1, "key", "db"), line(2, "revoked", "gone")] },
  teams: [{ file: "/work/infra/.spelaion/known_hosts", problem: null, lines: [line(5, "key", "bastion")] }],
};

test("the app's keys and authorities can be removed; the rest is read-only, revoked lines together", () => {
  const page = pageOf(listing, "");
  assert.deepEqual(page.accepted.map((l) => l.hosts), ["web", "x"]);
  assert.deepEqual(page.authorities.map((l) => l.hosts), ["*.lab"]);
  assert.deepEqual(
    page.revoked.map((r) => [r.file, r.line.hosts]),
    [
      ["/app/known_hosts", "old"],
      ["/home/ana/.ssh/known_hosts", "gone"],
    ],
  );
  assert.deepEqual(
    page.readOnly.map((f) => [f.kind, f.lines.map((l) => l.hosts)]),
    [
      ["user", ["db"]],
      ["team", ["bastion"]],
    ],
  );
  assert.equal(page.appFile, "/app/known_hosts");
});

test("the search narrows every part by hosts, type and fingerprint, every word together", () => {
  const page = pageOf(listing, "fp1");
  assert.deepEqual(page.accepted.map((l) => l.hosts), ["web"]);
  assert.deepEqual(page.readOnly[0].lines.map((l) => l.hosts), ["db"]);
  assert.equal(page.authorities.length, 0);
  assert.ok(matches(line(1, "key", "Web.Example"), "web ED25519"));
  assert.ok(!matches(line(1, "key", "web"), "web rsa"));
  assert.ok(matches({ ...line(1, "key", null), hosts: null }, "sha256"), "a hashed line is found by its key");
});
