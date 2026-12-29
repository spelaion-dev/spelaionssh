//! Calls that do not decode (ADR-036, SSH-292) and calls `rmcp` refuses by itself (ADR-044,
//! SSH-387): every `tools/call` answered with its id is in the audit once, and none of them leaves
//! there what the agent sent. The client writes raw JSON-RPC lines, because a real one cannot send
//! most of these. No server is needed: nothing here gets as far as a connection.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use spelaionssh_core::agents::CommandLimits;
use spelaionssh_mcp::McpServer;
use spelaionssh_store::{AuditAction, AuditEntry, AuditOutcome, FILE_NAME, Store};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf};

/// What an agent sends where it should not be: no entry may hold it.
const MARKER: &str = "private-marker-573";

/// What the audit says of arguments that do not decode.
const DO_NOT_MATCH: &str = "the arguments do not match the tool's schema";

/// What the audit says of a tool that does not exist.
const NO_SUCH_TOOL: &str = "a tool that does not exist";

/// What the audit says of a call `rmcp` answered before any code of ours.
const BY_THE_PROTOCOL: &str = "the protocol refused the call before its tool";

/// A client that writes the lines itself, and the audit as another process reads it.
struct Wire {
    lines: Lines<BufReader<ReadHalf<DuplexStream>>>,
    write: tokio::io::WriteHalf<DuplexStream>,
    id: u64,
    store: Store,
    /// The last entry read.
    seen: u64,
    /// The `_meta` every request carries, for a client that never says `initialize`.
    meta: Option<Value>,
    /// The name the audit should give the client.
    named: &'static str,
}

/// The `_meta` of a request on MCP 2026-07-28, where a client says who it is each time.
fn meta(client: Option<Value>) -> Value {
    let mut meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    if let Some(client) = client {
        meta["io.modelcontextprotocol/clientInfo"] = client;
    }
    meta
}

impl Wire {
    /// A client that said `initialize`, as every one does.
    async fn open(personal: &Path) -> Self {
        let mut wire = Self::connect(personal).await;
        wire.request(
            "initialize",
            Some(json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "wire", "version": "1" },
            })),
        )
        .await;
        wire.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .await;
        wire
    }

    /// A client that has said nothing yet.
    async fn connect(personal: &Path) -> Self {
        let server = McpServer::open(personal, CommandLimits::default())
            .await
            .unwrap();
        let (server_io, client_io) = tokio::io::duplex(1 << 16);
        tokio::spawn(server.serve(tokio::io::split(server_io)));
        let (read, write) = tokio::io::split(client_io);
        Self {
            lines: BufReader::new(read).lines(),
            write,
            id: 0,
            store: Store::open(personal.join("ssh").join(FILE_NAME))
                .await
                .unwrap(),
            seen: 0,
            meta: None,
            named: "wire 1",
        }
    }

    async fn send(&mut self, message: &Value) {
        self.write
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
    }

    /// The reply to a request of `method`, whole.
    async fn request(&mut self, method: &str, params: Option<Value>) -> Value {
        self.id += 1;
        let mut message = json!({ "jsonrpc": "2.0", "id": self.id, "method": method });
        if let Some(params) = params {
            message["params"] = params;
        }
        if let Some(meta) = &self.meta {
            message["params"]["_meta"] = meta.clone();
        }
        self.send(&message).await;
        let line = tokio::time::timeout(Duration::from_secs(30), self.lines.next_line())
            .await
            .unwrap_or_else(|_| panic!("no reply in time to {message}"))
            .unwrap()
            .expect("the server is still there");
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], self.id, "{message}: {reply}");
        reply
    }

    async fn tools(&mut self) -> Vec<Value> {
        let reply = self.request("tools/list", None).await;
        reply["result"]["tools"].as_array().unwrap().clone()
    }

    /// The entries appended since the last time, oldest first.
    async fn new_entries(&mut self) -> Vec<AuditEntry> {
        let mut records = self.store.audit(1000).await.unwrap();
        records.retain(|record| record.sequence > self.seen);
        records.sort_by_key(|record| record.sequence);
        if let Some(last) = records.last() {
            self.seen = last.sequence;
        }
        records.into_iter().map(|record| record.entry).collect()
    }

    /// Sends a `tools/call` that must not run: its reply, and the action of its one entry, which
    /// is refused, says `tool` and `reason`, and holds nothing of what was sent.
    async fn refused(
        &mut self,
        params: Option<Value>,
        tool: &str,
        reason: &str,
    ) -> (Value, AuditAction) {
        let sent = format!("{params:?}");
        let reply = self.request("tools/call", params).await;
        let entries = self.new_entries().await;
        assert_eq!(entries.len(), 1, "{sent}: {reply}: {entries:?}");
        let entry = &entries[0];
        assert!(
            !format!("{entry:?}").contains(MARKER),
            "{sent}: the audit holds what was sent: {entry:?}"
        );
        assert_eq!(entry.outcome, AuditOutcome::Refused, "{sent}");
        assert_eq!(entry.client, self.named, "{sent}");
        assert_eq!(entry.request, tool, "{sent}");
        assert_eq!(entry.message, reason, "{sent}");
        assert_eq!(
            (&entry.connection, &entry.cluster, &entry.inside),
            (&None, &None, &None),
            "{sent}"
        );
        assert_eq!(entry.proposal, None, "{sent}");
        (reply, entry.action)
    }
}

