//! A real MCP client on a server where the person approves each call in the app (ADR-034): the
//! call waits for the person's answer, is listed as asking, and a client that cancels the call
//! or goes away withdraws it, so an approval that comes afterwards runs nothing. No SSH server is
//! needed: the server is a TCP port that counts who knocks, so a call that reached it at all would
//! be seen.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::model::{CallToolRequest, CallToolRequestParams, CallToolResult, ClientRequest};
use rmcp::service::PeerRequestOptions;
use spelaionssh_config::AGENTS_FILE;
use spelaionssh_core::agents::CommandLimits;
use spelaionssh_core::approval::{
    ApprovalAnswer, ApprovalCall, ApprovalEnded, ApprovalEndpoint, ApprovalLimits, ApprovalNotice,
    ApprovalNotices, ApprovalRequest, NotWaiting,
};
use spelaionssh_mcp::McpServer;
use spelaionssh_store::{AuditAction, AuditOutcome, FILE_NAME, Store};

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

type Client = rmcp::service::RunningService<rmcp::RoleClient, ()>;

/// A personal folder whose `asks` is at a port that counts who knocks, with commands allowed and
/// approved in the app; the app's endpoint open over it; and an MCP client connected.
struct Fixture {
    personal: tempfile::TempDir,
    knocks: Arc<AtomicUsize>,
    endpoint: ApprovalEndpoint,
    notices: ApprovalNotices,
    client: Client,
}

impl Fixture {
    async fn new() -> Self {
        let personal = tempfile::tempdir().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let knocks = Arc::new(AtomicUsize::new(0));
        let counted = knocks.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                counted.fetch_add(1, Ordering::SeqCst);
                drop(socket);
            }
        });
        let key = personal.path().join("no_such_key");
        write(
            personal.path(),
            "servers/asks.toml",
            &format!(
                "schema_version = 1\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"u\"\n\
                 auth = [\"key\"]\nidentity_file = '{}'\n",
                key.display()
            ),
        );
        write(
            personal.path(),
            AGENTS_FILE,
            "schema_version = 1\n\n[[access]]\nserver = \"asks\"\nrun_commands = true\n\
             approve_in_app = true\n",
        );
        let (endpoint, notices) = ApprovalEndpoint::open(personal.path()).unwrap();
        let server = McpServer::open(personal.path(), CommandLimits::default())
            .await
            .unwrap();
        server.set_approval_limits(ApprovalLimits {
            answer_within: Duration::from_secs(20),
            connect_within: Duration::from_secs(5),
        });
        let (server_io, client_io) = tokio::io::duplex(1 << 16);
        let (input, output) = tokio::io::split(server_io);
        tokio::spawn(server.serve_io(input, output));
        let client = ().serve(tokio::io::split(client_io)).await.unwrap();
        Self {
            personal,
            knocks,
            endpoint,
            notices,
            client,
        }
    }

    /// Whether the server was reached, after a moment for a knock to land.
    async fn reached(&self) -> bool {
        tokio::time::sleep(Duration::from_millis(300)).await;
        self.knocks.load(Ordering::SeqCst) > 0
    }

    /// The next question, past the ends of earlier ones.
    async fn asked(&mut self) -> ApprovalRequest {
        loop {
            match tokio::time::timeout(Duration::from_secs(10), self.notices.recv())
                .await
                .expect("a question within 10 s")
                .expect("the endpoint is open")
            {
                ApprovalNotice::Asked(request) => return request,
                ApprovalNotice::Ended { .. } => {}
            }
        }
    }

    /// How the open question ended, within `within`.
    async fn ended(&mut self, within: Duration) -> ApprovalEnded {
        match tokio::time::timeout(within, self.notices.recv())
            .await
            .expect("the question ended in time")
            .expect("the endpoint is open")
        {
            ApprovalNotice::Ended { why, .. } => why,
            ApprovalNotice::Asked(request) => panic!("another question: {request:?}"),
        }
    }

    async fn audit(&self) -> Vec<(AuditAction, AuditOutcome, String)> {
        let store = Store::open(self.personal.path().join("ssh").join(FILE_NAME))
            .await
            .unwrap();
        let mut records = store.audit(50).await.unwrap();
        records.reverse();
        records
            .into_iter()
            .map(|record| {
                (
                    record.entry.action,
                    record.entry.outcome,
                    record.entry.message,
                )
            })
            .collect()
    }
}

