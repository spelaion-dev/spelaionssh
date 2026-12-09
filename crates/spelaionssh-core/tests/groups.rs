//! Input groups (ADR-009, WORK-4, PERF-8).
//!
//! Who is in which group, and the question before a production server joins, need no server:
//! those tests open sessions to a port nothing listens on, which fail at once, and run
//! everywhere. What a group repeats runs against `testing/docker`'s target (its README has
//! the servers and the variables): without them those tests say they were skipped, and
//! skipped is not tested.
//!
//! Views are in memory: each records what it got and when the core handed it over, and
//! acknowledges it at once, so no view holds a session back.

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use spelaionssh_config::ConnectionId;
use spelaionssh_core::containers::ContainerSession;
use spelaionssh_core::kube::{OpenAllError, PodTarget};
use spelaionssh_core::{
    AnotherConnection, Config, ConnectionKey, Core, CoreEvent, GroupError, HostInfo, InputGroup,
    InputOrigin, Interaction, Joining, KnownHosts, NonInteractive, OutputBatch, Secret,
    SecretRequest, SessionId, SessionState, Subscription, TerminalSize, ViewGone, ViewId, ViewSink,
};
use spelaionssh_testing as env;
use tokio::sync::Notify;

/// How long anything a server does may take here.
const LIMIT: Duration = Duration::from_secs(30);

const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

/// PERF-8: every member of a group of 50 receives the input within 10 ms of the first.
const PERF_8: Duration = Duration::from_millis(10);

/// Where the release workflow wants PERF-8's figure (SSH-182): a JSON file for
/// `apps/desktop/scripts/budgets.mjs`, which then holds the budget, with the misses the owner
/// already knows about, instead of this test.
const PERF_8_OUT: &str = "SPELAION_PERF8_OUT";

/// PERF-8's figure as the release's table of budgets reads it: the spread, in milliseconds,
/// between the first and the last of `members` sessions given each of the lines.
fn perf_8_figure(members: usize, spreads: &[Duration]) -> String {
    let system = match std::env::consts::OS {
        "linux" => "Linux",
        "windows" => "Windows",
        "macos" => "macOS",
        other => other,
    };
    let millis: Vec<String> = spreads
        .iter()
        .map(|spread| format!("{:.3}", spread.as_secs_f64() * 1000.0))
        .collect();
    format!(
        "{{\"perf8\":{{\"system\":\"{system}\",\"members\":{members},\"spreadsMs\":[{}]}}}}\n",
        millis.join(",")
    )
}

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("folder created");
    std::fs::write(path, text).expect("file written");
}

/// A core over a personal folder of its own: `nowhere` and `prod-nowhere` (a production
/// server, which asks first) on a port nothing listens on, and, with testing/docker, `target`.
struct Fixture {
    core: Core,
    _dir: tempfile::TempDir,
}

fn fixture(target: Option<(&str, &Path)>) -> Fixture {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path();
    write(
        root,
        "servers/nowhere.toml",
        "schema_version = 1\nhost = \"127.0.0.1\"\nport = 1\nuser = \"u\"\n",
    );
    write(
        root,
        "servers/prod-nowhere.toml",
        "schema_version = 1\nhost = \"127.0.0.1\"\nport = 1\nuser = \"u\"\nenv = \"prod\"\n",
    );
    let known_hosts = root.join("known_hosts");
    let mut lines = String::new();
    if let Some((address, keys)) = target {
        let (host, port) = address.rsplit_once(':').expect("host:port");
        write(
            root,
            "servers/target.toml",
            &format!(
                "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"key\"]\nidentity_file = '{}'\n",
                env::SSH_USER,
                keys.join("id_ed25519").display()
            ),
        );
        let public = keys
            .join("hostkeys")
            .join("target")
            .join("ssh_host_ed25519_key.pub");
        let text = std::fs::read_to_string(&public).expect("the target's host key");
        let mut fields = text.split_whitespace();
        let (kind, value) = (
            fields.next().expect("a type"),
            fields.next().expect("a key"),
        );
        lines.push_str(&format!("[{host}]:{port} {kind} {value}\n"));
    }
    std::fs::write(&known_hosts, lines).expect("known_hosts written");
    let core = Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: known_hosts,
        },
    );
    Fixture { core, _dir: dir }
}

