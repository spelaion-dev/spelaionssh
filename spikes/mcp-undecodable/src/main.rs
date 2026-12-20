//! SSH-254: which malformed `tools/call` requests reach a server's own code in rmcp 3.12.1,
//! and where an audit entry could be written for each. Throwaway.
//!
//! The server has two tools with the same arguments:
//! - `baseline` takes rmcp's own `Parameters<Args>`, as every tool of `spelaionssh mcp` does;
//! - `decoded` takes this file's `Parameters<Args>`, an extractor that never fails: the
//!   handler gets the decoding's outcome and records it.
//!
//! Its `call_tool` is written by hand (`#[tool_handler]` then leaves it alone) and records
//! every request rmcp hands to it before routing it. The client writes raw JSON-RPC lines and
//! prints, for each case, the reply and what the server's code saw.

use std::borrow::Cow;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rmcp::handler::server::common::FromContextPart;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::model::{CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use serde::Deserialize;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct Args {
    /// A required string.
    pub command: String,
    /// An optional number.
    pub timeout: Option<u64>,
}

/// Arguments that may not have decoded. Named `Parameters` because `#[tool]` finds the input
/// schema by that name (the last segment of the type's path), so the listing is unchanged.
pub struct Parameters<T>(pub Result<T, Undecodable>);

/// The arguments did not decode. It keeps serde's message for the agent's reply only: it
/// can repeat what the agent sent, so it never goes into the record.
pub struct Undecodable(pub String);

impl<T: schemars::JsonSchema> schemars::JsonSchema for Parameters<T> {
    fn schema_name() -> Cow<'static, str> {
        T::schema_name()
    }
    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        T::json_schema(generator)
    }
}

impl<S, T: serde::de::DeserializeOwned> FromContextPart<ToolCallContext<'_, S>> for Parameters<T> {
    fn from_context_part(context: &mut ToolCallContext<'_, S>) -> Result<Self, ErrorData> {
        let arguments = context.arguments.take().unwrap_or_default();
        Ok(Self(
            serde_json::from_value(serde_json::Value::Object(arguments))
                .map_err(|error| Undecodable(error.to_string())),
        ))
    }
}

#[derive(Clone, Default)]
struct Server {
    /// What the server's own code saw, in order: the stand-in for the audit.
    seen: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn saw(&self, what: String) {
        self.seen.lock().unwrap().push(what);
    }
}

#[tool_router]
impl Server {
    #[tool(description = "rmcp's Parameters")]
    async fn baseline(
        &self,
        rmcp::handler::server::wrapper::Parameters(args): rmcp::handler::server::wrapper::Parameters<Args>,
    ) -> Result<CallToolResult, ErrorData> {
        self.saw(format!("baseline handler ran with {args:?}"));
        Ok(CallToolResult::success(vec![ContentBlock::text("ran")]))
    }

    #[tool(description = "the spike's Parameters")]
    async fn decoded(&self, Parameters(args): Parameters<Args>) -> Result<CallToolResult, ErrorData> {
        match args {
            Ok(args) => {
                self.saw(format!("decoded handler ran with {args:?}"));
                Ok(CallToolResult::success(vec![ContentBlock::text("ran")]))
            }
            Err(Undecodable(serde)) => {
                // The record: the tool's name and a fixed reason, never serde's words.
                self.saw("RECORD decoded: Refused, the arguments do not match its schema".into());
                Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                    "Refused: the arguments do not match decoded's schema ({serde})"
                ))]))
            }
        }
    }
}

#[tool_handler(name = "spike")]
impl ServerHandler for Server {
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let known = Self::tool_router().get(&request.name).is_some();
        self.saw(format!(
            "call_tool saw a call of a tool {} with arguments {}",
            if known { "of ours" } else { "not ours" },
            if request.arguments.is_some() { "present" } else { "absent" },
        ));
        let context = ToolCallContext::new(self, request, context);
        let routed = Self::tool_router().call(context).await;
        if let Ok(CallToolResponse::Complete(result)) = &routed
            && result.is_error == Some(true)
        {
            self.saw("call_tool got back a result marked as an error".into());
        }
        if let Err(error) = &routed {
            self.saw(format!("call_tool got back a protocol error {}", error.code.0));
        }
        routed
    }

    /// A request rmcp could not read as one it knows comes here with its method and raw
    /// params: a `tools/call` whose params do not have the shape of one included.
    async fn on_custom_request(
        &self,
        request: rmcp::model::CustomRequest,
        _context: RequestContext<RoleServer>,
    ) -> Result<rmcp::model::CustomResult, ErrorData> {
        if request.method == "tools/call" {
            let ours = request
                .params
                .as_ref()
                .and_then(|params| params.get("name"))
                .and_then(serde_json::Value::as_str)
                .and_then(|name| Self::tool_router().get(name).map(|tool| tool.name.clone()));
            self.saw(format!(
                "RECORD on_custom_request: a tools/call rmcp could not read, of {}",
                match &ours {
                    Some(name) => format!("our tool {name}"),
                    None => "no tool of ours".into(),
                }
            ));
            return Err(ErrorData::invalid_params(
                "Refused: a tools/call needs a tool's name and its arguments as an object",
                None,
            ));
        }
        Err(ErrorData::new(
            rmcp::model::ErrorCode::METHOD_NOT_FOUND,
            request.method,
            None,
        ))
    }
}

