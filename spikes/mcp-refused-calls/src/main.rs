//! SSH-322: which `tools/call` requests rmcp answers with their id before a server's own code
//! runs, and which of two wrappers of ours could audit them. Throwaway.
//!
//! One server with one tool, whose `call_tool` and `on_custom_request` write the stand-in for
//! the audit as `spelaionssh mcp` does, served three ways:
//! - `handlers`: as the product does today;
//! - `service`: inside [`AuditedService`], our own `Service` around the server;
//! - `transport`: over [`AuditedTransport`], our own `Transport` around rmcp's.
//!
//! The client writes raw JSON-RPC lines. Each case prints the reply and the entries each way.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ClientNotification, ClientRequest,
    ContentBlock, CustomRequest, CustomResult, ErrorCode, JsonRpcMessage, RequestId, ServerConfig,
    ServerResult,
};
use rmcp::service::{
    NotificationContext, RequestContext, RunningService, RxJsonRpcMessage, ServerInitializeError,
    Service, TxJsonRpcMessage,
};
use rmcp::transport::{IntoTransport, Transport};
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf};

/// The stand-in for the audit: what wrote each entry, and the tool it names.
#[derive(Clone, Default)]
struct Audit {
    entries: Arc<Mutex<Vec<String>>>,
    /// The audit takes no more entries, as a full disk would not.
    full: Arc<AtomicBool>,
}

impl Audit {
    /// Slow on purpose: a reply that did not wait for its entry would be seen before it.
    async fn write(&self, entry: String) -> Result<(), ErrorData> {
        tokio::time::sleep(Duration::from_millis(5)).await;
        if self.full.load(Ordering::SeqCst) {
            return Err(not_recorded());
        }
        self.entries.lock().unwrap().push(entry);
        Ok(())
    }
}

fn not_recorded() -> ErrorData {
    ErrorData::internal_error("the call was not recorded in the audit", None)
}

/// The tool a request calls, when it is a `tools/call`: ours by its name, or none of ours.
fn called(request: &ClientRequest) -> Option<&'static str> {
    let name = match request {
        ClientRequest::CallToolRequest(call) => Some(call.params.name.as_ref()),
        ClientRequest::CustomRequest(custom) if custom.method == "tools/call" => custom
            .params
            .as_ref()
            .and_then(|params| params.get("name"))
            .and_then(Value::as_str),
        _ => return None,
    };
    Some(if name == Some("wait") { "wait" } else { "a tool that does not exist" })
}

// ---------------------------------------------------------------- the server, as the product's

#[derive(Clone, Default)]
struct Server {
    audit: Audit,
    calls: Calls,
}

#[tool_router]
impl Server {
    #[tool(description = "Waits a little")]
    async fn wait(&self) -> Result<CallToolResult, ErrorData> {
        tokio::time::sleep(Duration::from_millis(20)).await;
        self.audit.write("handler: wait, done".into()).await?;
        Ok(CallToolResult::success(vec![ContentBlock::text("ran")]))
    }
}

#[tool_handler(name = "spike")]
impl ServerHandler for Server {
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        reached();
        self.calls.ours(&context.id);
        let router = Self::tool_router();
        if router.get(&request.name).is_none() {
            self.audit
                .write("call_tool: a tool that does not exist, refused".into())
                .await?;
        }
        router.call(ToolCallContext::new(self, request, context)).await
    }

    async fn on_custom_request(
        &self,
        request: CustomRequest,
        context: RequestContext<RoleServer>,
    ) -> Result<CustomResult, ErrorData> {
        reached();
        self.calls.ours(&context.id);
        if request.method != "tools/call" {
            return Err(ErrorData::new(ErrorCode::METHOD_NOT_FOUND, request.method, None));
        }
        self.audit
            .write("on_custom_request: a call without its shape, refused".into())
            .await?;
        Err(ErrorData::invalid_params("Refused: not the shape of a tools/call", None))
    }
}

// ------------------------------------------------------------------------ 1. our own `Service`

tokio::task_local! {
    /// Whether the call being served reached the server's own code.
    static REACHED: Arc<AtomicBool>;
}

fn reached() {
    let _ = REACHED.try_with(|reached| reached.store(true, Ordering::SeqCst));
}

struct AuditedService(Server);

impl Service<RoleServer> for AuditedService {
    async fn handle_request(
        &self,
        request: ClientRequest,
        context: RequestContext<RoleServer>,
    ) -> Result<ServerResult, ErrorData> {
        let Some(tool) = called(&request) else {
            return self.0.handle_request(request, context).await;
        };
        let reached = Arc::new(AtomicBool::new(false));
        let answer = REACHED
            .scope(reached.clone(), self.0.handle_request(request, context))
            .await;
        if !reached.load(Ordering::SeqCst) {
            self.0
                .audit
                .write(format!("service: {tool}, refused by the protocol"))
                .await?;
        }
        answer
    }

