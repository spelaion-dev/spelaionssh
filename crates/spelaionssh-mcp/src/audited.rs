//! The calls `rmcp` refuses by itself, audited (ADR-044). `rmcp` judges a request's `_meta`, the
//! shape of a `tools/call` and what may come before `initialize`, and answers what it refuses
//! before any code of ours. This `Transport` holds `rmcp`'s own inside, framing included, and sees
//! only whole messages: those it read, and those it is about to write. A `tools/call` that goes in
//! and never reaches [`McpServer`](crate::McpServer) is one `rmcp` refused, and its entry is
//! written before the reply.
//!
//! Each call has one entry and never two. The two that could write it, this and our `call_tool`,
//! ask the same [`Progress`] for the call, and it gives it to one of them. That holds also when a
//! client uses an id again before its answer, which leaves no way to tell whose a reply is.
//!
//! What it does not see: a line `rmcp` drops before it is a message (over 16 MiB, not JSON).

use std::pin::Pin;
use std::sync::{Arc, Mutex};

use rmcp::RoleServer;
use rmcp::model::{
    ClientRequest, ErrorData, GetExtensions as _, GetMeta as _, JsonRpcMessage, RequestId,
};
use rmcp::service::{RxJsonRpcMessage, TxJsonRpcMessage};
use rmcp::transport::Transport;
use spelaionssh_core::Core;
use spelaionssh_store::{AuditAction, Store};

use crate::client::Client;
use crate::tool_named;

/// What the audit says of a call `rmcp` refused, whatever was wrong with it.
const REFUSED_BY_THE_PROTOCOL: &str = "the protocol refused the call before its tool";

/// The whole reply to a call whose entry could not be written.
const NOT_RECORDED: &str = "the call was not recorded in the audit, so its result is not returned";

/// Who has a call, and so who writes its entry.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Holder {
    /// `rmcp`, which gives it to our code or refuses it.
    Rmcp,
    /// Nobody: `rmcp` let go of it and our code never had it, so it refused it.
    Nobody,
    /// Our `call_tool`, which writes its entry.
    Tool,
    /// This transport, which writes that `rmcp` refused it. Our code must not run it any more.
    Transport,
}

/// Where a call is. All its changes are here.
#[derive(Clone)]
struct Progress(Arc<Mutex<Holder>>);

impl Progress {
    /// Changes the holder when `may` says so of the one there is; whether it did.
    fn pass(&self, to: Holder, may: impl FnOnce(Holder) -> bool) -> bool {
        let mut holder = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let passes = may(*holder);
        if passes {
            *holder = to;
        }
        passes
    }

    /// Our `call_tool` has the call: `false` when its entry says it was refused.
    fn to_tool(&self) -> bool {
        self.pass(Holder::Tool, |holder| match holder {
            Holder::Rmcp => true,
            Holder::Nobody | Holder::Tool | Holder::Transport => false,
        })
    }

    /// `rmcp` dropped the call.
    fn let_go(&self) {
        self.pass(Holder::Nobody, |holder| match holder {
            Holder::Rmcp => true,
            Holder::Nobody | Holder::Tool | Holder::Transport => false,
        });
    }

    /// A reply with the call's id is about to be written: whether this transport writes the
    /// call's entry. A call `rmcp` still holds is refused when the reply is an error: it is
    /// answered while `rmcp` holds it, or its id was used twice and the reply is of the other.
    fn to_transport(&self, error: bool) -> bool {
        self.pass(Holder::Transport, |holder| match holder {
            Holder::Rmcp => error,
            Holder::Nobody => true,
            Holder::Tool | Holder::Transport => false,
        })
    }

    fn has_its_entry(&self) -> bool {
        match *self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
        {
            Holder::Tool | Holder::Transport => true,
            Holder::Rmcp | Holder::Nobody => false,
        }
    }
}

/// Goes with the request through `rmcp`, in its extensions, to our `call_tool`.
#[derive(Clone)]
pub struct Ticket(Arc<OneTicket>);

struct OneTicket(Progress);

impl Ticket {
    /// Takes the call for its tool. `false` when it was already recorded as refused: it must not
    /// run, nor have another entry.
    pub fn take(&self) -> bool {
        self.0.0.to_tool()
    }
}

impl Drop for OneTicket {
    fn drop(&mut self) {
        self.0.let_go();
    }
}

/// A `tools/call` read, and what its entry says if `rmcp` refuses it: nothing of the request but
/// the client's name.
struct Call {
    id: RequestId,
    action: AuditAction,
    tool: &'static str,
    client: Client,
    progress: Progress,
}

pub struct AuditedTransport<T> {
    inner: T,
    core: Core,
    store: Store,
    /// The client as `initialize` named it: for the calls that do not name it themselves.
    initialized: Option<Client>,
    /// The calls read whose entry nobody has written.
    calls: Vec<Call>,
}

