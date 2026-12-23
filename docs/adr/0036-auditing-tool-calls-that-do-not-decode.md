# ADR-036: A tool call whose arguments do not decode is audited as refused

- **Status:** Accepted
- **Date:** 2026-12-20
- **Accepted by the owner:** 2026-12-20, in chat ("Acepto el adr": the five answers below, as
  recommended)
- **Amends:** ADR-011 (what "every call" covers), `docs/mcp-security.md` and
  `docs/agent-map/mcp-and-cli.md`. MCP-5 of `docs/product-spec.md` does not change. The exact
  texts are under "What changes in other documents"; ADR-011's line and the threat model's
  claim and its test come with the implementation (SSH-292), as every claim there names a test.
- **Amended by:** ADR-044 (calls `rmcp` refuses before our code)

## Context
ADR-011 says that every call writes an audit entry before its result is returned, and MCP-5
that every call is recorded. Today `spelaionssh mcp` audits every call that reaches one of
its tools' handlers, a refused one too. A handler that decodes its arguments and then refuses
them (an unknown `encoding` or `engine`, base64 that does not decode) records one Refused
entry with the tool's name and a fixed reason, never the payload
(`agent_invalid_arguments`, SSH-270's test
`malformed_tool_arguments_are_audited_once_without_the_payload`).

A call whose arguments `rmcp` itself cannot decode into the tool's arguments never reaches
the handler, so nothing is audited. SSH-254 asked whether such a call must be audited, and
how. A spike on `rmcp` 3.12.1, the version of `Cargo.lock`, sent each kind of malformed
`tools/call` and recorded what reached the server's own code (`spikes/mcp-undecodable/`, with
its raw output in `results/run.txt`):

| What the client sent | What `rmcp` answers | What of our code runs |
|---|---|---|
| 1. A line that is not JSON | nothing | nothing |
| 2a. A `tools/call` whose `arguments` is not an object | protocol error `-32601`, method not found | `ServerHandler::on_custom_request` |
| 2b. One whose `name` is not a string | the same | the same |
| 2c. One with no `params` | the same | the same |
| 2d. One whose `params` is an array | protocol error `-32600` with a null id, from the transport | nothing |
| 2e. A `tools/call` notification (no id) | nothing | nothing that answers a call |
| 3. A tool that is not ours | protocol error `-32602`, "tool not found" | `ServerHandler::call_tool` |
| 4. One of our tools, with an argument of the wrong type, a required one missing, or no `arguments` | **a tool result marked as an error**, `failed to deserialize parameters: …` | `call_tool`; not the tool's handler |

Case 4 is the one an agent meets: a model that sends `"timeout": "30"` or forgets `command`.
SSH-254 and `docs/agent-map/mcp-and-cli.md` ("Keep protocol errors for malformed calls") take
it for a protocol error. It is not: `rmcp` turns the decoding error into a tool result
(`into_tool_argument_error` in its router; the same in 3.9.0, 3.12.0 and 3.12.1), so that a
model can correct itself. So **today a result is returned for a call of one of our tools with
no audit entry**: against ADR-011's own words, whatever is decided about what a call is.

What `rmcp` 3.12.1 allows, read in its source and shown by the spike:
- `#[tool_handler]` writes `call_tool` only when the `impl ServerHandler` has none. A
  `call_tool` of our own sees every request `rmcp` read as a `tools/call`, with its name and
  raw arguments, before routing it to `Self::tool_router()`.
- A tool's arguments come through an extractor (`FromContextPart`). `#[tool]` finds the input
  schema of the listing by the name `Parameters`, the last segment of the type's path. An
  extractor of our own named `Parameters` that never fails, and gives the handler the decoding's
  outcome, keeps the listing's schema unchanged. It is synchronous, so it cannot write the
  audit itself; the handler does, as `invalid_arguments` does today.
- A `tools/call` whose `params` do not have its shape (2a to 2c) reaches `on_custom_request`
  with its method and raw `params`; `#[tool_handler]` never writes that method.
- Cases 1, 2d and 2e never reach the server's code. Reaching them means replacing `rmcp`'s
  standard input and output transport with one of our own.
- There is no hook between reading a `tools/call` and decoding its arguments besides these.

What holds whatever is decided: an entry never holds the arguments, an unknown tool's name or
`serde`'s message (which repeats what was sent: `invalid type: string "…"`); it is written
before the reply, and a reply is dropped when its entry cannot be written (MCP-5, SEC-2).

## The questions, the options, and the recommendation