/// Whether a property of a tool's schema takes a value of `kind`.
fn takes(property: &Value, kind: &str) -> bool {
    match &property["type"] {
        Value::String(one) => one == kind,
        Value::Array(several) => several.iter().any(|each| each == kind),
        _ => panic!("a property with no type: teach this test its shape: {property}"),
    }
}

/// A value the property takes.
fn good(property: &Value) -> Value {
    if takes(property, "string") {
        json!("x")
    } else if takes(property, "array") {
        json!([])
    } else if takes(property, "integer") {
        json!(1)
    } else if takes(property, "boolean") {
        json!(true)
    } else {
        panic!("a property of another type: teach this test a value of it: {property}")
    }
}

/// Arguments that match `tool`'s schema, with only what it requires. They name nothing there is.
fn matching(tool: &Value) -> serde_json::Map<String, Value> {
    let schema = &tool["inputSchema"];
    let required = schema["required"].as_array().cloned().unwrap_or_default();
    required
        .iter()
        .filter_map(Value::as_str)
        .map(|name| (name.to_owned(), good(&schema["properties"][name])))
        .collect()
}

/// Arguments that do not match `tool`'s schema: each property with a value of another type that
/// carries the marker, each required one missing, and none at all.
fn mismatched(tool: &Value) -> Vec<Option<Value>> {
    let schema = &tool["inputSchema"];
    let Some(properties) = schema["properties"].as_object() else {
        return Vec::new();
    };
    let required: Vec<&str> = schema["required"]
        .as_array()
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let whole = matching(tool);
    let mut cases = Vec::new();
    for (name, property) in properties {
        assert!(!takes(property, "object"), "teach this test {property}");
        let mut wrong = vec![json!({ MARKER: MARKER })];
        if !takes(property, "string") {
            wrong.push(json!(MARKER));
        }
        for value in wrong {
            let mut arguments = whole.clone();
            arguments.insert(name.clone(), value);
            cases.push(Some(Value::Object(arguments)));
        }
    }
    for missing in &required {
        let mut arguments = whole.clone();
        arguments.remove(*missing);
        cases.push(Some(Value::Object(arguments)));
    }
    if !required.is_empty() {
        cases.push(None);
    }
    cases
}