impl<T> AuditedTransport<T> {
    pub fn new(inner: T, core: Core, store: Store) -> Self {
        Self {
            inner,
            core,
            store,
            initialized: None,
            calls: Vec::new(),
        }
    }

    /// Notes a `tools/call`, and gives it the ticket our `call_tool` takes it with.
    fn note(&mut self, id: &RequestId, request: &mut ClientRequest) {
        if let ClientRequest::InitializeRequest(initialize) = request {
            self.initialized
                .get_or_insert_with(|| Client::named(&initialize.params.client_info));
            return;
        }
        let name = match request {
            ClientRequest::CallToolRequest(call) => Some(call.params.name.as_ref()),
            // One without its shape, which `rmcp` keeps as it came.
            ClientRequest::CustomRequest(custom) if custom.method == "tools/call" => custom
                .params
                .as_ref()
                .and_then(|params| params.get("name"))
                .and_then(serde_json::Value::as_str),
            // Every other method: `rmcp`'s enum is not ours to match whole.
            _ => return,
        };
        let (action, tool) = name
            .and_then(tool_named)
            .unwrap_or((AuditAction::UnknownTool, ""));
        let client = match (request.get_meta().client_info(), &self.initialized) {
            (Some(client), _) => Client::named(&client),
            (None, Some(client)) => client.clone(),
            (None, None) => Client::unknown(),
        };
        let progress = Progress(Arc::new(Mutex::new(Holder::Rmcp)));
        request
            .extensions_mut()
            .insert(Ticket(Arc::new(OneTicket(progress.clone()))));
        self.calls.retain(|call| !call.progress.has_its_entry());
        self.calls.push(Call {
            id: id.clone(),
            action,
            tool,
            client,
            progress,
        });
    }

    /// The calls of `id` that `rmcp` refused, once a reply with it is about to be written.
    fn refused(&mut self, id: &RequestId, error: bool) -> Vec<Call> {
        self.calls
            .extract_if(.., |call| {
                call.id == *id && call.progress.to_transport(error)
            })
            .collect()
    }
}

impl<T: Transport<RoleServer>> Transport<RoleServer> for AuditedTransport<T> {
    type Error = T::Error;

    fn send(
        &mut self,
        item: TxJsonRpcMessage<RoleServer>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
        let answered = match &item {
            JsonRpcMessage::Response(response) => Some((response.id.clone(), false)),
            JsonRpcMessage::Error(error) => error.id.clone().map(|id| (id, true)),
            JsonRpcMessage::Request(_) | JsonRpcMessage::Notification(_) => None,
        };
        let refused = answered.and_then(|(id, error)| {
            let calls = self.refused(&id, error);
            (!calls.is_empty()).then_some((id, calls))
        });
        // Both replies are made ready here, where the transport is at hand. The one that is not
        // awaited writes nothing.
        let refused = refused.map(|(id, calls)| {
            let instead =
                JsonRpcMessage::error(ErrorData::internal_error(NOT_RECORDED, None), Some(id));
            // Boxed: as it is, its type would keep `self.inner` borrowed.
            let instead: Pin<Box<dyn Future<Output = Result<(), T::Error>> + Send>> =
                Box::pin(self.inner.send(instead));
            (calls, instead)
        });
        let reply = self.inner.send(item);
        let (core, store) = (self.core.clone(), self.store.clone());
        async move {
            if let Some((calls, instead)) = refused {
                for call in calls {
                    let recorded = core
                        .agent_invalid_arguments(
                            &store,
                            call.client.name(),
                            call.action,
                            call.tool,
                            REFUSED_BY_THE_PROTOCOL,
                        )
                        .await;
                    if recorded.is_err() {
                        return instead.await;
                    }
                }
            }
            reply.await
        }
    }

    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleServer>> {
        // `rmcp` may drop this future at any time: nothing is noted before the message is whole.
        let mut message = self.inner.receive().await;
        if let Some(JsonRpcMessage::Request(request)) = &mut message {
            self.note(&request.id, &mut request.request);
        }
        message
    }

    async fn close(&mut self) -> Result<(), Self::Error> {
        self.inner.close().await
    }
}

