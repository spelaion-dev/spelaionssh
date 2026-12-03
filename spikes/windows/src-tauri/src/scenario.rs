//! What the experiment does, driven from here so that windows, session and clock are in one
//! place.
//!
//! - `launch`: the first window until it is usable, its memory with no session, then four
//!   more windows one at a time (how long each takes and what each adds), then closing them.
//! - `move`: one SSH connection. A first window watches it the whole time (the reference); the
//!   session moves between two other windows in each of the four ways of rebuilding a screen
//!   (`Strategy`), with a shell, vim, htop just started and htop once the ring of recent
//!   output has wrapped. After every move the moved view is compared with the reference, cell
//!   by cell. At the end the first window detaches and closes, and the session goes on.

use crate::session::{Command, Stats, Strategy};
use crate::{build_window, ssh, Shared, COLS, ROWS};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, EventTarget, Manager};
use tokio::sync::{mpsc, oneshot};

const MB: f64 = 1024.0 * 1024.0;

pub struct Ctx {
    pub app: AppHandle,
    pub shared: Arc<Shared>,
    transcript: Arc<Mutex<String>>,
    last_output: Arc<Mutex<Instant>>,
}

fn round(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn ms(since: Instant) -> f64 {
    round(since.elapsed().as_secs_f64() * 1000.0)
}

impl Ctx {
    pub fn new(app: AppHandle, shared: Arc<Shared>) -> Self {
        Self {
            app,
            shared,
            transcript: Arc::new(Mutex::new(String::new())),
            last_output: Arc::new(Mutex::new(Instant::now())),
        }
    }

    pub async fn run(&self) -> Value {
        let scenario = self
            .shared
            .args
            .get("scenario")
            .cloned()
            .unwrap_or_default();
        let result = match scenario.as_str() {
            "launch" => self.launch().await,
            "move" => self.moves().await,
            _ => self.by_hand().await,
        };
        let mut report = match result {
            Ok(value) => value,
            Err(error) => json!({ "error": error }),
        };
        report["scenario"] = json!(scenario);
        report["host"] = host_info();
        report["args"] = json!(self.shared.args);
        report["connects"] = json!(ssh::CONNECTS.load(Ordering::SeqCst));
        report
    }

    // -----------------------------------------------------------------------------------
    // Windows and pages

    /// Waits until the window's page says it is usable; returns when, since `main` began.
    async fn wait_ready(&self, label: &str) -> Result<(f64, Value), String> {
        let answer = {
            let mut book = self.shared.ready.lock().unwrap();
            if let Some(done) = book.early.remove(label) {
                return Ok(done);
            }
            let (tx, rx) = oneshot::channel();
            book.waiters.insert(label.to_string(), tx);
            rx
        };
        tokio::time::timeout(Duration::from_secs(60), answer)
            .await
            .map_err(|_| format!("window {label} was not usable after 60 s"))?
            .map_err(|_| format!("window {label} went away"))
    }

    pub async fn open_window(&self, label: &str) -> Result<Value, String> {
        let index = self.shared.windows_made.fetch_add(1, Ordering::SeqCst) + 1;
        let asked = Instant::now();
        let app = self.app.clone();
        let name = label.to_string();
        tauri::async_runtime::spawn_blocking(move || build_window(&app, &name, index))
            .await
            .map_err(|e| e.to_string())??;
        let built_ms = ms(asked);
        let (_, info) = self.wait_ready(label).await?;
        Ok(json!({ "label": label, "builtMs": built_ms, "usableMs": ms(asked), "page": info }))
    }

    async fn close_window(&self, label: &str) {
        if let Some(window) = self.app.get_webview_window(label) {
            let _ = window.destroy();
        }
    }

    /// Asks a window's page for something and waits for its answer.
    pub async fn page(&self, label: &str, message: Value) -> Result<Value, String> {
        let id = self.shared.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.shared.replies.lock().unwrap().insert(id, tx);
        self.app
            .emit_to(
                EventTarget::webview_window(label),
                "op",
                json!({ "id": id, "message": message }),
            )
            .map_err(|e| e.to_string())?;
        let value = tokio::time::timeout(Duration::from_secs(30), rx)
            .await
            .map_err(|_| format!("window {label} did not answer {message}"))?
            .map_err(|_| format!("window {label} went away"))?;
        match value.get("error") {
            Some(error) => Err(format!("window {label}: {error}")),
            None => Ok(value),
        }
    }

    // -----------------------------------------------------------------------------------
    // The session

    fn session(&self) -> Result<mpsc::UnboundedSender<Command>, String> {
        self.shared
            .session()
            .ok_or_else(|| "there is no session".to_string())
    }

    pub async fn detach(&self, label: &str) -> bool {
        let Ok(session) = self.session() else {
            return false;
        };
        let (reply, answer) = oneshot::channel();
        if session
            .send(Command::Detach {
                view: label.to_string(),
                reply,
            })
            .is_err()
        {
            return false;
        }
        answer.await.unwrap_or(false)
    }

    async fn stats(&self) -> Result<Stats, String> {
        let (reply, answer) = oneshot::channel();
        self.session()?
            .send(Command::Stats(reply))
            .map_err(|_| "the session has ended")?;
        answer.await.map_err(|_| "the session has ended".into())
    }

    fn type_text(&self, text: &str) -> Result<(), String> {
        self.session()?
            .send(Command::Input {
                from: None,
                bytes: text.as_bytes().to_vec(),
                during_rebuild: false,
            })
            .map_err(|_| "the session has ended".into())
    }

    async fn connect(&self) -> Result<Value, String> {
        let host = self.shared.arg("ssh-host", "127.0.0.1".to_string());
        let port: u16 = self.shared.arg("ssh-port", 2223);
        let user = self.shared.arg("ssh-user", "spike".to_string());
        let password = self.shared.arg("ssh-password", "spike".to_string());
        let key_file = self.shared.args.get("ssh-key").cloned();
        let ring: usize = self.shared.arg("ring-bytes", 1024 * 1024);
        let started = Instant::now();
        let shell = ssh::open_shell(
            &host,
            port,
            &user,
            &password,
            key_file.as_deref(),
            COLS,
            ROWS,
        )
        .await?;
        let local_addr = shell.local_addr.clone();
        let policy = match self
            .shared
            .arg("view-answers", "owner".to_string())
            .as_str()
        {
            "all" => crate::session::AnswerPolicy::All,
            _ => crate::session::AnswerPolicy::Owner,
        };
        let session = crate::session::spawn(shell, COLS, ROWS, ring, policy);
        let (tap, mut taps) = mpsc::unbounded_channel();
        let _ = session.send(Command::Tap(tap));
        *self.shared.session.lock().unwrap() = Some(session);
        let transcript = self.transcript.clone();
        let last_output = self.last_output.clone();
        tauri::async_runtime::spawn(async move {
            while let Some(bytes) = taps.recv().await {
                *last_output.lock().unwrap() = Instant::now();
                let mut text = transcript.lock().unwrap();
                text.push_str(&String::from_utf8_lossy(&bytes));
                if text.len() > 512 * 1024 {
                    let cut = text.len() - 256 * 1024;
                    let cut = (cut..text.len())
                        .find(|i| text.is_char_boundary(*i))
                        .unwrap_or(0);
                    text.drain(..cut);
                }
            }
        });
        Ok(json!({
            "connectMs": ms(started),
            "localAddr": local_addr,
            "ringBytes": ring,
            "viewAnswers": format!("{policy:?}"),
        }))
    }

    /// Waits until the session has been quiet for `quiet`, at most `max`.
    async fn wait_idle(&self, quiet: Duration, max: Duration) {
        let until = Instant::now() + max;
        tokio::time::sleep(Duration::from_millis(50)).await;
        while Instant::now() < until {
            let since = self.last_output.lock().unwrap().elapsed();
            if since >= quiet {
                return;
            }
            tokio::time::sleep(quiet - since).await;
        }
    }

    /// Waits for a line of output that starts with `marker`; returns the rest of it.
    async fn wait_line(&self, marker: &str, max: Duration) -> Result<String, String> {
        let until = Instant::now() + max;
        while Instant::now() < until {
            {
                let text = self.transcript.lock().unwrap();
                if let Some(at) = text.rfind(marker) {
                    let rest = &text[at + marker.len()..];
                    if let Some(end) = rest.find(['\r', '\n']) {
                        return Ok(rest[..end].trim().to_string());
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(format!("no line starting with {marker:?} after {max:?}"))
    }

    /// What the server says about this session: the shell's process, the connection as the
    /// server sees it, and how many SSH sessions of this user it has.
    async fn proof(&self, when: &str) -> Result<Value, String> {
        // The quotes split the marker in what is typed, so only the output matches it.
        self.type_text(&format!(
            "printf 'PRO''OF-{when} pid=%s conn=%s sessions=%s\\n' \"$$\" \"$SSH_CONNECTION\" \"$(ps -o args | grep -cE '^sshd(-session)?: [a-z]+@')\"\r"
        ))?;
        let line = self
            .wait_line(&format!("PROOF-{when} "), Duration::from_secs(10))
            .await?;
        let between = |from: &str, to: Option<&str>| {
            let rest = line.split_once(from)?.1;
            Some(
                match to {
                    Some(to) => rest.split_once(to).map(|(v, _)| v).unwrap_or(rest),
                    None => rest,
                }
                .trim()
                .to_string(),
            )
        };
        Ok(json!({
            "line": line,
            "shellPid": between("pid=", Some(" conn=")),
            "connection": between("conn=", Some(" sessions=")),
            "sshSessionsOfUser": between("sessions=", None),
            "clientConnectsSoFar": ssh::CONNECTS.load(Ordering::SeqCst),
        }))
    }

    // -----------------------------------------------------------------------------------
    // Memory

    /// After `settle`, five readings 200 ms apart; the one with the median private figure.
    async fn memory(&self, settle: Duration) -> Value {
        tokio::time::sleep(settle).await;
        let mut readings = Vec::new();
        for _ in 0..5 {
            let shared = self.shared.clone();
            if let Ok(snapshot) =
                tauri::async_runtime::spawn_blocking(move || shared.sampler.snapshot()).await
            {
                readings.push(snapshot);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        readings.sort_by_key(|s| s.private);
        let Some(mid) = readings.get(readings.len() / 2) else {
            return json!(null);
        };
        let spread = |pick: fn(&crate::mem::Snapshot) -> u64| {
            let values: Vec<u64> = readings.iter().map(pick).collect();
            round(
                (values.iter().max().unwrap_or(&0) - values.iter().min().unwrap_or(&0)) as f64 / MB,
            )
        };
        json!({
            "rssMb": round(mid.rss as f64 / MB),
            "privateMb": round(mid.private as f64 / MB),
            "exclusiveMb": round(mid.exclusive as f64 / MB),
            "privateSpreadMb": spread(|s| s.private),
            "processCount": mid.processes.len(),
            "processes": mid.processes.iter().map(|p| json!({
                "pid": p.pid, "name": p.name,
                "rssMb": round(p.rss as f64 / MB),
                "privateMb": round(p.private as f64 / MB),
                "exclusiveMb": round(p.exclusive as f64 / MB),
            })).collect::<Vec<_>>(),
        })
    }

    // -----------------------------------------------------------------------------------
    // Scenarios

    async fn launch(&self) -> Result<Value, String> {
        let (usable_ms, page) = self.wait_ready("w1").await?;
        let describe = self.page("w1", json!({ "op": "describe" })).await?;
        let settle = Duration::from_millis(self.shared.arg("settle-ms", 3000));
        let first = self.memory(settle).await;
        let extra_windows: u64 = self.shared.arg("windows", 5);
        let mut extra = Vec::new();
        for n in 2..=extra_windows {
            let label = format!("w{n}");
            let opened = self.open_window(&label).await?;
            let memory = self.memory(settle).await;
            extra.push(json!({ "window": opened, "memory": memory }));
        }
        for n in (2..=extra_windows).rev() {
            self.close_window(&format!("w{n}")).await;
        }
        let after_closing = self.memory(settle).await;
        Ok(json!({
            "firstWindow": { "usableSinceMainMs": round(usable_ms), "page": page, "describe": describe, "memory": first },
            "extraWindows": extra,
            "afterClosingExtra": after_closing,
        }))
    }

    async fn by_hand(&self) -> Result<Value, String> {
        self.wait_ready("w1").await?;
        let connected = self.connect().await?;
        let strategy = self.shared.arg("strategy", "replay".to_string());
        self.page("w1", json!({ "op": "attach", "strategy": strategy }))
            .await?;
        Ok(connected)
    }

    /// Two dumps taken at the same offset of the stream, compared.
    async fn compare(&self, reference: &str, moved: &str) -> Value {
        let mut last = (0i64, 0i64);
        for _ in 0..400 {
            let (a, b) = tokio::join!(
                self.page(reference, json!({ "op": "dump" })),
                self.page(moved, json!({ "op": "dump" }))
            );
            let (Ok(a), Ok(b)) = (a, b) else {
                return json!({ "error": "a window did not answer the dump" });
            };
            let offset = |d: &Value| d["offset"].as_i64().unwrap_or(-1);
            last = (offset(&a), offset(&b));
            if last.0 >= 0 && last.0 == last.1 {
                return compare_dumps(&a, &b);
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        json!({ "error": format!("the two views were never at the same offset (last: {} and {})", last.0, last.1) })
    }

    /// Moves the session's view from `from` to `to`, rebuilding it with `strategy`, and
    /// compares it with the reference window.
    async fn move_view(&self, from: &str, to: &str, strategy: Strategy) -> Result<Value, String> {
        self.page(to, json!({ "op": "reset" })).await?;
        let started = Instant::now();
        let attached = self
            .page(to, json!({ "op": "attach", "strategy": strategy }))
            .await?;
        let attached_ms = ms(started);
        let detached = self.detach(from).await;
        // The redraw way needs the program to have drawn again before it is judged.
        let settle = if strategy == Strategy::ReplayRedraw {
            900
        } else {
            250
        };
        tokio::time::sleep(Duration::from_millis(settle)).await;
        let comparison = self.compare("w1", to).await;
        Ok(json!({
            "strategy": strategy.name(),
            "from": from,
            "to": to,
            "attachedToDrawnMs": attached_ms,
            "attached": attached,
            "sourceDetached": detached,
            "comparison": comparison,
        }))
    }

    async fn moves(&self) -> Result<Value, String> {
        let (usable_ms, _) = self.wait_ready("w1").await?;
        let connected = self.connect().await?;
        self.page("w1", json!({ "op": "attach", "strategy": "replay" }))
            .await?;
        self.wait_idle(Duration::from_millis(500), Duration::from_secs(10))
            .await;
        let before = self.proof("before").await?;
        let memory_one_window = self.memory(Duration::from_millis(2000)).await;
        let w2 = self.open_window("w2").await?;
        let w3 = self.open_window("w3").await?;
        let memory_three_windows = self.memory(Duration::from_millis(2000)).await;

        // The session starts in w2, as if it had been moved there once.
        self.page("w2", json!({ "op": "attach", "strategy": "replay" }))
            .await?;
        let mut current = "w2".to_string();
        let mut cases = Vec::new();
        let htop_delay: u32 = self.shared.arg("htop-delay", 1);
        let ring: u64 = self.shared.arg("ring-bytes", 1024 * 1024);
        let mut htop_started_at = 0u64;
        let wrap_wait: u64 = self.shared.arg("wrap-wait-s", 400);

        for case in ["shell", "vim", "htop-fresh", "htop-wrapped"] {
            match case {
                "shell" => {
                    self.type_text("seq 1 300; ls -la /etc\r")?;
                    self.wait_idle(Duration::from_millis(500), Duration::from_secs(10))
                        .await;
                }
                "vim" => {
                    self.type_text("vim -n /tmp/moved.txt\r")?;
                    self.wait_idle(Duration::from_millis(800), Duration::from_secs(10))
                        .await;
                    self.type_text("i")?;
                    for n in 1..=5 {
                        self.type_text(&format!("typed before the move, line {n}\r"))?;
                    }
                    self.type_text("\x1b")?;
                    self.wait_idle(Duration::from_millis(600), Duration::from_secs(10))
                        .await;
                }
                "htop-fresh" => {
                    htop_started_at = self.stats().await?.total;
                    self.type_text(&format!("htop -d {htop_delay}\r"))?;
                    tokio::time::sleep(Duration::from_millis(2500)).await;
                }
                "htop-wrapped" => {
                    // Wrapped since htop started: the switch to the alternate screen and
                    // htop's first full drawing are no longer in the ring.
                    let until = Instant::now() + Duration::from_secs(wrap_wait);
                    while self.stats().await?.total < htop_started_at + ring + 64 * 1024 {
                        if Instant::now() > until {
                            return Err(format!("the ring did not wrap within {wrap_wait} s"));
                        }
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                }
                _ => unreachable!(),
            }
            let stats_before = self.stats().await?;
            let mut moves = Vec::new();
            for strategy in Strategy::ALL {
                let to = if current == "w2" { "w3" } else { "w2" };
                moves.push(self.move_view(&current, to, strategy).await?);
                current = to.to_string();
            }
            let mut extra = json!(null);
            if case == "vim" {
                // vim is the same process: what was typed before the move is there, and it
                // takes more.
                self.type_text("oand typed after the moves\x1b")?;
                self.wait_idle(Duration::from_millis(500), Duration::from_secs(10))
                    .await;
                let dump = self.page(&current, json!({ "op": "dump" })).await?;
                let rows: Vec<String> = dump["rows"]
                    .as_array()
                    .map(|r| {
                        r.iter()
                            .map(|v| v.as_str().unwrap_or("").to_string())
                            .collect()
                    })
                    .unwrap_or_default();
                extra = json!({
                    "screen": rows.iter().take(9).collect::<Vec<_>>(),
                    "typedBeforeStillThere": rows.iter().filter(|r| r.contains("typed before the move")).count(),
                    "typedAfterShown": rows.iter().any(|r| r.contains("and typed after the moves")),
                });
                self.type_text(":q!\r")?;
                self.wait_idle(Duration::from_millis(500), Duration::from_secs(10))
                    .await;
            }
            if case == "htop-wrapped" {
                // What each way leaves once htop exits: the other window attaches with the
                // plain replay (and stays attached beside the current one), then htop quits.
                let other = if current == "w2" { "w3" } else { "w2" };
                self.page(other, json!({ "op": "reset" })).await?;
                self.page(
                    other,
                    json!({ "op": "attach", "strategy": Strategy::Replay }),
                )
                .await?;
                tokio::time::sleep(Duration::from_millis(300)).await;
                self.type_text("q")?;
                self.wait_idle(Duration::from_millis(800), Duration::from_secs(10))
                    .await;
                let replay_after_quit = self.compare("w1", other).await;
                let current_after_quit = self.compare("w1", &current).await;
                self.detach(other).await;
                extra = json!({
                    "afterHtopQuit": {
                        "replay": replay_after_quit,
                        "replay-snapshot": current_after_quit,
                    },
                });
            }
            if case == "htop-wrapped" {
                extra["bytesSinceHtopStarted"] = json!(stats_before.total - htop_started_at);
            }
            cases.push(json!({ "case": case, "sessionBefore": stats_before, "moves": moves, "extra": extra }));
        }

        // The window that opened the session lets go of it and closes; the session goes on.
        let w1_detached = self.detach("w1").await;
        self.close_window("w1").await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let after = self.proof("after").await?;
        self.wait_idle(Duration::from_millis(300), Duration::from_secs(5))
            .await;
        let last_view = self.page(&current, json!({ "op": "dump" })).await?;
        let shown_in_last_view = last_view["rows"]
            .as_array()
            .map(|rows| {
                rows.iter()
                    .any(|r| r.as_str().unwrap_or("").starts_with("PROOF-after "))
            })
            .unwrap_or(false);
        let final_stats = self.stats().await?;
        let same =
            before["shellPid"] == after["shellPid"] && before["connection"] == after["connection"];
        Ok(json!({
            "firstWindowUsableSinceMainMs": round(usable_ms),
            "connect": connected,
            "windowsOpened": [w2, w3],
            "memory": { "oneWindowWithSession": memory_one_window, "threeWindowsWithSession": memory_three_windows },
            "cases": cases,
            "noReconnect": {
                "before": before,
                "after": after,
                "sameShellAndConnection": same,
                "clientConnects": ssh::CONNECTS.load(Ordering::SeqCst),
                "firstWindowDetached": w1_detached,
                "afterShownInLastView": shown_in_last_view,
                "lastView": current,
                "session": final_stats,
            },
        }))
    }
}

fn compare_dumps(reference: &Value, moved: &Value) -> Value {
    let rows = |d: &Value| -> Vec<String> {
        d["rows"]
            .as_array()
            .map(|r| {
                r.iter()
                    .map(|v| v.as_str().unwrap_or("").to_string())
                    .collect()
            })
            .unwrap_or_default()
    };
    let attrs = |d: &Value| -> Vec<u64> {
        d["attrs"]
            .as_array()
            .map(|r| r.iter().map(|v| v.as_u64().unwrap_or(0)).collect())
            .unwrap_or_default()
    };
    let (ra, rb) = (rows(reference), rows(moved));
    let (aa, ab) = (attrs(reference), attrs(moved));
    let mut differing = Vec::new();
    let mut text_equal = 0;
    let mut attrs_equal = 0;
    for i in 0..ra.len().max(rb.len()) {
        let a = ra.get(i).cloned().unwrap_or_default();
        let b = rb.get(i).cloned().unwrap_or_default();
        if a == b {
            text_equal += 1;
        } else if differing.len() < 12 {
            differing.push(json!({ "row": i, "reference": a, "moved": b }));
        }
        if aa.get(i) == ab.get(i) {
            attrs_equal += 1;
        }
    }
    let total = ra.len().max(rb.len());
    let cursor_equal =
        reference["cursorX"] == moved["cursorX"] && reference["cursorY"] == moved["cursorY"];
    let buffer_equal = reference["bufferType"] == moved["bufferType"];
    let scrollback_equal = reference["scrollbackHash"] == moved["scrollbackHash"];
    let screen_identical =
        text_equal == total && attrs_equal == total && cursor_equal && buffer_equal;
    json!({
        "offset": reference["offset"],
        "rows": total,
        "rowsTextEqual": text_equal,
        "rowsAttributesEqual": attrs_equal,
        "cursorEqual": cursor_equal,
        "cursor": { "reference": [reference["cursorX"], reference["cursorY"]], "moved": [moved["cursorX"], moved["cursorY"]] },
        "bufferType": { "reference": reference["bufferType"], "moved": moved["bufferType"] },
        "screenIdentical": screen_identical,
        "scrollbackLines": { "reference": reference["scrollbackLines"], "moved": moved["scrollbackLines"] },
        "scrollbackEqual": scrollback_equal,
        "differingRows": differing,
    })
}

fn host_info() -> Value {
    let env = |name: &str| std::env::var(name).ok();
    json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "osVersion": sysinfo::System::long_os_version().ok(),
        "kernel": sysinfo::System::kernel_version().ok(),
        "webview": tauri::webview_version().ok(),
        "tauri": tauri::VERSION,
        "debugBuild": cfg!(debug_assertions),
        "env": {
            "XDG_SESSION_TYPE": env("XDG_SESSION_TYPE"),
            "GDK_BACKEND": env("GDK_BACKEND"),
            "WAYLAND_DISPLAY": env("WAYLAND_DISPLAY"),
            "DISPLAY": env("DISPLAY"),
            "WSL_DISTRO_NAME": env("WSL_DISTRO_NAME"),
            "WEBKIT_DISABLE_DMABUF_RENDERER": env("WEBKIT_DISABLE_DMABUF_RENDERER"),
            "LIBGL_ALWAYS_SOFTWARE": env("LIBGL_ALWAYS_SOFTWARE"),
            "GITHUB_ACTIONS": env("GITHUB_ACTIONS"),
        },
    })
}