#[tokio::test]
async fn every_tool_call_that_does_not_decode_is_audited_once_without_the_payload() {
    let dir = spelaionssh_testing::folder();
    let mut wire = Wire::open(dir.path()).await;
    let tools = wire.tools().await;
    assert!(tools.len() >= 19, "too few tools listed: {tools:?}");
    let mut with_arguments = 0;
    for tool in &tools {
        let name = tool["name"].as_str().unwrap();

        // Arguments that are not an object: a request without its shape, of a tool of ours.
        let (reply, action) = wire
            .refused(
                Some(json!({ "name": name, "arguments": MARKER })),
                name,
                BY_THE_PROTOCOL,
            )
            .await;
        assert_eq!(reply["error"]["code"], -32602, "{name}: {reply}");
        assert!(reply["result"].is_null(), "{name}: {reply}");
        assert_ne!(action, AuditAction::UnknownTool, "{name}");

        // Arguments that are, and do not match: the agent reads which field is wrong.
        let cases = mismatched(tool);
        with_arguments += usize::from(!cases.is_empty());
        for arguments in cases {
            let mut params = json!({ "name": name });
            if let Some(arguments) = &arguments {
                params["arguments"] = arguments.clone();
            }
            let (reply, by_handler) = wire.refused(Some(params), name, DO_NOT_MATCH).await;
            assert_eq!(by_handler, action, "{name}: one action whatever is wrong");
            assert_eq!(reply["result"]["isError"], true, "{name}: {reply}");
            let said = reply["result"]["content"][0]["text"].as_str().unwrap();
            assert!(
                said.starts_with(&format!(
                    "Refused: the arguments do not match {name}'s schema ("
                )),
                "{name}: {said}"
            );
        }
    }
    assert!(
        with_arguments >= 17,
        "only {with_arguments} tools take arguments"
    );

    // A tool that does not exist: the name it was called by is the agent's, so it is not kept.
    let (reply, action) = wire
        .refused(
            Some(json!({ "name": MARKER, "arguments": { "command": MARKER } })),
            "",
            NO_SUCH_TOOL,
        )
        .await;
    assert_eq!(action, AuditAction::UnknownTool);
    assert_eq!(reply["error"]["code"], -32602, "{reply}");
    assert_eq!(reply["error"]["message"], "tool not found");

    // No tool of ours named, in a request without its shape.
    for params in [
        Some(json!({ "name": 7, "arguments": { "command": MARKER } })),
        Some(json!({ "name": { "name": MARKER } })),
        Some(json!({ "name": MARKER, "arguments": MARKER })),
        Some(json!({ "arguments": { "command": MARKER } })),
        None,
    ] {
        let (reply, action) = wire.refused(params, "", BY_THE_PROTOCOL).await;
        assert_eq!(action, AuditAction::UnknownTool);
        assert_eq!(reply["error"]["code"], -32602, "{reply}");
        assert!(reply["result"].is_null(), "{reply}");
    }

    // `null` is not an object either (`rmcp` ran this one until 3.13).
    let null = json!({ "name": "list_connections", "arguments": null });
    let (reply, action) = wire
        .refused(Some(null), "list_connections", BY_THE_PROTOCOL)
        .await;
    assert_eq!(action, AuditAction::ListConnections);
    assert_eq!(reply["error"]["code"], -32602, "{reply}");
}

#[tokio::test]
async fn a_well_formed_call_is_audited_once_and_another_method_is_not() {
    let dir = spelaionssh_testing::folder();
    let mut wire = Wire::open(dir.path()).await;

    let reply = wire
        .request("tools/call", Some(json!({ "name": "list_connections" })))
        .await;
    assert_ne!(reply["result"]["isError"], true, "{reply}");
    let entries = wire.new_entries().await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].action, AuditAction::ListConnections);
    assert_eq!(entries[0].outcome, AuditOutcome::Done);
    assert_eq!(entries[0].client, "wire 1", "as `initialize` named it");

    // It decodes, so the core judges it: its entry says the command, as it always did.
    let reply = wire
        .request(
            "tools/call",
            Some(json!({
                "name": "run_command",
                "arguments": { "connection": "nowhere", "command": "uptime" },
            })),
        )
        .await;
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    let entries = wire.new_entries().await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].action, AuditAction::RunCommand);
    assert_eq!(entries[0].request, "uptime");

    // Not a call of a tool: rmcp's answer, and nothing in the audit.
    let reply = wire.request("tools/elsewhere", Some(json!({}))).await;
    assert_eq!(reply["error"]["code"], -32601, "{reply}");
    assert!(wire.new_entries().await.is_empty());
}

