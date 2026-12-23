// The prompts' logic that needs no window (src/prompts.ts, SSH-22): the queue of questions and
// what each dialog says, in both languages.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import { followPrompts, NO_PROMPTS, promptTexts, withEvent, withoutPrompt, withPending } from "../src/prompts.ts";

const QUESTIONS = [
  { kind: "unknownHost", hop: 1, host: "web-1", port: 2222, algorithm: "ssh-ed25519", fingerprint: "SHA256:abc", postQuantum: false },
  { kind: "keyPassphrase", hop: 0, keyFile: "C:\\Users\\ops\\.ssh\\id_ed25519", retry: false, canKeep: true, canRemember: true },
  { kind: "keyPassphrase", hop: 0, keyFile: "/home/ops/.ssh/id_ed25519", retry: true, canKeep: false, canRemember: false },
  { kind: "password", hop: 2, user: "ops", host: "db-1" },
  { kind: "proxyPassword", user: "proxyuser", host: "proxy.example" },
  { kind: "challenge", hop: 0, host: "web-1", instructions: "Two-factor", prompt: "Code: ", echo: true },
  { kind: "challenge", hop: 0, host: "web-1", instructions: "", prompt: "Password: ", echo: false },
  { kind: "anotherConnection", host: "web-1", port: 22, user: "ops", limit: 10 },
  { kind: "toolBeforeConnecting", tool: "vpn", program: "vpn-up.exe", folder: "C:\teams\ops" },
];

/** A new host that shows its post-quantum hybrid key (ADR-029). */
const HYBRID_HOST = { kind: "unknownHost", hop: 0, host: "web-1", port: 22, algorithm: "ssh-mldsa44-ed25519", fingerprint: "SHA256:abc", postQuantum: true };

function prompt(id, question = QUESTIONS[0]) {
  return { id, connection: "Web 1", question };
}

test("a question joins the queue once, last, and leaves it when withdrawn or answered", () => {
  let queue = NO_PROMPTS;
  queue = withEvent(queue, { event: "asked", prompt: prompt(1) });
  queue = withEvent(queue, { event: "asked", prompt: prompt(2) });
  queue = withEvent(queue, { event: "asked", prompt: prompt(1) });
  assert.deepEqual(queue.map((p) => p.id), [1, 2]);
  queue = withEvent(queue, { event: "withdrawn", id: 1 });
  assert.deepEqual(queue.map((p) => p.id), [2]);
  queue = withoutPrompt(queue, 2);
  assert.deepEqual(queue, []);
  // Withdrawing what is not there changes nothing.
  assert.deepEqual(withEvent(queue, { event: "withdrawn", id: 9 }), []);
});

test("a page that starts again adds what is waiting, oldest first, without twice", () => {
  const queue = withPending([prompt(3)], [prompt(1), prompt(3), prompt(2)]);
  assert.deepEqual(queue.map((p) => p.id), [1, 2, 3]);
});

test("a new host's post-quantum hybrid key is called one, and a classical key is not", () => {
  assert.equal(promptTexts("Web 1", QUESTIONS[0]).detail.key, "prompts.unknownHost.fingerprint");
  assert.equal(promptTexts("Web 1", HYBRID_HOST).detail.key, "prompts.unknownHost.fingerprintPostQuantum");
});

test("every question has its texts in English and Spanish, naming the connection and the hop from 1", () => {
  for (const locale of LOCALES) {
    const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
    for (const question of [...QUESTIONS, HYBRID_HOST]) {
      const shown = promptTexts("Web 1", question);
      for (const part of [shown.title, shown.body, shown.detail, shown.field, shown.retry, shown.action, shown.keep, shown.remember]) {
        if (part === null) continue;
        assert.ok(texts[part.key], `${locale}: ${part.key}`);
        for (const name of Object.keys(part.values)) {
          assert.ok(texts[part.key].includes(`{{${name}}}`), `${locale}: ${part.key} {{${name}}}`);
        }
      }
      assert.equal(shown.body.values.connection, "Web 1", question.kind);
      if ("hop" in question) assert.equal(shown.body.values.hop, String(question.hop + 1), question.kind);
    }
  }
});

test("only a server's key, a second connection and a team folder's tool are accepted; the rest take a secret", () => {
  const takes = QUESTIONS.map((question) => promptTexts("c", question).takes);
  assert.deepEqual(takes, [
    { kind: "accept" },
    { kind: "secret", shown: false },
    { kind: "secret", shown: false },
    { kind: "secret", shown: false },
    { kind: "secret", shown: false },
    { kind: "secret", shown: true },
    { kind: "secret", shown: false },
    { kind: "accept" },
    { kind: "accept" },
  ]);
});

