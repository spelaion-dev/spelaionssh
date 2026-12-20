# Spike: tool calls whose arguments rmcp cannot decode

SSH-254. **Throwaway code**: it exists to produce the evidence recorded in
[ADR-036](../../docs/adr/0036-auditing-tool-calls-that-do-not-decode.md), and nothing in the
product depends on it. It is its own Cargo workspace, outside the repository's, on `rmcp`
3.12.1 and `rmcp-macros` 3.12.1, the versions of the product's `Cargo.lock`.

A server with two tools that take the same arguments (`command`, a required string, and
`timeout`, an optional number):

- `baseline` takes rmcp's own `Parameters<Args>`, as every tool of `spelaionssh mcp` does
  today;
- `decoded` takes the spike's `Parameters<Args>`, an extractor that never fails: the handler
  gets the decoding's outcome, records the refusal (the stand-in for the audit) with the
  tool's name and a fixed reason, and answers with a tool result marked as an error.

Its `call_tool` and `on_custom_request` are written by hand (`#[tool_handler]` writes
`call_tool` only when the impl has none, and never writes `on_custom_request`), and record
what reaches them. A client on an in-memory pipe writes raw JSON-RPC lines and prints, for
each case, the reply and what the server's code saw.

## Running it

```powershell
cd spikes/mcp-undecodable
$env:CARGO_TARGET_DIR = "$PWD/target"; cargo run -q
```

`results/run.txt` is the output of the run of 2026-12-20 (Windows 11, Rust 1.99.1).

## What it showed

| Case | rmcp's reply | Reaches |
|---|---|---|
| 1. A line that is not JSON | none (rmcp ignores it, as the other SDKs do) | nothing |
| 2a. `arguments` not an object (`"rm -rf /"`) | method not found, `-32601`, its message the method | `on_custom_request` |
| 2b. `name` not a string | the same | `on_custom_request` |
| 2c. `params` missing | the same | `on_custom_request` |
| 2d. `params` an array | Invalid request, `-32600`, with a null id | nothing: the transport answers |
| 2e. a `tools/call` notification (no id) | none | nothing that answers a call |
| 3. a tool that is not ours | `-32602` "tool not found" | `call_tool` |
| 4a. wrong type | **a tool result marked as an error**: `failed to deserialize parameters: invalid type: string "…", expected u64` | `call_tool`; not the tool's handler |
| 4b. a required field missing | the same, `missing field \`command\`` | the same |
| 4c. no `arguments` at all | the same (rmcp takes an empty object) | the same |
| 4d–4f. the same three to `decoded` | the tool result the handler wrote | the handler, which records one refusal |
| 5. good arguments to `decoded` | the tool's result | the handler, with the decoded arguments |
| 6. `tools/list` | both tools with the same input schema | — |

- In 3.12.1, a call whose arguments do not decode is **not** a protocol error: rmcp's router
  turns its own decoding error (`invalid_params` whose message starts with
  `failed to deserialize parameters:`) into a tool result marked as an error
  (`into_tool_argument_error` in `handler/server/router/tool.rs`; 3.9.0 and 3.12.0 have it
  too). The tool's handler still never runs, so nothing is audited.
- serde's message repeats a value the agent sent (`invalid type: string "private-marker-573"`):
  it can go back to the agent, never into the audit.
- `#[tool]` finds the input schema by the name `Parameters` (the last segment of the type's
  path, `find_parameters_type_in_sig` in `rmcp-macros`), so an extractor of our own with that
  name keeps the listing's schema unchanged.
- `FromContextPart` is synchronous: the extractor cannot write the audit itself; the handler
  does, as `invalid_arguments` already does for an encoding or an engine.
- Cases 1, 2d and 2e never reach a server's code, short of replacing rmcp's transport.

## Not tested

The real `spelaionssh mcp` (the spike's tools are stubs); another client than raw lines; rmcp
versions other than 3.12.1 (3.16 is out: `rmcp-macros` 3.16 does not build against `rmcp`
3.12.1, hence the pin).
