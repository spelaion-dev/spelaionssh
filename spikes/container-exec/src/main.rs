//! SSH-91, ADR-015's experiment: a shell in a container or a pod as a session. Throwaway code.
//!
//! Three ways in, the same checks for each:
//! - `docker`: `docker exec -it <container> sh` on an SSH exec channel with a PTY, through two
//!   hops, with the product's own transport (`spelaion-transport`). The command is built as
//!   ADR-022 says: a fixed program and options, and the container's name checked against an
//!   allowlist, written bare.
//! - `kubectl`: `kubectl exec -it <pod> -- sh` started here, from a list of arguments (no
//!   shell), in a local pseudo-terminal (`portable-pty`: ConPTY on Windows, a pty on Unix),
//!   with the spike's own kubeconfig only.
//! - `local-docker`: `docker exec -it <container> sh` the same way, for Docker on the person's
//!   own machine.
//!
//! The checks: the size, a resize, two full-screen programs (`top`, `vi`), Ctrl+C, a flood of
//! output and the shell still answering after it, and what the session sees when the container
//! or the pod ends.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use async_trait::async_trait;
use spelaion_transport::{
    AuthMethod, ChannelEvent, Connection, HopSpec, HostInfo, Interaction, KnownHosts, RouteSpec,
    Secret, SecretRequest, SessionChannel,
};
use tokio::sync::mpsc;

const CONTAINER: &str = "spelaionssh-spike-app";
const POD: &str = "spike-pod";
const NAMESPACE: &str = "default";
const WAIT: Duration = Duration::from_secs(15);
/// What the flood sends: 20 MB of `x`.
const FLOOD_BYTES: usize = 20_000_000;

// ------------------------------------------------------------------------------- names

/// A Docker container's name as Docker allows it: `[a-zA-Z0-9][a-zA-Z0-9_.-]+`, so never a
/// leading `-` and nothing a shell reads (ADR-022, part 3).
fn container_name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphanumeric())
        && name.len() <= 128
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// A pod's name as Kubernetes allows it (a DNS-1123 subdomain): lower-case letters, digits,
/// `-` and `.`, starting and ending with a letter or a digit, at most 253.
fn pod_name_ok(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 253
        && bytes[0].is_ascii_alphanumeric()
        && bytes[bytes.len() - 1].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'))
}

/// `docker exec` as a command for an SSH exec channel: fixed parts and a checked name.
fn docker_exec_command(container: &str) -> Result<String> {
    if !container_name_ok(container) {
        bail!("`{container}` is not a container name: refused before anything is sent");
    }
    Ok(format!("docker exec -it {container} sh"))
}

// ------------------------------------------------------------------------------- terminals

/// A session's terminal, whichever way it goes: bytes in, bytes out, a size, an end.
#[async_trait]
trait Term: Send {
    async fn write(&mut self, bytes: &[u8]) -> Result<()>;
    async fn resize(&mut self, cols: u16, rows: u16) -> Result<()>;
    /// The next bytes, or `None` once the program ended (with its status when known).
    async fn read(&mut self) -> Option<Vec<u8>>;
    /// How it ended, once `read` gave `None`.
    fn ended(&self) -> String;
}

struct SshTerm {
    channel: SessionChannel,
    exit: Option<String>,
}

#[async_trait]
impl Term for SshTerm {
    async fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.channel.write(bytes).await.map_err(|e| anyhow!("{e}"))
    }
    async fn resize(&mut self, cols: u16, rows: u16) -> Result<()> {
        self.channel
            .resize(cols.into(), rows.into())
            .await
            .map_err(|e| anyhow!("{e}"))
    }
    async fn read(&mut self) -> Option<Vec<u8>> {
        loop {
            match self.channel.next().await? {
                ChannelEvent::Data(data) | ChannelEvent::Stderr(data) => return Some(data),
                ChannelEvent::Eof => {}
                ChannelEvent::ExitStatus(status) => {
                    self.exit = Some(format!("exit status {status}"))
                }
                ChannelEvent::ExitSignal { signal, .. } => {
                    self.exit = Some(format!("signal {signal}"));
                }
            }
        }
    }
    fn ended(&self) -> String {
        self.exit
            .clone()
            .unwrap_or_else(|| "closed, no status".into())
    }
}

struct PtyTerm {
    master: Box<dyn portable_pty::MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    output: mpsc::UnboundedReceiver<Vec<u8>>,
}