    async fn handle_notification(
        &self,
        notification: ClientNotification,
        context: NotificationContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        self.0.handle_notification(notification, context).await
    }

    fn get_info(&self) -> ServerConfig {
        ServerHandler::get_info(&self.0)
    }

    fn supported_protocol_versions(
        &self,
    ) -> std::borrow::Cow<'static, [rmcp::model::ProtocolVersion]> {
        ServerHandler::supported_protocol_versions(&self.0)
    }
}

// ---------------------------------------------------------------------- 2. our own `Transport`

/// The calls received and not yet taken by the server's own code, by their id. A client may
/// repeat an id, so each has a list: as many entries as calls, whatever order they end in.
#[derive(Clone, Default)]
struct Calls(Arc<Mutex<HashMap<RequestId, Vec<&'static str>>>>);

impl Calls {
    fn received(&self, id: &RequestId, tool: &'static str) {
        self.0.lock().unwrap().entry(id.clone()).or_default().push(tool);
    }

    /// The server's own code has a call of `id`: it writes the entry.
    fn ours(&self, id: &RequestId) {
        self.take(id);
    }

    fn take(&self, id: &RequestId) -> Option<&'static str> {
        let mut calls = self.0.lock().unwrap();
        let waiting = calls.get_mut(id)?;
        let tool = waiting.pop();
        if waiting.is_empty() {
            calls.remove(id);
        }
        tool
    }
}

/// rmcp's own transport, untouched: this sees the messages it read and the ones it will write.
struct AuditedTransport<T> {
    inner: T,
    calls: Calls,
    audit: Audit,
}

impl<T: Transport<RoleServer>> Transport<RoleServer> for AuditedTransport<T> {
    type Error = T::Error;

    fn send(
        &mut self,
        item: TxJsonRpcMessage<RoleServer>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
        let answered = match &item {
            JsonRpcMessage::Response(response) => Some(response.id.clone()),
            JsonRpcMessage::Error(error) => error.id.clone(),
            _ => None,
        };
        // A call answered while no code of ours took it: rmcp refused it by itself.
        let refused = match answered.and_then(|id| Some((self.calls.take(&id)?, id))) {
            Some((tool, id)) => {
                let instead = JsonRpcMessage::error(not_recorded(), Some(id));
                // Boxed: its type would otherwise hold `self.inner` borrowed.
                let instead: BoxFuture<'static, _> = Box::pin(self.inner.send(instead));
                Some((tool, instead))
            }
            None => None,
        };
        let answer = self.inner.send(item);
        let audit = self.audit.clone();
        async move {
            if let Some((tool, instead)) = refused {
                let entry = format!("transport: {tool}, refused by the protocol");
                if audit.write(entry).await.is_err() {
                    return instead.await;
                }
            }
            answer.await
        }
    }

    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleServer>> {
        // rmcp drops this future at will: nothing is noted before the message is whole.
        let message = self.inner.receive().await;
        if let Some(JsonRpcMessage::Request(request)) = &message
            && let Some(tool) = called(&request.request)
        {
            self.calls.received(&request.id, tool);
        }
        message
    }

    async fn close(&mut self) -> Result<(), Self::Error> {
        self.inner.close().await
    }
}

// --------------------------------------------------------------------------------- the client

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Handlers,
    Service,
    Transport,
}

const WAYS: [(Way, &str); 3] = [
    (Way::Handlers, "handlers"),
    (Way::Service, "service"),
    (Way::Transport, "transport"),
];

/// Serves until the client goes away, which it may do before it says `initialize`.
async fn until_gone<S: Service<RoleServer>>(
    serving: Result<RunningService<RoleServer, S>, ServerInitializeError>,
) {
    if let Ok(running) = serving {
        let _ = running.waiting().await;
    }
}

struct Client {
    lines: Lines<BufReader<ReadHalf<DuplexStream>>>,
    write: tokio::io::WriteHalf<DuplexStream>,
    audit: Audit,
}