test("a team folder's tool names the folder and the program it starts", () => {
  const shown = promptTexts("Web 1", QUESTIONS[8]);
  assert.deepEqual(shown.body.values, { connection: "Web 1", tool: "vpn", folder: "C:\teams\ops" });
  assert.deepEqual(shown.detail?.values, { program: "vpn-up.exe" });
});

test("a dialog shows the fingerprint, the key file and the server's own words as given", () => {
  const host = promptTexts("c", QUESTIONS[0]);
  assert.deepEqual(host.detail?.values, { algorithm: "ssh-ed25519", fingerprint: "SHA256:abc" });
  assert.equal(host.field, null);
  assert.deepEqual(promptTexts("c", QUESTIONS[1]).detail?.values, { file: "C:\\Users\\ops\\.ssh\\id_ed25519" });
  assert.equal(promptTexts("c", QUESTIONS[1]).retry, null);
  assert.ok(promptTexts("c", QUESTIONS[2]).retry, "a retry says the passphrase was wrong");
  assert.equal(promptTexts("c", QUESTIONS[5]).serverText, "Two-factor\nCode: ");
  assert.equal(promptTexts("c", QUESTIONS[6]).serverText, "Password: ");
});

test("a key's passphrase may keep the key unlocked until the app closes, where offered alone", () => {
  const offered = QUESTIONS.map((question) => promptTexts("c", question).keep?.key ?? null);
  // Only the first passphrase question offers it (`canKeep`); no other question has the choice.
  assert.deepEqual(offered, [null, "prompts.keyPassphrase.keep", null, null, null, null, null, null, null]);
});

test("a key's passphrase may also be remembered in the keychain, only where offered with keeping", () => {
  const offered = QUESTIONS.map((question) => promptTexts("c", question).remember?.key ?? null);
  assert.deepEqual(offered, [null, "prompts.keyPassphrase.remember", null, null, null, null, null, null, null]);
  const noKeychain = { ...QUESTIONS[1], canRemember: false };
  assert.equal(promptTexts("c", noKeychain).remember, null);
});

test("a password whose reference is the keychain may be remembered there, unticked, only where offered", () => {
  const offered = { kind: "password", hop: 0, user: "ops", host: "db-1", canRemember: true };
  const notOffered = { ...offered, canRemember: false };
  assert.equal(promptTexts("c", offered).remember?.key, "prompts.password.remember");
  assert.equal(promptTexts("c", offered).keep, null, "a password is not a key to keep unlocked");
  assert.equal(promptTexts("c", notOffered).remember, null);
});

const settled = () => new Promise((done) => setImmediate(done));

/** A core with questions and a window following them: a question reaches the window only once its
 *  listener has registered, and the questions waiting are taken when they are asked for, their
 *  answer let through by hand. */
function followedPrompts(...ids) {
  const core = { waiting: ids.map((id) => ({ id })), heard: null, register: null, answers: [], queue: NO_PROMPTS };
  core.ask = (id) => {
    core.waiting = [...core.waiting, { id }];
    core.heard?.({ event: "asked", prompt: { id } });
  };
  core.withdraw = (id) => {
    core.waiting = core.waiting.filter((prompt) => prompt.id !== id);
    core.heard?.({ event: "withdrawn", id });
  };
  core.answerAll = async () => {
    await settled();
    while (core.answers.length > 0) {
      core.answers.shift()();
      await settled();
    }
  };
  core.stop = followPrompts(
    (heard) =>
      new Promise((registered) => {
        core.register = () => {
          core.heard = heard;
          registered(() => (core.heard = null));
        };
      }),
    () => {
      const taken = core.waiting;
      return new Promise((answered) => core.answers.push(() => answered(taken)));
    },
    (next) => (core.queue = next(core.queue)),
  );
  core.shown = () => core.queue.map((prompt) => prompt.id);
  return core;
}

test("a question asked while the window was starting to listen is shown", async () => {
  const core = followedPrompts(1);
  await core.answerAll();
  core.ask(2); // Told to nobody: the listener is not registered yet.
  core.register();
  await core.answerAll();
  assert.deepEqual(core.shown(), [1, 2]);
});

test("a question withdrawn while the waiting ones were on their way does not come back", async () => {
  const core = followedPrompts(1, 2);
  core.register();
  await settled();
  core.withdraw(1);
  await core.answerAll();
  assert.deepEqual(core.shown(), [2]);
});

test("a window that closes lets its listener go", async () => {
  const core = followedPrompts();
  core.register();
  await core.answerAll();
  core.stop();
  await settled();
  assert.equal(core.heard, null);
});
