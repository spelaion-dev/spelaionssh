// The network profile editor's logic that needs no window (src/profiles.ts, SSH-36).
import assert from "node:assert/strict";
import { test } from "node:test";
import { EMPTY_PROFILE, NEW_BEFORE, NEW_HOP, NEW_PROXY, profileFieldsOf, profileFormOf, proxyHasPassword } from "../src/profiles.ts";

const hop = (host, extra = {}) => ({ ...NEW_HOP, host, user: "ana", ...extra });

test("a profile of a proxy and two hops saves what was typed, in order", () => {
  const form = {
    ...EMPTY_PROFILE,
    name: " eu/bastion ",
    connectTimeout: "20",
    proxy: { ...NEW_PROXY, host: " proxy.corp ", user: "u", password: " prompt " },
    hops: [hop(" b1 ", { port: "2222", identityFile: "~/.ssh/k" }), hop("b2")],
  };
  assert.deepEqual(profileFieldsOf(form), {
    ok: {
      name: "eu/bastion",
      fields: {
        connectTimeout: 20,
        keepaliveInterval: null,
        keepaliveCount: null,
        before: null,
        proxy: { kind: "socks5", host: "proxy.corp", port: 1080, user: "u", password: "prompt" },
        hops: [
          { host: "b1", port: 2222, user: "ana", auth: ["agent"], identityFile: "~/.ssh/k", password: null, command: null },
          { host: "b2", port: null, user: "ana", auth: ["agent"], identityFile: null, password: null, command: null },
        ],
      },
    },
  });
});

test("a SOCKS4 proxy saves its user id and never a password, even one typed before choosing it", () => {
  const proxy = { ...NEW_PROXY, host: "proxy.corp", user: " ops ", password: "keychain" };
  const saved = (kind) => profileFieldsOf({ ...EMPTY_PROFILE, name: "p", hops: [], proxy: { ...proxy, kind } }).ok.fields.proxy;
  assert.deepEqual(saved("socks4"), { kind: "socks4", host: "proxy.corp", port: 1080, user: "ops", password: null });
  assert.equal(saved("socks5").password, "keychain", "back to SOCKS5, what was typed is still there");
  assert.deepEqual(["socks5", "socks4", "http"].map(proxyHasPassword), [true, false, true]);
});

test("only the first hop keeps a command", () => {
  const form = { ...EMPTY_PROFILE, name: "p", hops: [hop("a", { command: "nc %h %p" }), hop("b", { command: "x" })] };
  const { ok } = profileFieldsOf(form);
  assert.equal(ok.fields.hops[0].command, "nc %h %p");
  assert.equal(ok.fields.hops[1].command, null);
});

test("a program that runs before the route is a profile by itself, each line one argument", () => {
  const alone = { ...EMPTY_PROFILE, name: "vpn", hops: [] };
  const saved = (before) => profileFieldsOf({ ...alone, before: { ...NEW_BEFORE, ...before } });
  assert.deepEqual(saved({ program: " tailscale ", args: "up\n --operator=${user.me} \n$HOME; exit" }).ok.fields.before, {
    program: "tailscale",
    args: ["up", " --operator=${user.me} ", "$HOME; exit"],
    timeout: null,
  });
  assert.equal(saved({ program: "a", timeout: "600" }).ok.fields.before.timeout, 600);
  assert.deepEqual(saved({}), { problem: { field: "beforeProgram" } });
  for (const timeout of ["0", "601", "1.5", "x"]) {
    assert.deepEqual(saved({ program: "a", timeout }), { problem: { field: "beforeTimeout" } }, timeout);
  }
});

test("no argument of a program is lost or made in the editor, an empty one either", () => {
  for (const args of [[], [""], ["", ""], ["a"], ["a", ""], ["", "a"], ["a", "", "b", ""]]) {
    const fields = profileFieldsOf({ ...EMPTY_PROFILE, name: "vpn", hops: [], before: { ...NEW_BEFORE, program: "a" } }).ok.fields;
    const form = profileFormOf("vpn", { ...fields, before: { program: "a", args, timeout: null } });
    assert.deepEqual(profileFieldsOf(form).ok.fields.before.args, args, JSON.stringify(args));
  }
  const typed = (args) => profileFieldsOf({ ...EMPTY_PROFILE, name: "vpn", hops: [], before: { ...NEW_BEFORE, program: "a", args } });
  assert.deepEqual(typed("up\n").ok.fields.before.args, ["up"], "the end of the last line is not an argument");
});

test("each field to fix is named, a hop's by its place", () => {
  const ok = { ...EMPTY_PROFILE, name: "p", hops: [hop("a")] };
  for (const name of ["", "a b", "../x", "a//b", "/a"]) {
    assert.deepEqual(profileFieldsOf({ ...ok, name }), { problem: { field: "name" } }, name);
  }
  assert.deepEqual(profileFieldsOf({ ...ok, hops: [] }), { problem: { field: "hops" } });
  assert.ok("ok" in profileFieldsOf({ ...ok, hops: [], proxy: { ...NEW_PROXY, host: "p" } }), "a proxy alone is a route");
  assert.deepEqual(profileFieldsOf({ ...ok, proxy: NEW_PROXY }), { problem: { field: "proxyHost" } });
  assert.deepEqual(profileFieldsOf({ ...ok, proxy: { ...NEW_PROXY, host: "p", port: "0" } }), { problem: { field: "proxyPort" } });
  assert.deepEqual(profileFieldsOf({ ...ok, hops: [hop("a"), hop("")] }), { problem: { field: "hopHost", hop: 1 } });
  assert.deepEqual(profileFieldsOf({ ...ok, hops: [hop("a", { port: "x" })] }), { problem: { field: "hopPort", hop: 0 } });
  assert.deepEqual(profileFieldsOf({ ...ok, hops: [hop("a", { user: " " })] }), { problem: { field: "hopUser", hop: 0 } });
  const noAuth = hop("a", { auth: NEW_HOP.auth.map((s) => ({ ...s, on: false })) });
  assert.deepEqual(profileFieldsOf({ ...ok, hops: [noAuth] }), { problem: { field: "hopAuth", hop: 0 } });
  assert.deepEqual(profileFieldsOf({ ...ok, keepaliveCount: "1001" }), { problem: { field: "keepaliveCount" } });
});

test("a profile's file reads into the form and back unchanged", () => {
  const fields = {
    connectTimeout: 20,
    keepaliveInterval: 0,
    keepaliveCount: null,
    before: { program: "~/bin/vpn", args: ["up", "--name=two words"], timeout: 45 },
    proxy: { kind: "http", host: "p", port: 3128, user: null, password: null },
    hops: [{ host: "b1", port: null, user: "ana", auth: ["key", "agent"], identityFile: null, password: "keychain", command: null }],
  };
  const form = profileFormOf("eu", fields);
  assert.equal(form.name, "eu");
  assert.deepEqual(form.hops[0].auth.filter((s) => s.on).map((s) => s.method), ["key", "agent"]);
  assert.deepEqual(profileFieldsOf(form).ok.fields, fields);
});
