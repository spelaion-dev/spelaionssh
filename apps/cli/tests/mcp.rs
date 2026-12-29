//! The MCP threat model, end to end (SSH-65, `docs/mcp-security.md`): this binary's
//! `spelaionssh mcp`, started as an MCP client starts it, over standard input and output.
//! A password given through `env:` never reaches a result, a refusal or the audit, whether it
//! is right or wrong; and a call that needs the person is refused, never asked through the
//! client, even one that offers to ask (elicitation). Against testing/docker's target: without
//! its variables the test says it was skipped, and skipped is not tested.

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rmcp::model::{
    CallToolRequestParams, CallToolResult, ClientCapabilities, ClientConfig, ElicitRequestParams,
    ElicitResult, ElicitationAction, ElicitationCapability, Implementation,
};
use rmcp::service::{RequestContext, RoleClient};
use rmcp::{ClientHandler, ErrorData as McpError, ServiceExt};
use spelaionssh_store::{FILE_NAME, Store};
use spelaionssh_testing as env;

const RIGHT_VAR: &str = "SPELAION_THREAT_MODEL_RIGHT";
const WRONG_VAR: &str = "SPELAION_THREAT_MODEL_WRONG";
const WRONG: &str = "not-the-password-7f3a9c";
/// testing/docker's password for its user (`testing/docker/README.md`).
const RIGHT: &str = "spelaion-test";

/// A client that offers elicitation, and remembers whether the server ever used it.
#[derive(Clone, Default)]
struct Offering {
    asked: Arc<AtomicBool>,
}

impl ClientHandler for Offering {
    fn get_info(&self) -> ClientConfig {
        let mut elicitation = ElicitationCapability::default();
        elicitation.form = Some(Default::default());
        let mut capabilities = ClientCapabilities::default();
        capabilities.elicitation = Some(elicitation);
        ClientConfig::new(capabilities, Implementation::new("threat-model-test", "1"))
    }

    async fn create_elicitation(
        &self,
        _request: ElicitRequestParams,
        _context: RequestContext<RoleClient>,
    ) -> Result<ElicitResult, McpError> {
        self.asked.store(true, Ordering::SeqCst);
        Ok(ElicitResult::new(ElicitationAction::Decline))
    }
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// `right` and `wrong` log in with a password from the environment; `stranger` is a server
/// whose key nobody accepted.
fn personal() -> Option<spelaionssh_testing::Folder> {
    let target = env::address(env::SSH_TARGET)?;
    let stranger = env::address(env::SSH_NOSFTP)?;
    let keys = env::keys()?;
    let dir = spelaionssh_testing::folder();
    let server = |address: &str, auth: &str| {
        let (host, port) = address.rsplit_once(':').unwrap();
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\n{auth}",
            env::SSH_USER
        )
    };
    let password =
        |var: &str| format!("auth = [\"password\"]\npassword = {{ secret = \"env:{var}\" }}\n");
    write(
        dir.path(),
        "servers/right.toml",
        &server(&target, &password(RIGHT_VAR)),
    );
    write(
        dir.path(),
        "servers/wrong.toml",
        &server(&target, &password(WRONG_VAR)),
    );
    let key = keys.join("id_ed25519");
    write(
        dir.path(),
        "servers/stranger.toml",
        &server(
            &stranger,
            &format!("auth = [\"key\"]\nidentity_file = '{}'\n", key.display()),
        ),
    );
    let mut agents = String::from("schema_version = 1\n");
    for id in ["right", "wrong", "stranger"] {
        agents.push_str(&format!(
            "\n[[access]]\nserver = \"{id}\"\nrun_commands = true\n"
        ));
    }
    write(dir.path(), "ssh/agents.toml", &agents);
    // The stranger's key is left out: nobody accepted it.
    let (_, stranger_port) = stranger.rsplit_once(':').unwrap();
    let known = std::fs::read_to_string(keys.join("known_hosts")).unwrap();
    let kept: String = known
        .lines()
        .filter(|line| !line.contains(&format!("]:{stranger_port} ")))
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(dir.path().join("known_hosts"), kept).unwrap();
    Some(dir)
}

fn text(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|content| content.as_text().map(|text| text.text.clone()))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn no_password_reaches_the_agent_and_nothing_is_asked_through_its_client() {
    let Some(dir) = personal() else {
        return;
    };
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_spelaionssh"))
        .arg("mcp")
        .env("SPELAION_USER_DIR", dir.path())
        .env(RIGHT_VAR, RIGHT)
        .env(WRONG_VAR, WRONG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let io = (child.stdout.take().unwrap(), child.stdin.take().unwrap());
    let offering = Offering::default();
    let client = offering.clone().serve(io).await.unwrap();
    let run = |connection: &'static str, command: &'static str| {
        let mut params = CallToolRequestParams::new("run_command");
        params.arguments = serde_json::json!({ "connection": connection, "command": command })
            .as_object()
            .cloned();
        let call = client.call_tool(params);
        async move {
            tokio::time::timeout(Duration::from_secs(60), call)
                .await
                .expect("an answer in time, never a question")
                .expect("a tool result")
        }
    };

    let ran = run("right", "echo agent-ran").await;
    assert_ne!(ran.is_error, Some(true), "{}", text(&ran));
    assert!(text(&ran).contains("agent-ran"), "{}", text(&ran));
    let refused = run("wrong", "echo never").await;
    assert_eq!(refused.is_error, Some(true), "{}", text(&refused));
    let unknown = run("stranger", "echo never").await;
    assert_eq!(unknown.is_error, Some(true), "{}", text(&unknown));
    assert!(text(&unknown).contains("SpelaionSSH"), "{}", text(&unknown));

    let said = [text(&ran), text(&refused), text(&unknown)].concat();
    assert!(
        !said.contains(RIGHT),
        "the right password reached the agent: {said}"
    );
    assert!(
        !said.contains(WRONG),
        "the wrong password reached the agent: {said}"
    );
    assert!(
        !offering.asked.load(Ordering::SeqCst),
        "the server asked the person through the agent's client"
    );
    client.cancel().await.ok();
    let _ = child.wait().await;

    let store = Store::open(dir.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    let audit = format!("{:?}", store.audit(10).await.unwrap());
    assert!(audit.contains("agent-ran"), "{audit}");
    assert!(!audit.contains(RIGHT), "{audit}");
    assert!(!audit.contains(WRONG), "{audit}");
}