### 1. Which malformed calls are audited?
- **A. None: a call that never decoded is not a call of a tool.** No work. The audit keeps a
  hole the person cannot see: an agent that calls `run_command` ten times with the wrong
  arguments gets ten answers and leaves no trace, while one that sends an unknown `encoding`
  leaves one. Where the line falls is an accident of `rmcp`'s implementation, which may move
  in any release. And case 4 returns a result, so A breaks ADR-011 as written.
- **B. Those that name one of our tools** (case 4, and 2a when its `name` is one of ours).
  The entry is the tool's own: its action, its name as `request`, Refused, a fixed reason. No
  change to the store.
- **C. B, and every other `tools/call` that our code sees** (3, and 2a to 2c with no name of
  ours), as a new action, "a tool that does not exist", with no name and nothing of the
  request. The rule becomes one sentence: every `tools/call` answered with its id is in the
  audit, once. The person sees an agent calling tools that do not exist, which is what a
  model steered by what it read, or a client probing, looks like. It costs a variant of
  `AuditAction` (its text in the store, a label in English and Spanish in the audit's filter,
  the generated type).
- **D. Every message, cases 1, 2d and 2e included.** Needs our own transport (question 4).

**Recommendation: C.** A gives the person a false picture; B leaves calls of tools that do
not exist unexplained. C's cost is one enum variant. 1, 2d and 2e are not calls: no tool is
named in a request the server can answer, and nothing is returned for them as a call.

