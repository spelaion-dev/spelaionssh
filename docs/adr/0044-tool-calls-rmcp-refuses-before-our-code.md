# ADR-044: Tool calls `rmcp` refuses before our code stay unaudited until `rmcp` is updated

- **Status:** Accepted
- **Date:** 2026-12-23
- **Accepted by the owner:** 2026-12-23, through the coordinator ("Acepto los dos", for this one
  and ADR-043: the two answers below, as recommended)
- **Amends:** ADR-036 (its rule that every `tools/call` answered with its id is in the audit, and
  its rejection of a transport of our own) and ADR-011 (what a call is). The exact texts are
  under "What changes in other documents"; they come with the item that builds point 1.

## Context
ADR-036 decided that every `tools/call` the server answers with its id is in the audit, once. Our
own `call_tool` and `on_custom_request` write the entry. Building it (SSH-292) found three calls
that `rmcp` 3.12.1 answers before either runs. They were documented under "Not covered" in
`docs/mcp-security.md`, with a test that pins them. SSH-322 asks whether to audit them.

A spike (`spikes/mcp-refused-calls/`, on 2026-12-23) sent them, and others, on 3.12.1 and on
3.17.0, the newest version. The product's own tests were also run against 3.17.0.

### The calls that leave no trace today

| The call | The reply | Who refuses it |
|---|---|---|
| A. Its `_meta` names a protocol version the server does not speak | `-32022` | `rmcp`'s `Service`, before the handler |
| B. Its `_meta` names 2026-07-28 without the client's capabilities | `-32602` | the same |
| C. It comes before `initialize`, without a complete `_meta` | `-32602` | the handshake |
| **D. Its line is over 16 MiB** | `-32600` | `rmcp`'s transport |

D is new (case H of the spike): nobody had listed it, and it was confirmed on our own server. It
is answered only when the id and the method are in the line's first 8 KiB.

### What the missing trace costs
**Little.** Plainly:
- No tool runs, and the reply holds nothing about the person's servers: the protocol versions
  `rmcp` speaks, or which `_meta` fields are missing.
- **A model cannot make A, B or C through its client.** It chooses a tool's name and arguments;
  `_meta` and `initialize` are written by the client's own code. So an agent steered by what it
  read does not get there. This follows from the protocol; it was not tried with every client.
- What can make them is a client with a bug, a client newer than our server (the reply lists
  the versions we speak, so it can try again, and that call is audited), or a program that starts
  `spelaionssh mcp` and writes raw messages. That program runs as the person, so it can already
  read their files and delete the audit's: out of scope in the threat model.
- D needs a client that sends over 16 MiB in one call. Our file tools stop at 1 MiB.
- What is lost is a hint: the person does not see that something knocked in a wrong way. Any
  call that gets further is audited.

It is still a hole in a sentence that says "every", so it has to stay written down.

### What later versions of `rmcp` do
The changelogs of 3.13.0 to 3.17.0 and the source of 3.17.0 were read, the versions between were
searched for the two checks below, and 3.17.0 was run:
- **None has a hook** before `_meta` is judged, and none lets a refused `tools/call` reach the
  handler. A to D are the same in 3.17.0.
- **Updating makes it worse.** From 3.13.0, the service loop also judges a `tools/call`'s shape
  (`validate_peer_request`). Arguments that are not an object, a name that is not a string and a
  call with no `params` no longer reach our `on_custom_request`. **They are audited today and
  would stop being so**, against what ADR-036 decided. Two of the four tests in
  `crates/spelaionssh-mcp/tests/undecodable.rs` fail on 3.17.0 for this reason, so nobody can
  update by accident.
- The reply to those calls would be `rmcp`'s, not ours. And `"arguments": null`, which runs
  today, would be refused.
- Nothing else broke: our MCP crate compiles unchanged, and the other 12 tests that ran passed.
  13 more need the Docker servers and were skipped, so they are **not** tested on 3.17.0.
- Nothing forces the update today: no published advisory affects 3.12.1.

### What a wrapper of ours can do
Both were built in the spike, on both versions. Each writes one entry per call, before the reply,
with 300 calls at once and repeated ids.