/// A fixture with testing/docker's target, or `None` (the test is skipped).
fn target_fixture() -> Option<Fixture> {
    let address = env::address(env::SSH_TARGET)?;
    let keys = env::keys()?;
    Some(fixture(Some((&address, &keys))))
}

/// Says yes to a second connection to the target, whose `MaxSessions` is 10.
struct Yes;

#[async_trait]
impl Interaction for Yes {
    async fn confirm_unknown_host(&self, _host: &HostInfo) -> bool {
        false
    }

    async fn ask_secret(&self, _request: &SecretRequest) -> Option<Secret> {
        None
    }

    async fn confirm_another_connection(&self, _request: &AnotherConnection) -> bool {
        true
    }
}

/// What a view in memory got: its bytes, when each batch was handed over (with the length
/// of `bytes` after it), and the session's last state.
#[derive(Default)]
struct Got {
    bytes: Vec<u8>,
    arrivals: Vec<(Instant, usize)>,
    state: Option<SessionState>,
}

struct Sink {
    core: Core,
    view: OnceLock<ViewId>,
    got: Mutex<Got>,
    changed: Notify,
}

impl ViewSink for Sink {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        let at = Instant::now();
        {
            let mut got = self.got.lock().unwrap();
            got.bytes.extend_from_slice(&batch.bytes);
            let end = got.bytes.len();
            got.arrivals.push((at, end));
        }
        if let Some(view) = self.view.get() {
            self.core.acknowledge(*view, batch.end());
        }
        self.changed.notify_one();
        Ok(())
    }

    fn screen(&self, _drawing: Vec<u8>) -> Result<(), ViewGone> {
        Ok(())
    }

    fn state(&self, state: &SessionState) -> Result<(), ViewGone> {
        self.got.lock().unwrap().state = Some(state.clone());
        self.changed.notify_one();
        Ok(())
    }
}

/// A view attached to a session.
#[derive(Clone)]
struct View {
    core: Core,
    id: ViewId,
    session: SessionId,
    sink: Arc<Sink>,
}

impl View {
    fn attach(core: &Core, session: SessionId) -> View {
        let sink = Arc::new(Sink {
            core: core.clone(),
            view: OnceLock::new(),
            got: Mutex::new(Got::default()),
            changed: Notify::new(),
        });
        let id = core.attach(session, sink.clone()).expect("the session");
        let _ = sink.view.set(id);
        View {
            core: core.clone(),
            id,
            session,
            sink,
        }
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.sink.got.lock().unwrap().bytes).into_owned()
    }

    async fn until(&self, what: &str, done: impl Fn(&Got) -> bool) {
        let waited = tokio::time::timeout(LIMIT, async {
            loop {
                let notified = self.sink.changed.notified();
                if done(&self.sink.got.lock().unwrap()) {
                    return;
                }
                notified.await;
            }
        })
        .await;
        if waited.is_err() {
            let state = self.sink.got.lock().unwrap().state.clone();
            panic!(
                "session {:?}: timed out waiting for {what}; state {state:?}; output {:?}",
                self.session,
                tail(&self.text()),
            );
        }
    }

    async fn until_text(&self, needle: &str) {
        self.until(needle, |got| contains(&got.bytes, needle)).await;
    }

    async fn until_state(&self, what: &str, matches: impl Fn(&SessionState) -> bool) {
        self.until(what, |got| got.state.as_ref().is_some_and(&matches))
            .await;
    }

    async fn until_connected(&self) {
        self.until_state("connected", |state| *state == SessionState::Connected)
            .await;
    }

    /// When the core handed over the byte that ends the first `needle` after `from`.
    fn arrival_of(&self, needle: &str, from: usize) -> Option<Instant> {
        let got = self.sink.got.lock().unwrap();
        let at = find(&got.bytes[from.min(got.bytes.len())..], needle)? + from + needle.len();
        got.arrivals
            .iter()
            .find(|(_, end)| *end >= at)
            .map(|(when, _)| *when)
    }

    fn len(&self) -> usize {
        self.sink.got.lock().unwrap().bytes.len()
    }

    /// Typed in this view.
    fn type_text(&self, text: &str) {
        self.core.write(
            self.session,
            text.as_bytes().to_vec(),
            InputOrigin::View(self.id),
        );
    }
}

