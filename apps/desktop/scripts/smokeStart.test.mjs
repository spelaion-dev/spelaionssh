// How the CDP driver starts the app (SSH-419): the page is listed over a connection that was open
// already, and a new one to it may be refused a while, as Windows does when another program has
// used up the computer's ports. The app here is a stand-in, Node itself, that lists a page and
// drops the first connections to it: nobody else's connections are touched.
import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { cdp, openPage } from "../smoke/drivers.mjs";

/** Lists one page on `STAND_IN_PORT`, drops the first `STAND_IN_DROPS` connections to it, and
 *  answers every call of the others. Its process is written in `STAND_IN_FILE`. */
const APP = `
const { createServer } = require("node:http");
const { createHash } = require("node:crypto");
const { writeFileSync } = require("node:fs");
const { STAND_IN_PORT: port, STAND_IN_DROPS: drops, STAND_IN_FILE: file } = process.env;
let tries = 0;
const count = () => writeFileSync(file, JSON.stringify({ pid: process.pid, tries }));
const server = createServer((request, response) => {
  response.end(JSON.stringify(request.url === "/json" ? [{ id: "1", type: "page", url: "http://tauri.localhost/", webSocketDebuggerUrl: \`ws://127.0.0.1:\${port}/devtools/page/1\` }] : { Browser: "a stand-in" }));
});
server.on("upgrade", (request, socket) => {
  tries += 1;
  count();
  socket.on("error", () => {});
  if (tries <= Number(drops)) return socket.destroy();
  const accept = createHash("sha1").update(request.headers["sec-websocket-key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest("base64");
  socket.write(\`HTTP/1.1 101 Switching Protocols\\r\\nUpgrade: websocket\\r\\nConnection: Upgrade\\r\\nSec-WebSocket-Accept: \${accept}\\r\\n\\r\\n\`);
  socket.on("data", (frame) => {
    // One short masked text frame at a time is all that this test sends.
    if ((frame[0] & 15) !== 1) return socket.end();
    const length = frame[1] & 127;
    const at = length === 126 ? 4 : 2;
    const size = length === 126 ? frame.readUInt16BE(2) : length;
    const text = Buffer.from(frame.subarray(at + 4, at + 4 + size).map((byte, i) => byte ^ frame[at + (i % 4)]));
    const answer = Buffer.from(JSON.stringify({ id: JSON.parse(text).id, result: { result: { value: "driven" } } }));
    socket.write(Buffer.concat([Buffer.from([0x81, answer.length]), answer]));
  });
});
server.listen(Number(port), "127.0.0.1", count);
// It ends on its own, whatever becomes of the test.
setTimeout(() => process.exit(), 60_000);
`;

/** A port nothing listens on. */
function freePort() {
  return new Promise((resolve, reject) => {
    const server = createServer().on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

/** Starts the stand-in, which drops its first `drops` connections; `state()` is what it wrote. */
async function start(t, drops, options) {
  const folder = mkdtempSync(join(tmpdir(), "spelaion-start-"));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const program = join(folder, "app.cjs");
  const file = join(folder, "state.json");
  writeFileSync(program, APP);
  const port = await freePort();
  // Off the screen, so that Windows opens no console for it.
  const { NODE_OPTIONS: _runner, ...rest } = process.env;
  const env = {
    ...rest,
    NODE_OPTIONS: `--require "${program.replaceAll("\\", "/")}"`,
    SPELAION_E2E_OFFSCREEN: "1",
    STAND_IN_PORT: String(port),
    STAND_IN_DROPS: String(drops),
    STAND_IN_FILE: file,
  };
  const said = [];
  const driver = cdp({ app: process.execPath, env, port, log: (line) => said.push(line), ...options });
  return { driver, state: () => JSON.parse(readFileSync(file, "utf8")), said };
}

const runs = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

test("a page whose first connections are refused is driven all the same", async (t) => {
  const { driver: starting, state } = await start(t, 3);
  const driver = await starting;
  try {
    assert.equal(await driver.evaluate("anything"), "driven");
    assert.equal(state().tries, 4);
  } finally {
    await driver.quit();
  }
});

test("a page that never takes a connection fails, saying which and why, and its app is ended", async (t) => {
  const { driver, state, said } = await start(t, Infinity, { startMs: 1_500 });
  await assert.rejects(driver, (error) => {
    assert.match(error.message, /the app's page over CDP: could not connect to the page http:\/\/tauri\.localhost\/ at ws:\/\/127\.0\.0\.1:\d+\/devtools\/page\/1: the browser takes connections, and refused or dropped this one$/);
    return true;
  });
  const { pid, tries } = state();
  assert.ok(tries > 1, `${tries} tries`);
  assert.equal(runs(pid), false, "the app was left open");
  assert.ok(said.some((line) => line.startsWith("the app exited with")), said.join("\n"));
});

test("a connection the system refuses says the system's own reason", async () => {
  const port = await freePort();
  await assert.rejects(openPage({ url: "http://tauri.localhost/", webSocketDebuggerUrl: `ws://127.0.0.1:${port}/devtools/page/1` }), /: connect ECONNREFUSED 127\.0\.0\.1:\d+$/);
});