| | A, B | C | D | Bad shape, from 3.13.0 |
|---|---|---|---|---|
| **`Service`** around `McpServer` | yes | no | no | **no** |
| **`Transport`** around `rmcp`'s | yes | yes | no | **yes** |

The `Transport` is not the one ADR-036 rejected. That one replaced `rmcp`'s framing; this one
holds `rmcp`'s own transport inside and only sees whole messages, those it read and those it is
about to write. It notes the id of each `tools/call`, our handlers take the id off, and a reply
to an id still noted is a call `rmcp` refused by itself.

## The options

| | What it costs |
|---|---|
| **1. Leave them unaudited**, documented. | A small hole, and a surprise for whoever updates `rmcp`. |
| **2. The `Service` wrapper now.** | Covers half, and nothing of what the update breaks. |
| **3. The `Transport` wrapper now.** | About 80 lines that every message goes through, to record three calls no model can make. |
| **4. Leave them now, and build the `Transport` wrapper with the `rmcp` update.** | The hole stays until then. The code arrives when it protects calls that matter. |
| **5. Wait for `rmcp`.** | Its middleware is a draft (its pull request 1669) at the `Service`'s level: as in 2, it would see neither C nor a bad shape. |

## Decision
**Option 4.**

1. **A to D stay unaudited for now**, said under "Not covered", D included, each with a test.
2. **`rmcp` is not updated past 3.12 without the `Transport` wrapper.** The change that updates
   it adds the wrapper, so every call ADR-036 covers stays audited. A, B and C become audited
   with it.
3. **The wrapper's entry** follows ADR-036: Refused, the tool's own action and name when the call
   names one of ours, "a tool that does not exist" with no name otherwise, and a fixed reason,
   "the protocol refused the call before its tool". Nothing of the request. It is written before
   the reply; if it cannot be, the reply says only that.
4. **D stays unaudited then too.** `rmcp` has dropped the line before anyone can read it, and
   reading it first would mean owning the framing, which ADR-036 rejected.

If a security fix in `rmcp` forces the update, the wrapper comes with it, not after.

## What changes in other documents
With the item that builds point 1:

- **ADR-011**, "Every call writes an audit entry…": *"except one whose `_meta` `rmcp` refuses
  before our code"* becomes *"except one `rmcp` refuses before our code, for its `_meta` or for
  its size (ADR-044)"*.
- **ADR-036** gains the line *"**Amended by:** ADR-044 (calls `rmcp` refuses before our code)"*,
  and its row in the index "(calls `rmcp` refuses before our code: ADR-044)".
- **`docs/mcp-security.md`**, "Not covered", gains: *"**A `tools/call` of over 16 MiB.** `rmcp`
  drops the line and answers `-32600` when it could read the id, before any code of ours, so it is
  not audited. No tool runs."*, with its test.
- **`docs/agent-map/mcp-and-cli.md`** gains: *"Do not update `rmcp` past 3.12 without ADR-044's
  `Transport` wrapper: from 3.13 it refuses a `tools/call` without its shape by itself, and our
  `on_custom_request` never sees it."*

## Consequences
- The person's audit has what it has today. What it lacks is written down in full.
- Whoever updates `rmcp` finds two failing tests and, here, what to build.
- The update is a larger item than changing a number.

## Revisit if
`rmcp` offers a hook that sees every refused request, the handshake's included; a real client
turns out to send A to D in normal use; or `rmcp` has to be updated.

## What the owner decides
Decided on 2026-12-23: both, as recommended.

1. The four calls **stay unaudited for now, documented** (option 4; the `Transport` wrapper is not
   built now, option 3).
2. The `Transport` wrapper **is a condition of updating `rmcp` past 3.12**.

## Items that follow
- **Say that a call of over 16 MiB is not audited**, with its test and the texts above. Size S.
- **Update `rmcp` with the `Transport` wrapper**, when there is a reason to update. Size M: the
  wrapper, its use in `McpServer::serve`, the tests of `undecodable.rs`, and a run against the
  Docker servers. The core needs nothing new: `agent_invalid_arguments` takes any fixed reason.
