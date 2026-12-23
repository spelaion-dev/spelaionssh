// How a window follows the core's open sessions (src/openSessions.ts, SSH-289).
import assert from "node:assert/strict";
import { test } from "node:test";
import { followSessions, partsTold, withListed } from "../src/openSessions.ts";

const connecting = { state: "connecting" };
const connected = { state: "connected" };

/** A session as the core lists it. */
const item = (session, state, more = {}) => ({
  session,
  kind: "ssh",
  connection: null,
  name: `server ${session}`,
  state,
  connectionNumber: null,
  legacyAlgorithms: [],
  notices: [],
  keyExchanges: [],
  hostKeyOffers: [],
  postQuantumThroughout: false,
  ...more,
});

/**
 * A core and a window's channel to it: an event reaches the window only once its listener has
 * registered (`register`, let through by hand), and `read` takes the sessions as they are when
 * it is asked, its reply let through by hand.
 */
function slowCore() {
  const core = { sessions: [], listeners: [], registrations: [], replies: [] };
  core.listen = (heard) =>
    new Promise((registered) =>
      core.registrations.push(() => {
        core.listeners.push(heard);
        registered(() => (core.listeners = core.listeners.filter((other) => other !== heard)));
      }),
    );
  core.read = () => {
    const now = core.sessions;
    return new Promise((answer) => core.replies.push(() => answer(now)));
  };
  core.announce = (event) => {
    for (const heard of core.listeners) heard(event);
  };
  core.change = (session, state) => {
    core.sessions = core.sessions.map((one) => (one.session === session ? { ...one, state } : one));
    core.announce({ event: "changed", session, state });
  };
  core.remove = (session) => {
    core.sessions = core.sessions.filter((one) => one.session !== session);
    core.announce({ event: "removed", session });
  };
  return core;
}
const settled = () => new Promise((done) => setImmediate(done));

/** A window's sessions' states and notices, kept as App.tsx keeps them. */
function windowOn(core) {
  const shown = { states: new Map(), notices: new Map() };
  const stop = followSessions(
    core.listen,
    core.read,
    (event) => {
      if (event.event === "changed") shown.states = new Map(shown.states).set(event.session, event.state);
      if (event.event === "opened") shown.states = new Map(shown.states).set(event.session.session, event.session.state);
      if (event.event === "notices") shown.notices = new Map(shown.notices).set(event.session, event.notices);
      if (event.event === "removed") {
        shown.states = new Map(shown.states);
        shown.states.delete(event.session);
        shown.notices = new Map(shown.notices);
        shown.notices.delete(event.session);
      }
    },
    (sessions, heard) => {
      shown.states = withListed(shown.states, sessions, "state", (one) => one.state, heard);
      shown.notices = withListed(shown.notices, sessions, "notices", (one) => (one.notices.length > 0 ? one.notices : undefined), heard);
    },
  );
  return { shown, stop };
}

test("a change made while a window opened, before its listener registered, reaches the window", async () => {
  const core = slowCore();
  core.sessions = [item(4, connecting)];
  const { shown } = windowOn(core);
  // A read made now would take the session connecting.
  await settled();
  // The session connects while the window's listener is on its way: its event reaches nobody.
  core.change(4, connected);
  assert.equal(core.replies.length, 0, "nothing is read before the listener has registered");
  core.registrations.shift()();
  await settled();
  while (core.replies.length > 0) core.replies.shift()();
  await settled();
  assert.deepEqual(shown.states.get(4), connected);
});

test("a reply older than an event heard while it was on its way puts nothing back", async () => {
  const core = slowCore();
  core.sessions = [item(4, connecting), item(5, connecting)];
  const { shown } = windowOn(core);
  core.registrations.shift()();
  await settled();
  // The read has taken both sessions connecting; then one connects and the other closes.
  core.change(4, connected);
  core.remove(5);
  core.replies.shift()();
  await settled();
  assert.deepEqual(shown.states.get(4), connected);
  assert.equal(shown.states.has(5), false, "a session removed meanwhile is not put back");
});

test("only the parts an event changed keep the event's value: the rest comes from the list", async () => {
  const core = slowCore();
  const notices = [{ notice: "agentForwarding" }];
  core.sessions = [item(4, connected, { notices }), item(6, connected)];
  const { shown } = windowOn(core);
  core.registrations.shift()();
  await settled();
  // A notice of session 4 is announced while the read is on its way; its state was not.
  const newer = [{ notice: "x11Refused" }];
  core.sessions = core.sessions.map((one) => (one.session === 4 ? { ...one, notices: newer } : one));
  core.announce({ event: "notices", session: 4, notices: newer });
  core.replies.shift()();
  await settled();
  assert.deepEqual(shown.notices.get(4), newer);
  assert.deepEqual(shown.states.get(4), connected);
  assert.deepEqual(shown.states.get(6), connected);
});

test("a read the core refuses changes nothing, and a window that stopped following hears nothing", async () => {
  const core = slowCore();
  core.read = async () => null;
  const { shown, stop } = windowOn(core);
  core.registrations.shift()();
  await settled();
  assert.equal(shown.states.size, 0);
  stop();
  await settled();
  core.sessions = [item(4, connected)];
  core.announce({ event: "changed", session: 4, state: connected });
  assert.equal(shown.states.size, 0);
  assert.equal(core.listeners.length, 0);
});

test("a removed session is every part of it changed; events the list does not give change none", () => {
  assert.deepEqual(partsTold({ event: "removed", session: 3 }), {
    session: 3,
    parts: ["state", "connection", "legacy", "notices", "exchanges", "offers", "figures"],
  });
  assert.deepEqual(partsTold({ event: "opened", session: item(3, connecting) }), { session: 3, parts: ["state", "connection"] });
  assert.deepEqual(partsTold({ event: "hostKeyOffers", session: 3, offers: [] }), { session: 3, parts: ["offers"] });
  assert.deepEqual(partsTold({ event: "serverFigures", session: 3, figures: null }), { session: 3, parts: ["figures"] });
  assert.equal(partsTold({ event: "logLine", session: 3, line: "…" }), null);
  assert.equal(partsTold({ event: "groupChanged", group: 1, members: [3] }), null);
});

test("withListed returns the same map when the list adds nothing", () => {
  const current = new Map([[4, connected]]);
  assert.equal(
    withListed(current, [item(4, connecting)], "state", (one) => one.state, () => false),
    current,
  );
});
