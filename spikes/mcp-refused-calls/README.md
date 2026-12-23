# Spike: tool calls rmcp refuses before our code

SSH-322. **Throwaway code**: it exists to produce the evidence recorded in
[ADR-044](../../docs/adr/0044-tool-calls-rmcp-refuses-before-our-code.md), and nothing in the
product depends on it. It is its own Cargo workspace, outside the repository's.

It asks two things: which `tools/call` requests `rmcp` answers with their id before a server's
own code runs, and which wrapper of ours could write their audit entry. One server, whose
`call_tool` and `on_custom_request` write the stand-in for the audit as `spelaionssh mcp` does,
is served three ways: as the product is (`handlers`), inside a `Service` of our own (`service`),
and over a `Transport` of our own around `rmcp`'s (`transport`). A client on an in-memory pipe
writes raw JSON-RPC lines, and prints each reply and the entries it finds when the reply arrives.

## Running it

The same `src/main.rs` builds on `rmcp` 3.12.1, the version of the product's `Cargo.lock`, and,
from `newest/`, on 3.17.0 (Cargo keeps one 3.x per workspace, hence the second one).

```powershell
cd spikes/mcp-refused-calls
$env:CARGO_TARGET_DIR = "$PWD/target"; cargo run -q
cd newest
$env:CARGO_TARGET_DIR = "$PWD/../target/newest"; cargo run -q
```

`results/` has the output of both, of 2026-12-23 (Windows 11, Rust 1.99.1).

## What it showed

Entries written for each call. The right number is 1, and 0 for L, which is not a call.

| Case | Reply | 3.12.1: handlers / service / transport | 3.17.0: the same |
|---|---|---|---|
| A. `_meta` names version 1999-01-01 | `-32022` | **0** / 1 / 1 | **0** / 1 / 1 |
| B. `_meta` names 2026-07-28, no capabilities | `-32602` | **0** / 1 / 1 | **0** / 1 / 1 |
| C. Before `initialize`, no `_meta` | `-32602` | **0** / **0** / 1 | **0** / **0** / 1 |
| D. `arguments` not an object | `-32602` | 1 / 1 / 1 | **0** / **0** / 1 |
| E. `name` not a string | `-32602` | 1 / 1 / 1 | **0** / **0** / 1 |
| F. No `params` | `-32602` | 1 / 1 / 1 | **0** / **0** / 1 |
| G. `arguments` is `null` | 3.12.1: runs; 3.17.0: `-32602` | 1 / 1 / 1 | **0** / **0** / 1 |
| H. A line over 16 MiB | `-32600` | **0** / **0** / **0** | **0** / **0** / **0** |
| I. A tool that does not exist | `-32602` | 1 / 1 / 1 | 1 / 1 / 1 |
| J. A good call | its result | 1 / 1 / 1 | 1 / 1 / 1 |
| K. A good call on 2026-07-28, no `initialize` | its result | 1 / 1 / 1 | 1 / 1 / 1 |
| L. `tools/list` with A's `_meta` | `-32022` | 0 / 0 / 0 | 0 / 0 / 0 |

- **A `Service` of our own compiles** beside `rmcp`'s blanket `impl Service<RoleServer> for H:
  ServerHandler`, since ours is a type of this crate that is no `ServerHandler`. It learns
  whether the server's code ran from a task-local flag that `call_tool` and `on_custom_request`
  set.
- **A `Transport` of our own compiles too, and leaves the framing to `rmcp`'s**, which it holds
  inside. It notes the id of each `tools/call` it hands over, the server's code takes the id
  off, and a reply to an id still noted is a call `rmcp` refused by itself.
- Both write the entry before the reply, and when it cannot be written the reply says only that.
- 300 calls at once, a third of them refused, every id used three times: 300 entries, 200 of
  them of calls that ran, with either wrapper. There are fewer replies than calls because
  `rmcp` drops some when an id is used again before its answer.
- From 3.13.0, `rmcp`'s service loop judges a `tools/call`'s shape itself
  (`validate_peer_request`), so D to G reach neither `on_custom_request` nor any `Service`.
- H is answered inside `rmcp`'s transport, which has dropped the line by then.

## Not tested

The real `spelaionssh mcp` with either wrapper; a real MCP client; `rmcp` 3.13.0 to 3.16.0,
whose source was only searched for the two checks; whether, with an id used twice at once, the wrapper names the
right one of the two tools (it counts them right).