impl Client {
    async fn connect(way: Way, initialize: bool) -> Self {
        let (client, server) = tokio::io::duplex(1 << 16);
        let service = Server::default();
        let audit = service.audit.clone();
        let io = tokio::io::split(server);
        tokio::spawn(async move {
            match way {
                Way::Handlers => {
                    until_gone(service.serve(io).await).await;
                }
                Way::Service => {
                    until_gone(AuditedService(service).serve(io).await).await;
                }
                Way::Transport => {
                    let transport = AuditedTransport {
                        inner: IntoTransport::<RoleServer, _, _>::into_transport(io),
                        calls: service.calls.clone(),
                        audit: service.audit.clone(),
                    };
                    until_gone(service.serve(transport).await).await;
                }
            }
        });
        let (read, write) = tokio::io::split(client);
        let mut client = Self { lines: BufReader::new(read).lines(), write, audit };
        if initialize {
            client
                .send(&json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{
                    "protocolVersion":"2025-06-18","capabilities":{},
                    "clientInfo":{"name":"spike","version":"0"}}}))
                .await;
            client.reply().await;
            client.send(&json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await;
        }
        client
    }

    async fn send(&mut self, message: &Value) {
        self.write.write_all(format!("{message}\n").as_bytes()).await.unwrap();
    }

    async fn reply(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(20), self.lines.next_line())
            .await
            .expect("a reply in time")
            .unwrap()
            .expect("the server is still there");
        serde_json::from_str(&line).unwrap()
    }
}

fn said(reply: &Value) -> String {
    match &reply["error"] {
        Value::Null => format!("result {}", reply["result"]["content"][0]["text"]),
        error => format!("{} {}", error["code"], error["message"]),
    }
}

const VERSION: &str = "io.modelcontextprotocol/protocolVersion";

fn call(id: u64, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":params})
}

/// A case: its name, whether the client said `initialize`, and its one message.
fn cases() -> Vec<(&'static str, bool, Value)> {
    let complete = json!({
        VERSION: "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name":"spike","version":"0"},
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    vec![
        ("A. _meta names version 1999-01-01", true,
            call(1, json!({"name":"wait","arguments":{},"_meta":{VERSION:"1999-01-01"}}))),
        ("B. _meta names 2026-07-28, no capabilities", true,
            call(1, json!({"name":"wait","arguments":{},"_meta":{VERSION:"2026-07-28"}}))),
        ("C. before initialize, no _meta", false,
            call(1, json!({"name":"wait","arguments":{}}))),
        ("D. arguments not an object", true,
            call(1, json!({"name":"wait","arguments":"x"}))),
        ("E. name not a string", true,
            call(1, json!({"name":7,"arguments":{}}))),
        ("F. no params", true,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call"})),
        ("G. arguments null", true,
            call(1, json!({"name":"wait","arguments":null}))),
        ("H. a line over 16 MiB", true,
            call(1, json!({"name":"wait","arguments":{"x":"x".repeat(17 << 20)}}))),
        ("I. a tool that does not exist", true,
            call(1, json!({"name":"private-marker-573","arguments":{}}))),
        ("J. a good call", true,
            call(1, json!({"name":"wait","arguments":{}}))),
        ("K. a good call, 2026-07-28, no initialize", false,
            call(1, json!({"name":"wait","arguments":{},"_meta":complete}))),
        ("L. tools/list with A's _meta (not a call)", true,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{"_meta":{VERSION:"1999-01-01"}}})),
    ]
}

#[tokio::main]
async fn main() {
    for (case, initialize, message) in cases() {
        println!("== {case}");
        for (way, name) in WAYS {
            let mut client = Client::connect(way, initialize).await;
            client.send(&message).await;
            let reply = client.reply().await;
            // Read as soon as the reply is: an entry written after it would be missing.
            let entries = client.audit.entries.lock().unwrap().clone();
            println!("   {name:<9} {} {entries:?}", entries.len());
            if way == Way::Handlers {
                println!("             reply: {}", said(&reply));
            }
        }
    }

    println!("== The audit is full: the reply to A");
    for (way, name) in WAYS {
        let mut client = Client::connect(way, true).await;
        client.audit.full.store(true, Ordering::SeqCst);
        client.send(&cases()[0].2).await;
        println!("   {name:<9} {}", said(&client.reply().await));
    }

    println!("== 300 calls at once, a third refused for their _meta, every id used three times");
    for (way, name) in WAYS {
        let mut client = Client::connect(way, true).await;
        for sent in 0..300 {
            let mut params = json!({"name":"wait","arguments":{}});
            if sent % 3 == 0 {
                params["_meta"] = json!({VERSION:"1999-01-01"});
            }
            client.send(&call(100 + sent / 3, params)).await;
        }
        let mut replies = 0;
        while let Ok(Ok(Some(_))) =
            tokio::time::timeout(Duration::from_secs(1), client.lines.next_line()).await
        {
            replies += 1;
        }
        let entries = client.audit.entries.lock().unwrap().clone();
        let ran = entries.iter().filter(|entry| entry.starts_with("handler")).count();
        println!("   {name:<9} {replies} replies, {} entries ({ran} ran)", entries.len());
    }
}