const CASES: &[(&str, &str)] = &[
    ("1. not JSON", r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"#),
    (
        "2a. arguments not an object",
        r#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"baseline","arguments":"rm -rf /"}}"#,
    ),
    (
        "2b. name not a string",
        r#"{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":7,"arguments":{}}}"#,
    ),
    (
        "2c. params missing",
        r#"{"jsonrpc":"2.0","id":13,"method":"tools/call"}"#,
    ),
    (
        "2d. params not an object",
        r#"{"jsonrpc":"2.0","id":23,"method":"tools/call","params":["decoded"]}"#,
    ),
    (
        "2e. a notification, no id",
        r#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"decoded","arguments":7}}"#,
    ),
    (
        "2f. a method we do not have",
        r#"{"jsonrpc":"2.0","id":24,"method":"private-marker-573","params":{}}"#,
    ),
    (
        "3. a tool that is not ours",
        r#"{"jsonrpc":"2.0","id":14,"method":"tools/call","params":{"name":"private-marker-573","arguments":{}}}"#,
    ),
    (
        "4a. baseline: wrong type",
        r#"{"jsonrpc":"2.0","id":15,"method":"tools/call","params":{"name":"baseline","arguments":{"command":"ls","timeout":"private-marker-573"}}}"#,
    ),
    (
        "4b. baseline: required field missing",
        r#"{"jsonrpc":"2.0","id":16,"method":"tools/call","params":{"name":"baseline","arguments":{"timeout":5}}}"#,
    ),
    (
        "4c. baseline: no arguments",
        r#"{"jsonrpc":"2.0","id":17,"method":"tools/call","params":{"name":"baseline"}}"#,
    ),
    (
        "4d. decoded: wrong type",
        r#"{"jsonrpc":"2.0","id":18,"method":"tools/call","params":{"name":"decoded","arguments":{"command":"ls","timeout":"private-marker-573"}}}"#,
    ),
    (
        "4e. decoded: required field missing",
        r#"{"jsonrpc":"2.0","id":19,"method":"tools/call","params":{"name":"decoded","arguments":{"timeout":5}}}"#,
    ),
    (
        "4f. decoded: no arguments",
        r#"{"jsonrpc":"2.0","id":20,"method":"tools/call","params":{"name":"decoded"}}"#,
    ),
    (
        "5. decoded: good arguments",
        r#"{"jsonrpc":"2.0","id":21,"method":"tools/call","params":{"name":"decoded","arguments":{"command":"ls"}}}"#,
    ),
    (
        "6. tools/list",
        r#"{"jsonrpc":"2.0","id":22,"method":"tools/list"}"#,
    ),
];

#[tokio::main]
async fn main() {
    let (client_side, server_side) = tokio::io::duplex(1 << 16);
    let server = Server::default();
    let seen = server.seen.clone();
    let (server_read, server_write) = tokio::io::split(server_side);
    tokio::spawn(async move {
        let running = server.serve((server_read, server_write)).await.unwrap();
        let _ = running.waiting().await;
    });
    let (client_read, mut client_write) = tokio::io::split(client_side);
    let mut lines = BufReader::new(client_read).lines();

    let handshake = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"spike","version":"0"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
    ];
    client_write.write_all(format!("{}\n", handshake[0]).as_bytes()).await.unwrap();
    lines.next_line().await.unwrap();
    client_write.write_all(format!("{}\n", handshake[1]).as_bytes()).await.unwrap();

    for (case, line) in CASES {
        let before = seen.lock().unwrap().len();
        client_write.write_all(format!("{line}\n").as_bytes()).await.unwrap();
        let reply = tokio::time::timeout(Duration::from_millis(500), lines.next_line()).await;
        println!("== {case}");
        println!("   sent:  {line}");
        match reply {
            Ok(Ok(Some(reply))) => println!("   reply: {reply}"),
            Ok(other) => println!("   reply: (stream ended: {other:?})"),
            Err(_) => println!("   reply: none within 500 ms"),
        }
        let seen = seen.lock().unwrap();
        if seen.len() == before {
            println!("   the server's code saw nothing");
        }
        for what in &seen[before..] {
            println!("   saw:   {what}");
        }
    }
}