/// On MCP 2026-07-28 a client need not say `initialize`: it names itself in each request, and
/// that is the name its entry has, whichever tool it calls and however the call ends.
#[tokio::test]
async fn a_client_that_never_says_initialize_is_named_as_each_request_names_it() {
    let dir = spelaionssh_testing::folder();
    let mut wire = Wire::connect(dir.path()).await;
    wire.meta = Some(meta(Some(json!({ "name": "wire", "version": "1" }))));

    // The first thing it says is a call, and it runs.
    let call = json!({ "name": "list_connections", "arguments": {} });
    let reply = wire.request("tools/call", Some(call.clone())).await;
    assert_ne!(reply["result"]["isError"], true, "{reply}");
    let entries = wire.new_entries().await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].outcome, AuditOutcome::Done);
    assert_eq!(entries[0].client, "wire 1");

    for tool in &wire.tools().await {
        let name = tool["name"].as_str().unwrap();
        // Arguments the tool takes, so the core records the call.
        let whole = json!({ "name": name, "arguments": matching(tool) });
        let reply = wire.request("tools/call", Some(whole)).await;
        let entries = wire.new_entries().await;
        assert_eq!(entries.len(), 1, "{name}: {reply}: {entries:?}");
        assert_eq!(entries[0].client, "wire 1", "{name}");
        // Arguments it does not take, and arguments that are no object.
        if let Some(arguments) = mismatched(tool).into_iter().flatten().next() {
            let params = json!({ "name": name, "arguments": arguments });
            wire.refused(Some(params), name, DO_NOT_MATCH).await;
        }
        let params = json!({ "name": name, "arguments": MARKER });
        wire.refused(Some(params), name, BY_THE_PROTOCOL).await;
    }
    let unknown = json!({ "name": MARKER, "arguments": {} });
    wire.refused(Some(unknown.clone()), "", NO_SUCH_TOOL).await;

    // Another name in the next request, none, and one that cannot be read.
    for (client, named) in [
        (Some(json!({ "name": "other", "version": "2" })), "other 2"),
        (None, "unknown client"),
        (Some(json!({ "name": 7 })), "unknown client"),
    ] {
        wire.meta = Some(meta(client));
        wire.named = named;
        let reply = wire.request("tools/call", Some(call.clone())).await;
        assert_ne!(reply["result"]["isError"], true, "{reply}");
        let entries = wire.new_entries().await;
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert_eq!(entries[0].client, named);
        wire.refused(Some(unknown.clone()), "", NO_SUCH_TOOL).await;
    }
}

/// `rmcp` judges a request's `_meta` before any code of ours, and answers it by itself. The tool
/// named is one that would leave another entry had it run.
#[tokio::test]
async fn a_call_rmcp_refuses_for_its_meta_or_before_initialize_is_audited_once() {
    let dir = spelaionssh_testing::folder();
    let mut wire = Wire::open(dir.path()).await;
    for (version, code) in [("1999-01-01", -32022), ("2026-07-28", -32602)] {
        let meta = json!({ "io.modelcontextprotocol/protocolVersion": version, MARKER: MARKER });
        for (name, tool, as_action) in [
            ("run_command", "run_command", AuditAction::RunCommand),
            (
                "list_connections",
                "list_connections",
                AuditAction::ListConnections,
            ),
            (MARKER, "", AuditAction::UnknownTool),
        ] {
            let arguments = json!({ "connection": MARKER, "command": MARKER });
            let params = json!({ "name": name, "arguments": arguments, "_meta": meta });
            let (reply, action) = wire.refused(Some(params), tool, BY_THE_PROTOCOL).await;
            assert_eq!(action, as_action, "{version}");
            assert_eq!(reply["error"]["code"], code, "{version}: {reply}");
            assert!(reply["result"].is_null(), "{version}: {reply}");
        }
        // Another method refused the same way is not a call.
        let reply = wire
            .request("tools/list", Some(json!({ "_meta": meta })))
            .await;
        assert_eq!(reply["error"]["code"], code, "{version}: {reply}");
        assert!(wire.new_entries().await.is_empty(), "{version}: {reply}");
    }

    // Before `initialize`, a request has to say all of it there.
    let dir = spelaionssh_testing::folder();
    let mut wire = Wire::connect(dir.path()).await;
    wire.named = "unknown client";
    let call = json!({ "name": "run_command", "arguments": { "command": MARKER } });
    let (reply, action) = wire
        .refused(Some(call.clone()), "run_command", BY_THE_PROTOCOL)
        .await;
    assert_eq!(action, AuditAction::RunCommand);
    assert_eq!(reply["error"]["code"], -32602, "{reply}");
    let shapeless = json!({ "name": "run_command", "arguments": MARKER });
    wire.refused(Some(shapeless), "run_command", BY_THE_PROTOCOL)
        .await;
    // One that says who it is, and not all it has to.
    let mut incomplete = call.clone();
    incomplete["_meta"] = json!({
        "io.modelcontextprotocol/clientInfo": { "name": "wire", "version": "1" },
    });
    wire.named = "wire 1";
    wire.refused(Some(incomplete), "run_command", BY_THE_PROTOCOL)
        .await;

    // Being refused leaves the session as it was: it can still begin, and its calls run.
    let hello = json!({
        "protocolVersion": "2025-06-18",
        "capabilities": {},
        "clientInfo": { "name": "late", "version": "2" },
    });
    let reply = wire.request("initialize", Some(hello)).await;
    assert!(reply["error"].is_null(), "{reply}");
    let reply = wire
        .request("tools/call", Some(json!({ "name": "list_connections" })))
        .await;
    assert_ne!(reply["result"]["isError"], true, "{reply}");
    let entries = wire.new_entries().await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].outcome, AuditOutcome::Done);
    assert_eq!(entries[0].client, "late 2");
}