fn contains(bytes: &[u8], needle: &str) -> bool {
    find(bytes, needle).is_some()
}

fn find(bytes: &[u8], needle: &str) -> Option<usize> {
    bytes
        .windows(needle.len())
        .position(|window| window == needle.as_bytes())
}

fn tail(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars[chars.len().saturating_sub(400)..].iter().collect()
}

fn command_bar(core: &Core, session: SessionId, line: &str) {
    core.write(
        session,
        format!("{line}\n").into_bytes(),
        InputOrigin::CommandBar,
    );
}

/// The next `GroupChanged` that `done` accepts; the events before it are dropped.
async fn group_event(
    events: &mut Subscription<CoreEvent>,
    what: &str,
    done: impl Fn(&InputGroup) -> bool,
) -> InputGroup {
    let waited = tokio::time::timeout(LIMIT, async {
        loop {
            if let CoreEvent::GroupChanged {
                group,
                members,
                not_connected,
            } = events.recv().await.expect("the core is there")
            {
                let group = InputGroup {
                    group,
                    members,
                    not_connected,
                };
                if done(&group) {
                    return group;
                }
            }
        }
    })
    .await;
    waited.unwrap_or_else(|_| panic!("timed out waiting for {what}"))
}

/// Every group event announced already, as they came.
fn group_events_now(events: &mut Subscription<CoreEvent>) -> Vec<InputGroup> {
    let mut seen = Vec::new();
    while let Some(event) = events.try_recv() {
        if let CoreEvent::GroupChanged {
            group,
            members,
            not_connected,
        } = event
        {
            seen.push(InputGroup {
                group,
                members,
                not_connected,
            });
        }
    }
    seen
}

