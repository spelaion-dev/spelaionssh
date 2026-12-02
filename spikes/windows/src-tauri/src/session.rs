//! A session as ADR-004 describes it: an actor that owns the connection and knows nothing
//! about windows. Views attach to it and detach from it; it can have none, one or several.
//!
//! It keeps two things so that a view attaching late can rebuild its screen:
//! - a ring of the most recent output (`ring_max` bytes), replayed to the view as it was;
//! - its own copy of the screen, kept by a terminal emulator without a window (`vt100`),
//!   which can be written out as the escape codes that draw that screen.
//!
//! `Attach` names the way a view is rebuilt (`Strategy`), so the experiment can compare them.

use crate::ssh::{Shell, ShellMsg};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::time::Duration;
use tauri::ipc::{Channel, InvokeResponseBody};
use tokio::sync::{mpsc, oneshot};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Strategy {
    /// The ring of recent output, as it was. What ADR-004 says.
    Replay,
    /// The ring, then the PTY is resized away and back so the program redraws itself.
    ReplayRedraw,
    /// The core's copy of the screen written out as escape codes; no history.
    Snapshot,
    /// The ring (for the history), then the core's copy of the screen on top.
    ReplaySnapshot,
}

impl Strategy {
    pub const ALL: [Strategy; 4] = [
        Strategy::Replay,
        Strategy::ReplayRedraw,
        Strategy::Snapshot,
        Strategy::ReplaySnapshot,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Strategy::Replay => "replay",
            Strategy::ReplayRedraw => "replay-redraw",
            Strategy::Snapshot => "snapshot",
            Strategy::ReplaySnapshot => "replay-snapshot",
        }
    }
}

/// What a view needs to know where its bytes stand in the session's stream.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attached {
    /// Bytes sent before the live stream: the rebuilt screen.
    pub rebuild_bytes: u64,
    /// Offset in the session's stream of the first live byte this view receives.
    pub live_from: u64,
    /// Whether the ring had already dropped output when this view attached.
    pub ring_wrapped: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub total: u64,
    pub ring_bytes: u64,
    pub ring_wrapped: bool,
    pub views: Vec<String>,
    pub alternate_screen: bool,
    pub attaches: u64,
    pub detaches: u64,
    pub owner: Option<String>,
    /// Every input that came from a view. Nobody types into a view during a scenario, so
    /// each one is the terminal answering a query of the program (or of a replay).
    pub view_inputs: Vec<ViewInput>,
}

/// Which views' input reaches the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerPolicy {
    /// Every view's, as it comes: what a naive implementation does.
    All,
    /// Only the owner's (the view attached last), and nothing a view produced while its
    /// rebuilt screen was being drawn.
    Owner,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewInput {
    pub view: String,
    /// The bytes, with control characters escaped.
    pub bytes: String,
    pub during_rebuild: bool,
    pub was_owner: bool,
    pub accepted: bool,
    /// Offset of the session's output when it arrived.
    pub at_output: u64,
}

pub enum Command {
    Attach {
        view: String,
        channel: Channel<InvokeResponseBody>,
        strategy: Strategy,
        reply: oneshot::Sender<Attached>,
    },
    Detach {
        view: String,
        reply: oneshot::Sender<bool>,
    },
    /// Bytes for the program: from a view (`from`), or from the scenario itself (`None`).
    Input {
        from: Option<String>,
        bytes: Vec<u8>,
        during_rebuild: bool,
    },
    /// Every byte of output, also given to the caller (the scenario reads markers from it).
    Tap(mpsc::UnboundedSender<Vec<u8>>),
    Stats(oneshot::Sender<Stats>),
}

pub struct Actor {
    shell: Shell,
    commands: mpsc::UnboundedReceiver<Command>,
    views: HashMap<String, Channel<InvokeResponseBody>>,
    ring: VecDeque<u8>,
    ring_max: usize,
    total: u64,
    screen: vt100::Parser,
    cols: u16,
    rows: u16,
    taps: Vec<mpsc::UnboundedSender<Vec<u8>>>,
    attaches: u64,
    detaches: u64,
    /// When the PTY goes back to its size after a redraw was asked for.
    restore_size_at: Option<tokio::time::Instant>,
    policy: AnswerPolicy,
    /// The view whose input counts: the one attached last.
    owner: Option<String>,
    view_inputs: Vec<ViewInput>,
}

pub fn spawn(
    shell: Shell,
    cols: u16,
    rows: u16,
    ring_max: usize,
    policy: AnswerPolicy,
) -> mpsc::UnboundedSender<Command> {
    let (tx, rx) = mpsc::unbounded_channel();
    let actor = Actor {
        shell,
        commands: rx,
        views: HashMap::new(),
        ring: VecDeque::with_capacity(ring_max),
        ring_max,
        total: 0,
        screen: vt100::Parser::new(rows, cols, 0),
        cols,
        rows,
        taps: Vec::new(),
        attaches: 0,
        detaches: 0,
        restore_size_at: None,
        policy,
        owner: None,
        view_inputs: Vec::new(),
    };
    tauri::async_runtime::spawn(actor.run());
    tx
}