/// Everything a client can do with an id to have a call answered with no entry, or with two: it
/// uses it again before its answer, for calls that run, calls `rmcp` refuses at once or later,
/// other methods, and cancellations of any of them. `rmcp` drops some of those replies.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ids_used_again_before_their_answer_leave_one_entry_for_each_call() {
    const IDS: usize = 60;
    let dir = spelaionssh_testing::folder();
    let mut wire = Wire::open(dir.path()).await;
    let old = json!({ "io.modelcontextprotocol/protocolVersion": "1999-01-01" });
    let calls = [
        json!({ "name": "list_connections" }),
        json!({ "name": "run_command", "arguments": MARKER }),
        json!({ "name": "list_clusters", "arguments": {}, "_meta": old }),
        json!({ "name": "list_connections", "arguments": {} }),
        json!({ "name": MARKER }),
        json!({ "name": "read_file", "arguments": { "path": 7 } }),
    ];
    // Each id in one write, in another order each time.
    for id in 0..IDS {
        let mut lines = String::new();
        for at in 0..calls.len() {
            let params = &calls[(at * (1 + 4 * (id % 2)) + id) % calls.len()];
            let call =
                json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params });
            lines.push_str(&format!("{call}\n"));
            if (id + at) % 4 == 0 {
                let ping = json!({ "jsonrpc": "2.0", "id": id, "method": "ping" });
                lines.push_str(&format!("{ping}\n"));
            }
            if (id + at) % 5 == 0 {
                let cancel = json!({
                    "jsonrpc": "2.0",
                    "method": "notifications/cancelled",
                    "params": { "requestId": id },
                });
                lines.push_str(&format!("{cancel}\n"));
            }
        }
        wire.write.write_all(lines.as_bytes()).await.unwrap();
    }

    // A call refused whose reply `rmcp` dropped has its entry at the next reply with its id.
    let mut entries = Vec::new();
    let expected = IDS * calls.len();
    for _ in 0..100 {
        for id in 0..IDS {
            let ping = json!({ "jsonrpc": "2.0", "id": id, "method": "ping" });
            wire.send(&ping).await;
        }
        while let Ok(line) =
            tokio::time::timeout(Duration::from_millis(100), wire.lines.next_line()).await
        {
            line.unwrap().expect("the server is still there");
        }
        entries.extend(wire.new_entries().await);
        if entries.len() >= expected {
            break;
        }
    }
    let of = |action: AuditAction, tool: &str| {
        entries
            .iter()
            .filter(|entry| {
                // What ran says how many it listed, and has no name in `request`.
                entry.action == action && (entry.request == tool || entry.request.is_empty())
            })
            .count()
    };
    assert_eq!(entries.len(), expected);
    assert_eq!(
        of(AuditAction::ListConnections, "list_connections"),
        2 * IDS
    );
    assert_eq!(of(AuditAction::RunCommand, "run_command"), IDS);
    assert_eq!(of(AuditAction::UnknownTool, ""), IDS);
    assert_eq!(of(AuditAction::ReadFile, "read_file"), IDS);
    assert!(!format!("{entries:?}").contains(MARKER));
}