/// The order of things a client on the wire cannot force: what is asked here is who writes the
/// entry when a reply and the call's own code race for it.
#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use serde_json::{Value, json};
    use spelaionssh_config::Config;
    use spelaionssh_core::KnownHosts;
    use spelaionssh_store::{AuditEntry, AuditOutcome};

    use super::*;

    /// Gives the messages it is told to, and keeps each reply with the entries there were when it
    /// was written.
    struct Told {
        reads: VecDeque<Value>,
        written: Arc<Mutex<Vec<(Value, usize)>>>,
        store: Store,
    }

    impl Transport<RoleServer> for Told {
        type Error = std::io::Error;

        fn send(
            &mut self,
            item: TxJsonRpcMessage<RoleServer>,
        ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
            let (written, store) = (self.written.clone(), self.store.clone());
            async move {
                let entries = store.audit(1000).await.unwrap().len();
                let reply = serde_json::to_value(&item).unwrap();
                written.lock().unwrap().push((reply, entries));
                Ok(())
            }
        }

        async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleServer>> {
            let message = self.reads.pop_front()?;
            Some(serde_json::from_value(message).unwrap())
        }

        async fn close(&mut self) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    struct Test {
        transport: AuditedTransport<Told>,
        written: Arc<Mutex<Vec<(Value, usize)>>>,
        store: Store,
        _dir: spelaionssh_testing::Folder,
    }

    impl Test {
        async fn new() -> Self {
            let dir = spelaionssh_testing::folder();
            let store = Store::open(dir.path().join("state.db")).await.unwrap();
            let core = Core::new(
                Config::load_now(dir.path()),
                KnownHosts::for_user(dir.path()),
            );
            let written = Arc::new(Mutex::new(Vec::new()));
            let told = Told {
                reads: VecDeque::new(),
                written: written.clone(),
                store: store.clone(),
            };
            Self {
                transport: AuditedTransport::new(told, core, store.clone()),
                written,
                store,
                _dir: dir,
            }
        }

        /// A call of `tool` with this id, as `rmcp` holds it: its request, ticket included.
        async fn call(&mut self, id: u32, tool: &str) -> ClientRequest {
            self.transport.inner.reads.push_back(json!({
                "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool },
            }));
            match self.transport.receive().await {
                Some(JsonRpcMessage::Request(request)) => request.request,
                _ => panic!("not a request"),
            }
        }

        /// Writes a reply with this id: the entries there were when it was written.
        async fn reply(&mut self, id: u32, error: bool) -> usize {
            let id = RequestId::Number(id.into());
            let reply = if error {
                JsonRpcMessage::error(ErrorData::invalid_request("no", None), Some(id))
            } else {
                JsonRpcMessage::response(rmcp::model::ServerResult::empty(()), id)
            };
            self.transport.send(reply).await.unwrap();
            self.written.lock().unwrap().last().unwrap().1
        }

        async fn entries(&self) -> Vec<AuditEntry> {
            let records = self.store.audit(1000).await.unwrap();
            records.into_iter().map(|record| record.entry).collect()
        }
    }

    fn ticket(request: &ClientRequest) -> Ticket {
        request.extensions().get::<Ticket>().unwrap().clone()
    }

    #[tokio::test]
    async fn a_call_answered_while_rmcp_holds_it_is_recorded_before_the_reply_and_never_runs() {
        let mut test = Test::new().await;
        let held = test.call(1, "run_command").await;
        assert_eq!(test.reply(1, true).await, 1, "the entry was there first");
        let entries = test.entries().await;
        assert_eq!(entries[0].outcome, AuditOutcome::Refused);
        assert_eq!(entries[0].action, AuditAction::RunCommand);
        assert_eq!(entries[0].request, "run_command");
        assert_eq!(entries[0].message, REFUSED_BY_THE_PROTOCOL);
        assert_eq!(entries[0].client, "unknown client");
        // It had its entry: our code may not run it, which would write another.
        assert!(!ticket(&held).take());
        drop(held);
        assert_eq!(test.reply(1, true).await, 1);
    }

    #[tokio::test]
    async fn a_call_its_tool_took_has_no_entry_of_ours_whatever_the_reply_says() {
        let mut test = Test::new().await;
        for (id, error) in [(1, true), (2, false)] {
            let held = test.call(id, "run_command").await;
            assert!(ticket(&held).take());
            assert_eq!(test.reply(id, error).await, 0);
            drop(held);
            assert_eq!(test.reply(id, error).await, 0);
        }
    }

    #[tokio::test]
    async fn the_result_of_another_request_with_its_id_does_not_refuse_a_call_yet_to_run() {
        let mut test = Test::new().await;
        let held = test.call(1, "run_command").await;
        assert_eq!(test.reply(1, false).await, 0);
        assert!(ticket(&held).take());
    }

    #[tokio::test]
    async fn a_call_rmcp_let_go_of_is_recorded_with_the_next_reply_of_its_id_and_only_that_id() {
        let mut test = Test::new().await;
        drop(test.call(1, "run_command").await);
        drop(test.call(1, "read_file").await);
        assert_eq!(test.reply(2, true).await, 0);
        assert_eq!(test.reply(1, false).await, 2);
        assert_eq!(test.reply(1, true).await, 2);
    }

    #[tokio::test]
    async fn calls_that_ended_are_not_kept() {
        let mut test = Test::new().await;
        for id in 0..50 {
            let held = test.call(id, "run_command").await;
            assert!(ticket(&held).take());
        }
        assert_eq!(test.transport.calls.len(), 1);
    }
}