async fn open_failed(core: &Core, id: &str) -> SessionId {
    let session = core
        .open(&key(id), SIZE, Arc::new(NonInteractive))
        .await
        .expect("it resolves");
    View::attach(core, session)
        .until_state("failed", |state| {
            matches!(state, SessionState::Failed { .. })
        })
        .await;
    session
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_is_in_one_group_at_most_and_every_change_is_announced() {
    let fixture = fixture(None);
    let core = &fixture.core;
    let a = open_failed(core, "nowhere").await;
    let b = open_failed(core, "nowhere").await;
    let c = open_failed(core, "nowhere").await;
    let mut events = core.subscribe();

    let first = core.join(None, a, Joining::NotAsked).expect("a new group");
    core.join(Some(first), b, Joining::NotAsked)
        .expect("joined");
    core.join(Some(first), c, Joining::NotAsked)
        .expect("joined");
    assert_eq!(
        core.join(Some(first), c, Joining::NotAsked),
        Ok(first),
        "joining the group it is in changes nothing"
    );
    let announced = group_events_now(&mut events);
    assert_eq!(
        announced
            .iter()
            .map(|group| group.members.clone())
            .collect::<Vec<_>>(),
        [vec![a], vec![a, b], vec![a, b, c]],
        "one event per change, the members in the order they joined"
    );
    assert_eq!(
        announced[2].not_connected,
        [a, b, c],
        "failed sessions are not connected, and the group says so"
    );

    // Into a group of its own: it leaves the first, which says so.
    let second = core.join(None, b, Joining::NotAsked).expect("a new group");
    assert_ne!(first, second);
    let announced = group_events_now(&mut events);
    assert_eq!(
        announced
            .iter()
            .map(|group| (group.group, group.members.clone()))
            .collect::<Vec<_>>(),
        [(first, vec![a, c]), (second, vec![b])]
    );
    assert_eq!(
        core.groups()
            .into_iter()
            .map(|group| (group.group, group.members))
            .collect::<Vec<_>>(),
        [(first, vec![a, c]), (second, vec![b])],
        "the list agrees with the events"
    );

    // Leaving is one action; a closed session leaves too; a group with no member is gone.
    core.leave(a);
    assert_eq!(
        group_events_now(&mut events)
            .into_iter()
            .map(|group| group.members)
            .collect::<Vec<_>>(),
        [vec![c]]
    );
    core.leave(a);
    assert!(
        group_events_now(&mut events).is_empty(),
        "leaving when in no group changes nothing"
    );
    core.close(c);
    let gone = group_event(&mut events, "the first group gone", |group| {
        group.group == first
    })
    .await;
    assert!(gone.members.is_empty(), "{gone:?}");
    assert_eq!(
        core.groups()
            .into_iter()
            .map(|group| group.group)
            .collect::<Vec<_>>(),
        [second]
    );
    assert_eq!(
        core.join(Some(first), a, Joining::NotAsked),
        Err(GroupError::NoGroup(first.0)),
        "a group that is gone is never made again"
    );
    assert_eq!(
        core.join(None, SessionId(9999), Joining::NotAsked),
        Err(GroupError::NoSession(9999))
    );
    let third = core.join(None, a, Joining::NotAsked).expect("a new group");
    assert!(third > second, "group ids are never used again");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_production_session_joins_only_once_the_person_agreed() {
    let fixture = fixture(None);
    let core = &fixture.core;
    let plain = open_failed(core, "nowhere").await;
    let guarded = open_failed(core, "prod-nowhere").await;
    let group = core.join(None, plain, Joining::NotAsked).expect("joined");
    let mut events = core.subscribe();

    for target in [Some(group), None] {
        assert_eq!(
            core.join(target, guarded, Joining::NotAsked),
            Err(GroupError::MustAsk {
                name: "prod-nowhere".into()
            }),
            "into {target:?}"
        );
    }
    assert!(
        group_events_now(&mut events).is_empty(),
        "a refused join changes nothing"
    );
    assert_eq!(core.groups()[0].members, [plain]);

    assert_eq!(
        core.join(Some(group), guarded, Joining::PersonAgreed),
        Ok(group)
    );
    assert_eq!(core.groups()[0].members, [plain, guarded]);
    // In it already: nothing to ask.
    assert_eq!(
        core.join(Some(group), guarded, Joining::NotAsked),
        Ok(group)
    );
}

/// `n` sessions of the target, each with a view, connected.
async fn connected(core: &Core, n: usize) -> Vec<View> {
    let mut views = Vec::new();
    for _ in 0..n {
        let session = core
            .open(&key("target"), SIZE, Arc::new(Yes))
            .await
            .expect("the target resolves");
        views.push(View::attach(core, session));
    }
    for view in &views {
        view.until_connected().await;
    }
    views
}

/// Each view's shell becomes `cat` with no echo, so its output is exactly the lines its
/// session received. Sent from the command bar, which no group repeats.
async fn quiet_cat(core: &Core, views: &[View]) {
    for view in views {
        command_bar(core, view.session, "stty -echo; echo RE''ADY; exec cat");
    }
    for view in views {
        view.until_text("READY\r\n").await;
    }
}

/// The lines a quiet `cat` printed since its `READY`.
fn lines_after_ready(view: &View) -> Vec<String> {
    let text = view.text();
    let (_, after) = text.split_once("READY\r\n").expect("it was ready");
    after
        .split("\r\n")
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn fifty_members_get_what_three_of_them_type_at_once_in_one_order_within_perf_8() {
    let Some(fixture) = target_fixture() else {
        return;
    };
    let core = &fixture.core;
    let views = connected(core, 50).await;
    quiet_cat(core, &views).await;

    let mut events = core.subscribe();
    let group = core
        .join(None, views[0].session, Joining::NotAsked)
        .expect("a group");
    for view in &views[1..] {
        core.join(Some(group), view.session, Joining::NotAsked)
            .expect("joined");
    }
    let all = group_event(&mut events, "fifty members", |group| {
        group.members.len() == 50
    })
    .await;
    assert!(all.not_connected.is_empty(), "{all:?}");

    // Three people type at once, in three members, each in a thread of its own.
    const LINES: usize = 40;
    let typists = [0, 17, 41];
    let start = Arc::new(std::sync::Barrier::new(typists.len()));
    let threads: Vec<_> = typists
        .iter()
        .map(|&member| {
            let view = views[member].clone();
            let start = start.clone();
            std::thread::spawn(move || {
                start.wait();
                for line in 0..LINES {
                    view.type_text(&format!("m{member}-{line}\n"));
                    if line % 8 == 0 {
                        std::thread::yield_now();
                    }
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().expect("typed");
    }
    let last: Vec<String> = typists
        .iter()
        .map(|member| format!("m{member}-{}\r\n", LINES - 1))
        .collect();
    for view in &views {
        for needle in &last {
            view.until_text(needle).await;
        }
    }
    let order = lines_after_ready(&views[0]);
    assert_eq!(order.len(), typists.len() * LINES, "{order:?}");
    for member in typists {
        let own: Vec<&String> = order
            .iter()
            .filter(|line| line.starts_with(&format!("m{member}-")))
            .collect();
        let expected: Vec<String> = (0..LINES).map(|line| format!("m{member}-{line}")).collect();
        assert_eq!(
            own,
            expected.iter().collect::<Vec<_>>(),
            "each typist's lines in the order typed"
        );
    }
    let interleaved = order
        .windows(2)
        .filter(|pair| pair[0][..3] != pair[1][..3])
        .count();
    println!("{interleaved} changes of typist in the group's order");
    for (index, view) in views.iter().enumerate() {
        assert_eq!(
            lines_after_ready(view),
            order,
            "member {index} got the group's lines in another order"
        );
    }

    // PERF-8: one line from one member, twenty times; when the core handed each member's
    // echo of it to its view, against the first.
    let mut spreads = Vec::new();
    for round in 0..20 {
        let from: Vec<usize> = views.iter().map(View::len).collect();
        let needle = format!("p{round}\r\n");
        views[round % 50].type_text(&format!("p{round}\n"));
        for view in &views {
            view.until_text(&needle).await;
        }
        let arrivals: Vec<Instant> = views
            .iter()
            .zip(&from)
            .map(|(view, from)| view.arrival_of(&needle, *from).expect("it arrived"))
            .collect();
        let first = *arrivals.iter().min().expect("fifty");
        let last = *arrivals.iter().max().expect("fifty");
        spreads.push(last - first);
    }
    spreads.sort();
    println!(
        "PERF-8, 50 members, 20 lines: last member {:?} after the first in the median, {:?} at worst",
        spreads[spreads.len() / 2],
        spreads[spreads.len() - 1]
    );
    for view in &views {
        assert!(
            !lines_after_ready(view).is_empty(),
            "every member got the lines"
        );
    }
    if let Some(out) = std::env::var_os(PERF_8_OUT) {
        std::fs::write(&out, perf_8_figure(views.len(), &spreads))
            .expect("PERF-8's figure written");
        for view in &views {
            core.close(view.session);
        }
        return;
    }
    assert!(
        spreads[spreads.len() / 2] <= PERF_8,
        "the last member received the input {:?} after the first in the median (PERF-8: {PERF_8:?}); all: {spreads:?}",
        spreads[spreads.len() / 2]
    );
    for view in &views {
        core.close(view.session);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_that_is_not_connected_is_skipped_and_never_gets_it_later() {
    let Some(fixture) = target_fixture() else {
        return;
    };
    let core = &fixture.core;
    let views = connected(core, 2).await;
    let (typing, lost) = (&views[0], &views[1]);
    let mut events = core.subscribe();
    let group = core
        .join(None, typing.session, Joining::NotAsked)
        .expect("a group");
    core.join(Some(group), lost.session, Joining::NotAsked)
        .expect("joined");

    // The second member's shell ends (its connection stays, shared with the first); the group
    // says it skips it.
    command_bar(core, lost.session, "exit");
    lost.until_state("disconnected", |state| {
        matches!(state, SessionState::Disconnected { .. })
    })
    .await;
    let skipping = group_event(&mut events, "a member not connected", |group| {
        group.not_connected == [lost.session]
    })
    .await;
    assert_eq!(skipping.members, [typing.session, lost.session]);

    typing.type_text("echo SKIP$((40+2))\n");
    typing.until_text("SKIP42").await;

    // Connected again, it is in the group still, and gets only what is typed from now on.
    core.reconnect(lost.session, Arc::new(Yes))
        .expect("it resolves");
    lost.until_connected().await;
    group_event(&mut events, "every member connected", |group| {
        group.not_connected.is_empty()
    })
    .await;
    typing.type_text("echo AFTER$((2+2))\n");
    typing.until_text("AFTER4").await;
    lost.until_text("AFTER4").await;
    assert!(
        !lost.text().contains("SKIP"),
        "what was typed while it was not connected reached it later: {}",
        tail(&lost.text())
    );
    for view in &views {
        core.close(view.session);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_s_input_the_command_bar_s_and_a_silent_view_s_never_reach_the_group() {
    let Some(fixture) = target_fixture() else {
        return;
    };
    let core = &fixture.core;
    let views = connected(core, 3).await;
    let group = core
        .join(None, views[0].session, Joining::NotAsked)
        .expect("a group");
    for view in &views[1..] {
        core.join(Some(group), view.session, Joining::NotAsked)
            .expect("joined");
    }
    // A second view of the third member, which is not the one the person is in: its input
    // is its terminal's, meant for nobody (ADR-020), and reaches no member.
    let silent = View::attach(core, views[2].session);
    silent.until_connected().await;
    core.focus(views[2].id);

    core.write(
        views[0].session,
        b"echo AGENT$((40+2))\n".to_vec(),
        InputOrigin::Agent,
    );
    command_bar(core, views[1].session, "echo BAR$((3+4))");
    silent.type_text("echo SILENT$((5+5))\n");
    views[0].until_text("AGENT42").await;
    views[1].until_text("BAR7").await;

    // A line typed in a member reaches every member after anything sent before it: once it
    // has, whatever had been repeated would be there.
    views[1].type_text("echo FENCE$((1+1))\n");
    for view in &views {
        view.until_text("FENCE2").await;
    }
    for (index, view) in views.iter().enumerate() {
        let text = view.text();
        assert_eq!(
            text.contains("AGENT42"),
            index == 0,
            "an agent's input reaches only its session: member {index}"
        );
        assert_eq!(
            text.contains("BAR7"),
            index == 1,
            "the command bar's reaches only its session: member {index}"
        );
        assert!(
            !text.contains("SILENT"),
            "a view that does not speak reaches nobody: member {index}"
        );
    }
    for view in &views {
        core.close(view.session);
    }
}

/// How often `needle` is in `text`.
fn count(text: &str, needle: &str) -> usize {
    text.matches(needle).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn each_member_gets_its_own_terminal_s_answer_and_the_group_only_what_is_typed() {
    let Some(fixture) = target_fixture() else {
        return;
    };
    let core = &fixture.core;
    let views = connected(core, 3).await;
    let group = core
        .join(None, views[0].session, Joining::NotAsked)
        .expect("a group");
    for view in &views[1..] {
        core.join(Some(group), view.session, Joining::NotAsked)
            .expect("joined");
    }

    // The target's shell is BusyBox's `ash`, which asks where the cursor is at every prompt:
    // each view answers its prompt's question first, as xterm.js does, and the shell takes the
    // keys that follow only a moment later (SSH-184).
    for (index, view) in views.iter().enumerate() {
        view.until_text("$ \x1b[6n").await;
        view.type_text(&format!("\x1b[{};20R", index + 1));
    }
    tokio::time::sleep(Duration::from_millis(300)).await;

    // Each member's program asks again, then writes back each byte it reads, as it reads it (no echo, no
    // line editing).
    for view in &views {
        command_bar(
            core,
            view.session,
            "stty -echo -icanon; printf 'G''O\\33[6n'; exec dd bs=1 2>/dev/null",
        );
    }
    for view in &views {
        view.until_text("GO\x1b[6n").await;
    }
    // Each view's terminal answers, as xterm.js does, through its own input.
    for (index, view) in views.iter().enumerate() {
        view.type_text(&format!("\x1b[{};9R", index + 1));
    }
    // Then a person types in the first member, and a key that has an answer's form while no
    // query waits (Shift+F3) in the second.
    views[0].type_text("typed-1");
    views[1].type_text("\x1b[1;2R");
    for view in &views {
        view.until_text("typed-1").await;
        view.until_text("\x1b[1;2R").await;
    }
    for (index, view) in views.iter().enumerate() {
        let text = view.text();
        let (_, shown) = text.split_once("GO\x1b[6n").expect("asked");
        assert_eq!(
            count(shown, &format!("\x1b[{};9R", index + 1)),
            1,
            "member {index} got its own answer once: {shown:?}"
        );
        for (other, _) in views
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
        {
            assert_eq!(
                count(shown, &format!("\x1b[{};9R", other + 1)),
                0,
                "member {index} got member {other}'s answer: {shown:?}"
            );
        }
        assert_eq!(count(shown, "typed-1"), 1, "member {index}: {shown:?}");
        assert_eq!(
            count(shown, "\x1b[1;2R"),
            1,
            "a key no query waits for is typed, and repeated: member {index}: {shown:?}"
        );
    }
    for view in &views {
        core.close(view.session);
    }
}

fn pods(names: &[&str]) -> Vec<PodTarget> {
    names
        .iter()
        .map(|name| PodTarget {
            context: "test".into(),
            namespace: "spelaion-panes".into(),
            pod: (*name).into(),
            container: None,
            session: ContainerSession::Shell,
        })
        .collect()
}

/// SSH-100: a workload's pods open together in one group, and a production host, a hostile
/// name or no pod at all opens nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_workloads_pods_open_in_one_group_or_not_at_all() {
    let fixture = fixture(None);
    let core = &fixture.core;
    let open = |id: &str, targets, joining| {
        core.open_pods_grouped(&key(id), targets, SIZE, joining, Arc::new(NonInteractive))
    };

    assert_eq!(
        open("prod-nowhere", pods(&["a", "b"]), Joining::NotAsked),
        Err(OpenAllError::Group(GroupError::MustAsk {
            name: "prod-nowhere".into()
        })),
        "a production host asks first"
    );
    assert_eq!(
        open("nowhere", Vec::new(), Joining::NotAsked),
        Err(OpenAllError::NoPods)
    );
    assert!(
        matches!(
            open(
                "nowhere",
                pods(&["a", "b; touch /tmp/pwned"]),
                Joining::NotAsked
            ),
            Err(OpenAllError::Kube(_))
        ),
        "a hostile name is refused before anything opens"
    );
    assert!(core.sessions().is_empty(), "nothing was opened");
    assert!(core.groups().is_empty());

    let (group, sessions) =
        open("nowhere", pods(&["a", "b", "c"]), Joining::NotAsked).expect("opened");
    assert_eq!(sessions.len(), 3);
    let groups = core.groups();
    assert_eq!(groups.len(), 1);
    assert_eq!((groups[0].group, &groups[0].members), (group, &sessions));
    let (agreed, others) =
        open("prod-nowhere", pods(&["a", "b"]), Joining::PersonAgreed).expect("opened");
    assert_ne!(agreed, group, "each workload gets a group of its own");
    assert_eq!(others.len(), 2);
}