/// What `rmcp` answers with no id, or not at all, is not a call it answered: no entry.
#[tokio::test]
async fn what_is_not_a_call_the_server_answers_leaves_no_entry() {
    let dir = spelaionssh_testing::folder();
    let mut wire = Wire::open(dir.path()).await;
    for line in [
        "not json".to_owned(),
        json!({ "jsonrpc": "2.0", "method": "tools/call", "params": { "name": "list_connections" } })
            .to_string(),
        json!({ "jsonrpc": "2.0", "id": 573, "method": "tools/call", "params": [MARKER] })
            .to_string(),
        json!({ "jsonrpc": "2.0", "id": 573, "method": "tools/call", "params": MARKER })
            .to_string(),
    ] {
        wire.write
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
        while let Ok(reply) =
            tokio::time::timeout(Duration::from_millis(300), wire.lines.next_line()).await
        {
            let reply = reply.unwrap().expect("the server is still there");
            let reply: Value = serde_json::from_str(&reply).unwrap();
            assert_eq!(reply["error"]["code"], -32600, "{line}: {reply}");
            assert!(reply["id"].is_null(), "{line}: {reply}");
        }
        assert!(wire.new_entries().await.is_empty(), "{line}");
    }
}

/// What `rmcp` does with a line longer than it reads (ADR-044): it drops it before any code of
/// ours, and answers only when the id came early in it. The client's next call is served.
#[tokio::test]
async fn a_call_of_over_16_mib_runs_no_tool_and_is_not_audited() {
    let dir = spelaionssh_testing::folder();
    let mut wire = Wire::open(dir.path()).await;
    let too_long = "x".repeat(16 << 20);
    let reply = wire
        .request(
            "tools/call",
            Some(json!({ "name": "list_connections", "arguments": { "x": too_long } })),
        )
        .await;
    assert_eq!(reply["error"]["code"], -32600, "{reply}");
    assert!(reply["result"].is_null(), "{reply}");
    assert!(wire.new_entries().await.is_empty(), "{reply}");

    // The id after the arguments: no reply, so the next one read is the next call's.
    let line = format!(
        r#"{{"params":{{"name":"list_connections","arguments":{{"x":"{too_long}"}}}},"jsonrpc":"2.0","method":"tools/call","id":573}}"#
    );
    wire.write
        .write_all(format!("{line}\n").as_bytes())
        .await
        .unwrap();
    let reply = wire
        .request("tools/call", Some(json!({ "name": "list_connections" })))
        .await;
    assert_ne!(reply["result"]["isError"], true, "{reply}");
    let entries = wire.new_entries().await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].action, AuditAction::ListConnections);
}

#[tokio::test]
async fn a_call_that_does_not_decode_and_cannot_be_recorded_says_only_that() {
    let dir = spelaionssh_testing::folder();
    let mut wire = Wire::open(dir.path()).await;
    // The audit takes no more entries, as a full disk would not.
    rusqlite::Connection::open(dir.path().join("ssh").join(FILE_NAME))
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER no_more BEFORE INSERT ON audit_entry
             BEGIN SELECT RAISE(ABORT, 'no more entries'); END;",
        )
        .unwrap();
    let old = json!({ "io.modelcontextprotocol/protocolVersion": "1999-01-01" });
    for params in [
        json!({ "name": "run_command", "arguments": { "command": MARKER } }),
        json!({ "name": "run_command", "arguments": MARKER }),
        json!({ "name": "run_command", "arguments": {}, "_meta": old }),
        json!({ "name": MARKER }),
        json!({ "name": 7 }),
    ] {
        let reply = wire.request("tools/call", Some(params.clone())).await;
        let said = reply["result"]["content"][0]["text"]
            .as_str()
            .or(reply["error"]["message"].as_str())
            .unwrap();
        assert!(
            said.starts_with("the call was not recorded in the audit"),
            "{params}: {reply}"
        );
        for other in ["schema", "tool not found", "tools/call", "protocol", MARKER] {
            assert!(!reply.to_string().contains(other), "{params}: {reply}");
        }
        assert!(wire.new_entries().await.is_empty());
    }
}
