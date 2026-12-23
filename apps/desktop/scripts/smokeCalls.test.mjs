// The smoke test's calls over CDP (SSH-326): smoke/drivers.mjs's `cdpCalls` fails a call at once
// when the page it was sent to closes, instead of waiting out its time.
import { test } from "node:test";
import assert from "node:assert/strict";
import { cdpCalls } from "../smoke/drivers.mjs";

/** A connection that keeps what it is sent, answered by hand. */
class Connection extends EventTarget {
  readyState = WebSocket.OPEN;
  sent = [];
  send(text) {
    this.sent.push(JSON.parse(text));
  }
  answer(message) {
    this.dispatchEvent(new MessageEvent("message", { data: JSON.stringify(message) }));
  }
  end() {
    this.readyState = WebSocket.CLOSED;
    this.dispatchEvent(new Event("close"));
  }
}

const connected = (calls) => {
  const socket = new Connection();
  calls.listen(socket);
  return socket;
};

test("a call is answered by its own answer, an error included", async () => {
  const calls = cdpCalls();
  const socket = connected(calls);
  const first = calls.call(socket, "Runtime.evaluate", { expression: "1" });
  const second = calls.call(socket, "Page.nothing");
  socket.answer({ method: "Inspector.detached", params: {} });
  socket.answer({ id: socket.sent[1].id, error: { message: "no such method" } });
  socket.answer({ id: socket.sent[0].id, result: { value: 1 } });
  assert.deepEqual(await first, { value: 1 });
  await assert.rejects(second, /no such method/);
});

test("a call fails as soon as its page closes, and another page's goes on", async () => {
  const calls = cdpCalls(60_000);
  const closing = connected(calls);
  const other = connected(calls);
  const lost = calls.call(closing, "Runtime.evaluate");
  const kept = calls.call(other, "Runtime.evaluate");
  closing.end();
  await assert.rejects(lost, /Runtime\.evaluate: the page closed its connection/);
  other.answer({ id: other.sent[0].id, result: "main" });
  assert.equal(await kept, "main");
});

test("a call to a page already closed fails without being sent", async () => {
  const calls = cdpCalls(60_000);
  const socket = connected(calls);
  socket.end();
  await assert.rejects(calls.call(socket, "Runtime.evaluate"), /connection is closed/);
  assert.equal(socket.sent.length, 0);
});

test("a call an open page never answers fails, saying which", async () => {
  const calls = cdpCalls(20);
  await assert.rejects(calls.call(connected(calls), "Runtime.evaluate"), /CDP Runtime\.evaluate did not answer/);
});
