// What the question about something already there says (src/existsText.ts, SSH-362).
import assert from "node:assert/strict";
import { test } from "node:test";
import { downloadExists, uploadExists } from "../src/existsText.ts";
import { translator } from "./texts.mjs";

const [en, es] = ["en", "es"].map(translator);
const place = (name, exists) => ({ remote: `/srv/${name}`, exists });

test("a download says where its file is, on this computer, and what would go there", () => {
  assert.deepEqual(downloadExists(en, "report.pdf", "C:\\Downloads\\report.pdf"), {
    title: "report.pdf already exists",
    text: "C:\\Downloads\\report.pdf is already on this computer. What should happen with report.pdf from the server?",
  });
  assert.equal(downloadExists(es, "report.pdf", "/tmp/report.pdf").title, "report.pdf ya existe");
});

test("an upload of one names it; nothing is asked when it is not there", () => {
  assert.deepEqual(uploadExists(en, [place("report.pdf", true)], "/srv"), {
    title: "report.pdf already exists",
    text: "/srv/report.pdf is already on the server. What should happen with report.pdf from this computer?",
  });
  assert.equal(uploadExists(en, [place("report.pdf", false)], "/srv"), null);
});

test("an upload of several is asked once, with how many are there, one or more", () => {
  const several = (t, ...exists) => uploadExists(t, exists.map((there, i) => place(`f${i}`, there)), "/srv");
  assert.deepEqual(several(en, true, false, true), {
    title: "Some of them already exist",
    text: "Already in /srv on the server: 2. Your answer goes for all of them.",
  });
  assert.equal(several(es, true, false)?.text, "Ya están en /srv, en el servidor: 1. La respuesta vale para todos.");
  assert.equal(several(en, false, false), null);
});