impl Actor {
    async fn run(mut self) {
        loop {
            tokio::select! {
                output = self.shell.output.recv() => match output {
                    Some(bytes) => self.on_output(bytes),
                    None => break,
                },
                command = self.commands.recv() => match command {
                    Some(command) => self.on_command(command),
                    None => break,
                },
                _ = sleep_until_or_never(self.restore_size_at) => {
                    self.restore_size_at = None;
                    let _ = self.shell.control.send(ShellMsg::Size(self.cols, self.rows));
                }
            }
        }
    }

    fn on_output(&mut self, bytes: Vec<u8>) {
        self.total += bytes.len() as u64;
        self.screen.process(&bytes);
        self.ring.extend(bytes.iter().copied());
        let excess = self.ring.len().saturating_sub(self.ring_max);
        if excess > 0 {
            self.ring.drain(..excess);
        }
        self.taps.retain(|tap| tap.send(bytes.clone()).is_ok());
        // A view whose window has gone is forgotten: the session does not notice.
        self.views
            .retain(|_, channel| channel.send(InvokeResponseBody::Raw(bytes.clone())).is_ok());
    }

    fn ring_wrapped(&self) -> bool {
        self.total > self.ring.len() as u64
    }

    fn rebuild(&self, strategy: Strategy) -> Vec<u8> {
        let ring = || self.ring.iter().copied().collect::<Vec<u8>>();
        let snapshot = || {
            let screen = self.screen.screen();
            let mut out = Vec::new();
            if screen.alternate_screen() {
                // vt100 writes out the visible grid only; the switch is ours to add.
                out.extend_from_slice(b"\x1b[?1049h");
            }
            out.extend_from_slice(&screen.state_formatted());
            out
        };
        match strategy {
            Strategy::Replay | Strategy::ReplayRedraw => ring(),
            Strategy::Snapshot => snapshot(),
            Strategy::ReplaySnapshot => {
                let mut out = ring();
                // Whatever state the replay left: attributes reset, then the screen as it is.
                out.extend_from_slice(b"\x1b[0m");
                if !self.screen.screen().alternate_screen() {
                    // Leave the alternate screen if a cut replay left the view in it.
                    out.extend_from_slice(b"\x1b[?1049l");
                }
                out.extend_from_slice(&snapshot());
                out
            }
        }
    }

    fn on_command(&mut self, command: Command) {
        match command {
            Command::Attach {
                view,
                channel,
                strategy,
                reply,
            } => {
                let rebuild = self.rebuild(strategy);
                let rebuild_bytes = rebuild.len() as u64;
                if !rebuild.is_empty() {
                    let _ = channel.send(InvokeResponseBody::Raw(rebuild));
                }
                let attached = Attached {
                    rebuild_bytes,
                    live_from: self.total,
                    ring_wrapped: self.ring_wrapped(),
                };
                self.views.insert(view.clone(), channel);
                self.owner = Some(view);
                self.attaches += 1;
                let _ = reply.send(attached);
                if strategy == Strategy::ReplayRedraw {
                    // A size change makes a full-screen program draw everything again. The
                    // views keep their size; only the program sees one row less for a moment.
                    // The core's copy of the screen keeps the views' size too: it mirrors
                    // what they show, not what the program thinks.
                    let _ = self
                        .shell
                        .control
                        .send(ShellMsg::Size(self.cols, self.rows - 1));
                    self.restore_size_at =
                        Some(tokio::time::Instant::now() + Duration::from_millis(150));
                }
            }
            Command::Detach { view, reply } => {
                let had = self.views.remove(&view).is_some();
                if had {
                    self.detaches += 1;
                }
                if self.owner.as_deref() == Some(view.as_str()) {
                    let mut left: Vec<&String> = self.views.keys().collect();
                    left.sort();
                    self.owner = left.last().map(|v| v.to_string());
                }
                let _ = reply.send(had);
            }
            Command::Input {
                from: None, bytes, ..
            } => {
                let _ = self.shell.control.send(ShellMsg::Data(bytes));
            }
            Command::Input {
                from: Some(view),
                bytes,
                during_rebuild,
            } => {
                let was_owner = self.owner.as_deref() == Some(view.as_str());
                let accepted = match self.policy {
                    AnswerPolicy::All => true,
                    AnswerPolicy::Owner => was_owner && !during_rebuild,
                };
                if self.view_inputs.len() < 500 {
                    self.view_inputs.push(ViewInput {
                        view,
                        bytes: bytes
                            .iter()
                            .flat_map(|b| std::ascii::escape_default(*b))
                            .map(char::from)
                            .collect(),
                        during_rebuild,
                        was_owner,
                        accepted,
                        at_output: self.total,
                    });
                }
                if accepted {
                    let _ = self.shell.control.send(ShellMsg::Data(bytes));
                }
            }
            Command::Tap(tap) => self.taps.push(tap),
            Command::Stats(reply) => {
                let mut views: Vec<String> = self.views.keys().cloned().collect();
                views.sort();
                let _ = reply.send(Stats {
                    total: self.total,
                    ring_bytes: self.ring.len() as u64,
                    ring_wrapped: self.ring_wrapped(),
                    views,
                    alternate_screen: self.screen.screen().alternate_screen(),
                    attaches: self.attaches,
                    detaches: self.detaches,
                    owner: self.owner.clone(),
                    view_inputs: self.view_inputs.clone(),
                });
            }
        }
    }
}

async fn sleep_until_or_never(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}