impl PtyTerm {
    fn spawn(program: &Path, args: &[&str], env: &[(&str, &Path)]) -> Result<Self> {
        let system = portable_pty::native_pty_system();
        let pair = system
            .openpty(portable_pty::PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .context("a pseudo-terminal")?;
        // A list of arguments: no shell ever reads them.
        let mut command = portable_pty::CommandBuilder::new(program);
        command.args(args);
        for (name, value) in env {
            command.env(name, value);
        }
        let child = pair
            .slave
            .spawn_command(command)
            .context("the program starts")?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        let (sender, output) = mpsc::unbounded_channel();
        std::thread::spawn(move || {
            let mut buffer = [0u8; 65536];
            while let Ok(n) = reader.read(&mut buffer) {
                if n == 0 || sender.send(buffer[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            master: pair.master,
            writer,
            child,
            output,
        })
    }
}

#[async_trait]
impl Term for PtyTerm {
    async fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.writer.write_all(bytes)?;
        self.writer.flush()?;
        Ok(())
    }
    async fn resize(&mut self, cols: u16, rows: u16) -> Result<()> {
        self.master.resize(portable_pty::PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
    }
    async fn read(&mut self) -> Option<Vec<u8>> {
        loop {
            match tokio::time::timeout(Duration::from_millis(200), self.output.recv()).await {
                Ok(Some(bytes)) => {
                    // ConPTY asks where the cursor is (DSR) when it starts, and sends nothing
                    // more until a terminal answers: xterm.js does, so the spike does too.
                    if bytes.windows(4).any(|w| w == b"\x1b[6n") {
                        let _ = self.writer.write_all(b"\x1b[1;1R");
                        let _ = self.writer.flush();
                    }
                    return Some(bytes);
                }
                Ok(None) => return None,
                // ConPTY keeps its output pipe open after the program ends: ask the child.
                Err(_) => {
                    if let Ok(Some(_)) = self.child.try_wait() {
                        return None;
                    }
                }
            }
        }
    }
    fn ended(&self) -> String {
        "the program ended".into()
    }
}

// ------------------------------------------------------------------------------- the checks

/// Everything received, with a cursor of what was looked at already.
struct Screen {
    seen: Vec<u8>,
    from: usize,
}

impl Screen {
    fn new() -> Self {
        Self {
            seen: Vec::new(),
            from: 0,
        }
    }

    /// Reads until `wanted` appears after what was looked at; the time it took.
    async fn until(&mut self, term: &mut dyn Term, wanted: &[&str]) -> Result<Duration> {
        let started = Instant::now();
        loop {
            let text = String::from_utf8_lossy(&self.seen[self.from..]).into_owned();
            if let Some(at) = wanted
                .iter()
                .filter_map(|w| text.find(w).map(|i| i + w.len()))
                .min()
            {
                self.from += text[..at].len();
                return Ok(started.elapsed());
            }
            match tokio::time::timeout(WAIT, term.read()).await {
                Ok(Some(bytes)) => self.seen.extend(bytes),
                Ok(None) => bail!("the program ended ({}) before {wanted:?}", term.ended()),
                Err(_) => bail!(
                    "no {wanted:?} in {WAIT:?}; the last bytes: {:?}",
                    String::from_utf8_lossy(&self.seen[self.seen.len().saturating_sub(300)..])
                ),
            }
        }
    }

    /// Counts what arrives until `wanted`: for the flood.
    async fn count_until(
        &mut self,
        term: &mut dyn Term,
        wanted: &str,
    ) -> Result<(usize, Duration)> {
        let started = Instant::now();
        let mut total = 0usize;
        let mut tail: Vec<u8> = Vec::new();
        loop {
            match tokio::time::timeout(WAIT * 4, term.read()).await {
                Ok(Some(bytes)) => {
                    total += bytes.len();
                    tail.extend(&bytes);
                    if tail.len() > 4096 {
                        tail.drain(..tail.len() - 4096);
                    }
                    if String::from_utf8_lossy(&tail).contains(wanted) {
                        self.seen.clear();
                        self.from = 0;
                        return Ok((total, started.elapsed()));
                    }
                }
                Ok(None) => bail!("the program ended during the flood"),
                Err(_) => bail!("the flood stopped after {total} bytes"),
            }
        }
    }
}

/// The prompt of a root `sh` in Alpine.
const PROMPT: &[&str] = &["# "];

async fn checks(term: &mut dyn Term, report: &mut Vec<String>) -> Result<()> {
    let mut screen = Screen::new();
    let mut step = |name: &str, outcome: String| report.push(format!("  {name:<22} {outcome}"));

    let took = screen.until(term, PROMPT).await?;
    step("shell", format!("prompt after {took:?}"));
    // What arrives right after the first prompt (ConPTY redraws its screen) settles first.
    tokio::time::sleep(Duration::from_millis(1500)).await;

    term.write(b"stty size\r").await?;
    let took = screen.until(term, &["24 80"]).await?;
    screen.until(term, PROMPT).await?;
    step("size", format!("24 80 ({took:?})"));

    term.resize(120, 40).await?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    term.write(b"stty size\r").await?;
    match screen.until(term, &["40 120"]).await {
        Ok(took) => step("resize", format!("40 120 ({took:?})")),
        Err(error) => step("resize", format!("FAILED: {error}")),
    }
    screen.until(term, PROMPT).await?;

    term.write(b"top\r").await?;
    let took = screen.until(term, &["Mem:"]).await?;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    term.write(b"q").await?;
    screen.until(term, PROMPT).await?;
    step("full-screen top", format!("drawn in {took:?}, q quits"));

    term.write(b"vi /tmp/spike.txt\r").await?;
    let took = screen.until(term, &["~"]).await?;
    // ESC alone, then a pause: right before `:` it would be read as one escape sequence.
    term.write(b"ihello\x1b").await?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    term.write(b":wq\r").await?;
    screen.until(term, PROMPT).await?;
    term.write(b"cat /tmp/spike.txt\r").await?;
    screen.until(term, &["hello\r\n", "hello\n"]).await?;
    screen.until(term, PROMPT).await?;
    step(
        "full-screen vi",
        format!("drawn in {took:?}, a file written"),
    );

    term.write(b"sleep 30\r").await?;
    tokio::time::sleep(Duration::from_millis(500)).await;
    term.write(b"\x03").await?;
    match screen.until(term, PROMPT).await {
        Ok(took) => step("ctrl+c", format!("sleep interrupted, prompt in {took:?}")),
        Err(error) => step("ctrl+c", format!("FAILED: {error}")),
    }

    term.write(
        format!("head -c {FLOOD_BYTES} /dev/zero | tr '\\000' x; echo; echo FLOOD-$((40+2))\r")
            .as_bytes(),
    )
    .await?;
    let (bytes, took) = screen.count_until(term, "FLOOD-42").await?;
    let mb = bytes as f64 / 1e6;
    step(
        "flood",
        format!(
            "{mb:.1} MB in {took:.2?} ({:.1} MB/s)",
            mb / took.as_secs_f64().max(0.001)
        ),
    );
    term.write(b"echo after-$((2+2))\r").await?;
    let took = screen.until(term, &["after-4"]).await?;
    step("after the flood", format!("the shell answers in {took:?}"));
    Ok(())
}

/// Reads until the program ends: what the session sees when its container or pod goes.
async fn until_end(term: &mut dyn Term) -> Result<(Duration, String)> {
    let started = Instant::now();
    loop {
        match tokio::time::timeout(Duration::from_secs(60), term.read()).await {
            Ok(Some(_)) => {}
            Ok(None) => return Ok((started.elapsed(), term.ended())),
            Err(_) => bail!("still open a minute after"),
        }
    }
}

// ------------------------------------------------------------------------------- docker over SSH

/// The spike's servers are throwaway: every host key is accepted.
struct AcceptAll;

#[async_trait]
impl Interaction for AcceptAll {
    async fn confirm_unknown_host(&self, _host: &HostInfo) -> bool {
        true
    }
    async fn ask_secret(&self, _request: &SecretRequest) -> Option<Secret> {
        None
    }
}

fn hop(host: &str, port: u16, keys: &Path) -> HopSpec {
    HopSpec {
        host: host.into(),
        port,
        user: "spike".into(),
        auth: vec![AuthMethod::Key],
        identity_file: Some(keys.join("id_ed25519")),
        certificate: None,
        password: None,
        command: None,
    }
}

async fn connect(keys: &Path, dir: &Path) -> Result<Connection> {
    let route = RouteSpec {
        hops: vec![
            hop("127.0.0.1", 42321, keys),
            hop("bastion2", 22, keys),
            hop("dockerhost", 22, keys),
        ],
        ..Default::default()
    };
    let known = KnownHosts {
        team_files: Vec::new(),
        user_file: None,
        app_file: dir.join("known_hosts"),
    };
    spelaion_transport::connect(&route, &known, Arc::new(AcceptAll), |_| {})
        .await
        .map_err(|e| anyhow!("{e}"))
}

/// Runs a command on its own channel and returns what it printed and its status.
async fn run(connection: &Connection, command: &str) -> Result<(String, Option<u32>)> {
    let mut channel = connection
        .open_session()
        .await
        .map_err(|e| anyhow!("{e}"))?;
    channel.exec(command).await.map_err(|e| anyhow!("{e}"))?;
    let (mut out, mut status) = (Vec::new(), None);
    while let Some(event) = channel.next().await {
        match event {
            ChannelEvent::Data(d) | ChannelEvent::Stderr(d) => out.extend(d),
            ChannelEvent::ExitStatus(s) => status = Some(s),
            ChannelEvent::Eof | ChannelEvent::ExitSignal { .. } => {}
        }
    }
    Ok((String::from_utf8_lossy(&out).into_owned(), status))
}

async fn docker_over_ssh(here: &Path, report: &mut Vec<String>) -> Result<()> {
    report.push("docker exec over SSH, through two hops:".to_owned());
    // ADR-022: a name that is not one is refused before anything is sent.
    for hostile in ["x; touch /tmp/pwned", "-it", "a b", "$(id)"] {
        assert!(docker_exec_command(hostile).is_err(), "{hostile}");
    }
    report.push("  hostile names          refused before the server is asked".into());

    let dir = tempdir(here)?;
    let started = Instant::now();
    let connection = connect(&here.join("keys"), &dir).await?;
    report.push(format!("  connect                {:?}", started.elapsed()));

    let mut channel = connection
        .open_session()
        .await
        .map_err(|e| anyhow!("{e}"))?;
    channel
        .request_pty("xterm-256color", 80, 24)
        .await
        .map_err(|e| anyhow!("{e}"))?;
    channel
        .exec(&docker_exec_command(CONTAINER)?)
        .await
        .map_err(|e| anyhow!("{e}"))?;
    let mut term = SshTerm {
        channel,
        exit: None,
    };
    checks(&mut term, report).await?;

    // The container ends under the session.
    let (out, status) = run(&connection, &format!("docker kill {CONTAINER}")).await?;
    let (took, how) = until_end(&mut term).await?;
    report.push(format!(
        "  container killed       session ended after {took:?}: {how} (kill said {:?}, {status:?})",
        out.trim()
    ));
    let (_, status) = run(&connection, &format!("docker start {CONTAINER}")).await?;
    report.push(format!("  container started again ({status:?})"));
    connection.close().await;
    Ok(())
}

// ------------------------------------------------------------------------------- local programs

fn kubectl() -> PathBuf {
    std::env::var_os("SPIKE_KUBECTL")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("kubectl"))
}

/// The spike's kubeconfig: k3s's, pointed at the port compose publishes. Never the person's.
fn kubeconfig(here: &Path) -> Result<PathBuf> {
    let written = here.join("kube").join("kubeconfig.yaml");
    let text = std::fs::read_to_string(&written)
        .with_context(|| format!("{} (is the k3s service up?)", written.display()))?;
    // 46443 from this machine; 6443 from a container in the cluster's own network (Linux run).
    let port = std::env::var("SPIKE_KUBE_PORT").unwrap_or_else(|_| "46443".into());
    let path = here.join("kube").join("spike.yaml");
    std::fs::write(
        &path,
        text.replace("127.0.0.1:6443", &format!("127.0.0.1:{port}")),
    )?;
    Ok(path)
}

/// `kubectl` with the spike's kubeconfig, from a list of arguments; its output.
fn kubectl_run(config: &Path, args: &[&str]) -> Result<String> {
    let output = std::process::Command::new(kubectl())
        .arg("--kubeconfig")
        .arg(config)
        .args(args)
        .env("KUBECONFIG", config)
        .output()
        .context("kubectl")?;
    if !output.status.success() {
        bail!(
            "kubectl {args:?}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn pod_ready(here: &Path, config: &Path) -> Result<()> {
    kubectl_run(
        config,
        &[
            "apply",
            "-f",
            &here.join("k8s/pod.yaml").display().to_string(),
        ],
    )?;
    kubectl_run(
        config,
        &[
            "wait",
            "--for=condition=Ready",
            "--timeout=120s",
            "-n",
            NAMESPACE,
            &format!("pod/{POD}"),
        ],
    )?;
    Ok(())
}

async fn kubectl_in_pty(here: &Path, report: &mut Vec<String>) -> Result<()> {
    report.push(format!(
        "kubectl exec in a local pseudo-terminal ({}):",
        std::env::consts::OS
    ));
    assert!(pod_name_ok(POD) && !pod_name_ok("Spike_Pod") && !pod_name_ok("-x"));
    let config = kubeconfig(here)?;
    pod_ready(here, &config)?;
    let config_text = config.display().to_string();
    let started = Instant::now();
    let mut term = PtyTerm::spawn(
        &kubectl(),
        &[
            "--kubeconfig",
            &config_text,
            "exec",
            "-it",
            "-n",
            NAMESPACE,
            POD,
            "--",
            "sh",
        ],
        &[("KUBECONFIG", &config)],
    )?;
    report.push(format!("  started                {:?}", started.elapsed()));
    checks(&mut term, report).await?;

    kubectl_run(
        &config,
        &["delete", "pod", "-n", NAMESPACE, POD, "--wait=false"],
    )?;
    let (took, how) = until_end(&mut term).await?;
    report.push(format!(
        "  pod deleted            session ended after {took:?}: {how}"
    ));
    kubectl_run(
        &config,
        &[
            "wait",
            "--for=delete",
            "--timeout=60s",
            "-n",
            NAMESPACE,
            &format!("pod/{POD}"),
        ],
    )?;
    pod_ready(here, &config)?;
    report.push("  pod created again".into());
    Ok(())
}

async fn docker_in_pty(report: &mut Vec<String>) -> Result<()> {
    report.push(format!(
        "docker exec in a local pseudo-terminal ({}):",
        std::env::consts::OS
    ));
    let docker = std::env::var_os("SPIKE_DOCKER")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("docker"));
    if !container_name_ok(CONTAINER) {
        bail!("not a container name");
    }
    let mut term = PtyTerm::spawn(&docker, &["exec", "-it", CONTAINER, "sh"], &[])?;
    checks(&mut term, report).await?;
    let status = std::process::Command::new(&docker)
        .args(["kill", CONTAINER])
        .output()?
        .status;
    let (took, how) = until_end(&mut term).await?;
    report.push(format!(
        "  container killed       session ended after {took:?}: {how} (kill {status})"
    ));
    std::process::Command::new(&docker)
        .args(["start", CONTAINER])
        .output()?;
    report.push("  container started again".into());
    Ok(())
}

fn tempdir(here: &Path) -> Result<PathBuf> {
    let dir = here
        .join("keys")
        .join(format!("run-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[tokio::main]
async fn main() -> Result<()> {
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let which: Vec<String> = std::env::args().skip(1).collect();
    let which: Vec<&str> = if which.is_empty() {
        vec!["docker", "kubectl", "local-docker"]
    } else {
        which.iter().map(String::as_str).collect()
    };
    let mut failed = false;
    for mode in which {
        let mut report = Vec::new();
        let result = match mode {
            "docker" => docker_over_ssh(&here, &mut report).await,
            "kubectl" => kubectl_in_pty(&here, &mut report).await,
            "local-docker" => docker_in_pty(&mut report).await,
            other => Err(anyhow!("`{other}`: docker, kubectl or local-docker")),
        };
        // What was measured is printed even when a later step failed.
        println!("{}", report.join("\n"));
        match result {
            Ok(()) => println!(),
            Err(error) => {
                failed = true;
                println!("  FAILED: {error:#}\n");
            }
        }
    }
    if failed {
        std::process::exit(1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked_before_a_command_is_built() {
        assert_eq!(
            docker_exec_command("spelaionssh-spike-app").unwrap(),
            "docker exec -it spelaionssh-spike-app sh"
        );
        for hostile in ["", "-it", "a b", "a;b", "$(id)", "a'b", "`id`", "a\nb"] {
            assert!(docker_exec_command(hostile).is_err(), "{hostile:?}");
        }
        assert!(pod_name_ok("web-7d9f.abc"));
        for hostile in ["", "Web", "-web", "web-", "a b", "a_b", "a;b"] {
            assert!(!pod_name_ok(hostile), "{hostile:?}");
        }
    }
}