fn run_params(command: &str) -> CallToolRequestParams {
    let mut params = CallToolRequestParams::new("run_command");
    params.arguments = serde_json::json!({ "connection": "asks", "command": command })
        .as_object()
        .cloned();
    params
}

fn text(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|content| content.as_text().map(|text| text.text.clone()))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_waits_for_the_persons_answer_and_only_an_approval_lets_it_through() {
    let mut fx = Fixture::new().await;

    // Listed as asking the person.
    let mut params = CallToolRequestParams::new("list_connections");
    params.arguments = Some(serde_json::Map::new());
    let listed = fx.client.call_tool(params).await.unwrap();
    let listed: serde_json::Value = serde_json::from_str(&text(&listed)).unwrap();
    assert_eq!(listed[0]["connection"], "asks");
    assert_eq!(listed[0]["approve_in_app"], true);

    // Refused by the person: nothing reaches the server.
    let call = tokio::spawn({
        let peer = fx.client.peer().clone();
        async move { peer.call_tool(run_params("rm -rf /tmp/refused")).await }
    });
    let request = fx.asked().await;
    assert_eq!(
        request.call,
        ApprovalCall::RunCommand {
            command: "rm -rf /tmp/refused".into()
        }
    );
    assert!(request.client.contains("rmcp"), "{}", request.client);
    fx.endpoint
        .answer(&request.id, ApprovalAnswer::Refuse)
        .unwrap();
    let refused = call.await.unwrap().unwrap();
    assert_eq!(refused.is_error, Some(true), "{}", text(&refused));
    assert!(text(&refused).contains("refused"), "{}", text(&refused));
    assert!(text(&refused).contains("Nothing ran"), "{}", text(&refused));
    assert!(!fx.reached().await, "a refused call reached the server");

    // Approved: the call goes on to the server.
    let call = tokio::spawn({
        let peer = fx.client.peer().clone();
        async move { peer.call_tool(run_params("echo approved")).await }
    });
    let request = fx.asked().await;
    fx.endpoint
        .answer(&request.id, ApprovalAnswer::Approve)
        .unwrap();
    let ran = call.await.unwrap().unwrap();
    assert!(
        fx.reached().await,
        "the approved call never reached the server"
    );
    assert!(!text(&ran).contains("approval"), "{}", text(&ran));

    let audit = fx.audit().await;
    let approvals: Vec<_> = audit
        .iter()
        .filter(|(action, _, _)| *action == AuditAction::ApproveInApp)
        .map(|(_, outcome, _)| *outcome)
        .collect();
    assert_eq!(approvals, [AuditOutcome::Refused, AuditOutcome::Done]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_the_client_cancels_is_withdrawn_and_an_approval_afterwards_runs_nothing() {
    let mut fx = Fixture::new().await;
    let handle = fx
        .client
        .send_cancellable_request(
            ClientRequest::CallToolRequest(CallToolRequest::new(run_params("touch /tmp/late"))),
            PeerRequestOptions::no_options(),
        )
        .await
        .unwrap();
    let request = fx.asked().await;
    handle
        .cancel(Some("the agent gave up".into()))
        .await
        .unwrap();
    assert_eq!(
        fx.ended(Duration::from_secs(5)).await,
        ApprovalEnded::Withdrawn
    );
    assert_eq!(
        fx.endpoint.answer(&request.id, ApprovalAnswer::Approve),
        Err(NotWaiting)
    );
    assert!(!fx.reached().await, "a cancelled call reached the server");
    let audit = fx.audit().await;
    assert!(
        audit.iter().any(|(action, outcome, result)| {
            *action == AuditAction::ApproveInApp
                && *outcome == AuditOutcome::Refused
                && result.contains("withdrawn")
        }),
        "{audit:?}"
    );

    // The server still answers the client afterwards.
    let call = tokio::spawn({
        let peer = fx.client.peer().clone();
        async move { peer.call_tool(run_params("true")).await }
    });
    let request = fx.asked().await;
    fx.endpoint
        .answer(&request.id, ApprovalAnswer::Refuse)
        .unwrap();
    let refused = call.await.unwrap().unwrap();
    assert!(text(&refused).contains("refused"), "{}", text(&refused));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_goes_away_withdraws_its_call_at_once() {
    let mut fx = Fixture::new().await;
    let peer = fx.client.peer().clone();
    let call = tokio::spawn(async move { peer.call_tool(run_params("touch /tmp/gone")).await });
    let request = fx.asked().await;
    let Fixture {
        client,
        mut notices,
        endpoint,
        personal: _personal,
        knocks,
        ..
    } = fx;
    client.cancel().await.unwrap();
    call.abort();
    // At once: before rmcp's own wait for calls in flight to end.
    let why = match tokio::time::timeout(Duration::from_secs(3), notices.recv())
        .await
        .expect("withdrawn within 3 s of the client going away")
        .expect("the endpoint is open")
    {
        ApprovalNotice::Ended { why, .. } => why,
        ApprovalNotice::Asked(request) => panic!("another question: {request:?}"),
    };
    assert_eq!(why, ApprovalEnded::Withdrawn);
    assert_eq!(
        endpoint.answer(&request.id, ApprovalAnswer::Approve),
        Err(NotWaiting)
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(knocks.load(Ordering::SeqCst), 0, "a withdrawn call ran");
}

/// The person takes the server's access away in the files, as the app does from its own process,
/// while the card waits, and then approves it: the agent is told to call again, and that call
/// is refused with no question.
#[tokio::test(flavor = "multi_thread")]
async fn an_approval_after_the_access_was_taken_away_runs_nothing() {
    let mut fx = Fixture::new().await;
    let call = tokio::spawn({
        let peer = fx.client.peer().clone();
        async move { peer.call_tool(run_params("touch /tmp/taken-away")).await }
    });
    let request = fx.asked().await;
    write(
        fx.personal.path(),
        AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"asks\"\nread_files = true\n\
         approve_in_app = true\n",
    );
    fx.endpoint
        .answer(&request.id, ApprovalAnswer::Approve)
        .unwrap();
    let refused = call.await.unwrap().unwrap();
    assert_eq!(refused.is_error, Some(true), "{}", text(&refused));
    assert!(text(&refused).contains("Nothing ran"), "{}", text(&refused));
    assert!(text(&refused).contains("call again"), "{}", text(&refused));

    let peer = fx.client.peer().clone();
    let again = tokio::time::timeout(
        Duration::from_secs(5),
        peer.call_tool(run_params("touch /tmp/taken-away")),
    )
    .await
    .expect("refused without asking")
    .unwrap();
    assert!(text(&again).contains("not turned on"), "{}", text(&again));
    assert!(!fx.reached().await, "the call reached the server");

    let audit = fx.audit().await;
    let outcomes: Vec<_> = audit
        .iter()
        .map(|(action, outcome, _)| (*action, *outcome))
        .collect();
    assert_eq!(
        outcomes,
        [
            (AuditAction::ApproveInApp, AuditOutcome::Done),
            (AuditAction::RunCommand, AuditOutcome::Refused),
            (AuditAction::RunCommand, AuditOutcome::Refused),
        ]
    );
}