### 2. How case 4 reaches the audit
- **H1. An extractor of our own** (the spike's `decoded`): a `Parameters<T>` of the MCP crate
  that gives the handler `Ok(arguments)` or an error holding only `serde`'s message. On an
  error the handler calls `invalid_arguments` with its own action, name and the fixed reason
  "the arguments do not match the tool's schema", and returns a tool result marked as an
  error. Typed and checked by the compiler: a handler cannot reach its arguments without
  handling the error. 17 of the 19 tools change (two take no arguments). A tool added later
  with `rmcp`'s own `Parameters` would bypass it: Clippy's `disallowed-types` refuses
  `rmcp::handler::server::wrapper::Parameters` in the crate, and the test walks `tools/list`,
  so a new tool is tested without anyone adding it.
- **H2. Our own `call_tool` reads `rmcp`'s answer**: it routes the call and, when the result
  is an error whose text starts with `failed to deserialize parameters:`, audits it with a
  table from the tool's name to its action. One place for every tool, but it depends on a
  message `rmcp` keeps private and may change in any release, and on a table kept by hand
  beside the handlers.
- **H3. Every tool takes raw JSON** (`JsonObject`) and decodes it itself. The same as H1 but
  each tool must give its schema by hand (`input_schema = …`); H1 keeps `#[tool]` doing it.

**Recommendation: H1**, with the Clippy rule. H2 is cheaper and more fragile; H3 is H1 with
more to keep in step.

### 3. How the other calls our code sees reach the audit (under C, or 2a under B)
- **Our own `call_tool`** audits a name `Self::tool_router()` does not know as "a tool that
  does not exist", then lets the router answer as it does today ("tool not found").
- **Our own `on_custom_request`** audits a `tools/call` method: with its tool's own action
  and name when `params.name` is a string naming one of ours, as "a tool that does not exist"
  otherwise. It answers with a protocol error `-32602` and a fixed text ("a tools/call needs a
  tool's name and its arguments as an object"), not with `rmcp`'s `-32601` whose text repeats
  the method. Any other method keeps `rmcp`'s answer and is not audited: it is not a call of
  a tool.

The tool's action for a name comes from one function over the tool names, which the test
checks against `tools/list`.

### 4. The messages our code never sees (1, 2d, 2e)
- **Not audited** (recommended), and said under "Not covered" in `docs/mcp-security.md`: a
  line that is not JSON, a `tools/call` whose `params` is not an object, and a notification
  are not calls; `rmcp` answers none of them as a call.
- **Our own transport** would read every line before `rmcp` does. It means owning the framing
  `rmcp` already guards (line length, a byte-order mark, the replies to unreadable input that
  the other SDKs leave unanswered to avoid error storms) in a security boundary, for messages
  no MCP client sends: a client builds `arguments` from the model's tool input, which is an
  object. Rejected unless the owner wants D.

### 5. What the agent reads
- **`serde`'s message after our own words** (recommended): "Refused: the arguments do not
  match run_command's schema (missing field \`command\`)". A model corrects itself from it, as
  it does from `rmcp`'s answer today. It repeats only what the agent itself sent, to the same
  agent; it is never in the audit.
- **A fixed text** naming the tool and nothing else. Safer to reason about, and the model
  is left to guess which field was wrong.

## What the entry holds
The same as an entry of `agent_invalid_arguments` today: the client, the tool's action (the
container and pod tools keep theirs, `run_in_container` under `run_command` with its own name
as `request`), the tool's name as `request`, no connection, cluster or place, Refused, and the
fixed reason. Under C, a call of a tool that does not exist has its own action, an empty
`request` and the reason "a tool that does not exist". Never the arguments, an unknown name,
`serde`'s message or anything of the request. Written by the core
(`Core::agent_invalid_arguments`, and its sibling for an unknown tool) before the reply; if it
cannot be written, the reply is the core's "not audited" refusal and nothing else.

## What changes in other documents

### ADR-011
The decision's line "Every call writes an audit entry before its result is returned; the app
shows the audit." gains: *"A call is every `tools/call` request the server answers with its
id: one whose arguments do not decode, or that names a tool that does not exist, is audited
as refused, without its arguments (ADR-036)."* And the index's row of ADR-011 gains "(what a
call is amended by ADR-036)".

### `docs/mcp-security.md`
Under "Every call is recorded before its result", the claim on handlers that reject an
encoding becomes, with its test:

> - A call whose arguments do not decode, whatever the reason (a wrong type, a field missing,
>   arguments that are not an object, an encoding, a payload or an engine refused), records
>   one refusal with its tool's name and a fixed reason; a call of a tool that does not exist
>   records one with no name. Neither holds the arguments or what the decoder said of them.
>   - `crates/spelaionssh-mcp/tests/<file>.rs: every_tool_call_that_does_not_decode_is_audited_once_without_the_payload`

And under "Not covered": *"A message that is not a request the server can answer: a line
that is not JSON, a `tools/call` whose `params` is not an object, a notification. `rmcp`
answers none of them as a call and none is audited."*

### `docs/agent-map/mcp-and-cli.md`
"A refusal is a tool result marked as an error … Keep protocol errors for malformed calls"
becomes: arguments that do not decode are a tool result marked as an error, from our own
`Parameters` (never `rmcp`'s, which Clippy refuses), audited by the handler; protocol errors
stay for a request without a `tools/call`'s shape and an unknown tool, both audited by our
`on_custom_request` and `call_tool`.

## Alternatives considered
- **Leave it, and say in `docs/mcp-security.md` that such calls are not audited** (A): above.
- **Reject unknown fields too** (`deny_unknown_fields` on every tool's arguments): a
  different question (an extra field is ignored today, and the call runs and is audited); not
  part of this.
- **Upgrade `rmcp`** for a hook before decoding: 3.16 is out and the spike found none in
  3.12.1; nothing here needs one, and an upgrade is its own item.

## Consequences
- The person sees every call an agent made of a tool, the ones that never ran included, and
  every call of a tool that does not exist.
- An agent's reply to wrong arguments starts with our words instead of `rmcp`'s, and still
  says which field.
- The MCP crate gains an extractor, two `ServerHandler` methods and a Clippy rule; the store
  and the app gain one action under C.

## Revisit if
`rmcp` adds a hook before arguments are decoded, or changes what it does with a `tools/call`
it cannot read; MCP clients start sending messages of cases 1, 2d or 2e in normal use; or the
audit fills with refusals of calls that never decoded.

## What the owner decides
Decided on 2026-12-20: all five, as recommended.

1. Which calls are audited: **C**, every `tools/call` answered with its id, a call of a tool
   that does not exist with no name (not B, only those naming one of our tools, nor A, none).
2. How case 4 reaches the audit: **H1**, our own `Parameters` with Clippy refusing `rmcp`'s
   (not H2, reading `rmcp`'s message in our own `call_tool`).
3. A `tools/call` without its shape (2a to 2c) is answered with **`-32602` and our fixed
   text**, not `rmcp`'s `-32601`.
4. Cases 1, 2d and 2e stay **unaudited, said under "Not covered"**; no transport of our own
   (not D).
5. The agent reads **`serde`'s message after our words**; the audit never does.

## Items that follow (in Backlog, "Needs: SSH-254")
- SSH-292, the implementation, as decided: the extractor and the Clippy rule, the
  handlers, `call_tool` and `on_custom_request`, the action for a tool that does not exist
  (store, core, app's label in English and Spanish), the texts above, and a wire test that
  walks `tools/list` and, for every tool, sends arguments of the wrong type, a required field
  missing and arguments that are not an object, plus a tool that does not exist and a `name`
  that is not a string, and finds one Refused entry each, with no payload.
