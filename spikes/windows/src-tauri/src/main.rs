//! Phase 0, experiment 3 (SSH-3): a live session moved between two windows.
//!
//! Throwaway code. The session is an actor here, in Rust, holding one SSH connection
//! (`session.rs`); every window is a view of it (`../src/main.ts`). A view attaches, receives
//! the rebuilt screen and then the live stream, and detaches; the session never learns which
//! window it is in. With `--scenario`, `scenario.rs` drives windows and session and writes
//! one JSON file. Without it, the app opens one window on the session and F2 moves the
//! session to a new window, so a person can look at it.

mod mem;
mod scenario;
mod session;
mod ssh;

use serde_json::{json, Value};
use session::{Attached, Command, Strategy};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::ipc::{Channel, InvokeBody, InvokeResponseBody};
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tokio::sync::{mpsc, oneshot};

pub const COLS: u16 = 120;
pub const ROWS: u16 = 40;

#[derive(Default)]
pub struct ReadyBook {
    /// Someone is waiting for this window's page to be usable.
    waiters: HashMap<String, oneshot::Sender<(f64, Value)>>,
    /// Pages that became usable before anyone asked.
    early: HashMap<String, (f64, Value)>,
}

pub struct Shared {
    pub args: HashMap<String, String>,
    /// As early as this process can tell: the first line of `main`.
    pub started: Instant,
    pub sampler: mem::Sampler,
    pub session: Mutex<Option<mpsc::UnboundedSender<Command>>>,
    pub ready: Mutex<ReadyBook>,
    pub replies: Mutex<HashMap<u64, oneshot::Sender<Value>>>,
    pub next_id: AtomicU64,
    pub windows_made: AtomicU64,
}

impl Shared {
    pub fn arg<T: std::str::FromStr>(&self, name: &str, default: T) -> T {
        self.args
            .get(name)
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    }

    pub fn session(&self) -> Option<mpsc::UnboundedSender<Command>> {
        self.session.lock().unwrap().clone()
    }

    pub fn since_start_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }
}

type AppState<'a> = State<'a, Arc<Shared>>;

/// A window's page has a terminal open and has drawn it twice.
#[tauri::command]
fn view_ready(window: tauri::WebviewWindow, state: AppState<'_>, info: Value) {
    let at = state.since_start_ms();
    let label = window.label().to_string();
    println!("READY {label} {at:.1}");
    let mut book = state.ready.lock().unwrap();
    match book.waiters.remove(&label) {
        Some(waiter) => {
            let _ = waiter.send((at, info));
        }
        None => {
            book.early.insert(label, (at, info));
        }
    }
}

/// The calling window's view attaches to the session.
#[tauri::command]
async fn attach(
    window: tauri::WebviewWindow,
    state: AppState<'_>,
    strategy: Strategy,
    on_data: Channel<InvokeResponseBody>,
) -> Result<Attached, String> {
    let session = state.session().ok_or("there is no session")?;
    let (reply, answer) = oneshot::channel();
    session
        .send(Command::Attach {
            view: window.label().to_string(),
            channel: on_data,
            strategy,
            reply,
        })
        .map_err(|_| "the session has ended")?;
    answer.await.map_err(|_| "the session has ended".into())
}

/// Bytes from the view's terminal, as a raw body: what a person types, and what the terminal
/// answers to a query of the program. `x-rebuild: 1` marks bytes produced while the view's
/// rebuilt screen was being drawn.
#[tauri::command]
fn input(
    window: tauri::WebviewWindow,
    request: tauri::ipc::Request<'_>,
    state: AppState<'_>,
) -> Result<(), String> {
    let during_rebuild = request.headers().get("x-rebuild").is_some_and(|v| v == "1");
    let bytes = match request.body() {
        InvokeBody::Raw(bytes) => bytes.clone(),
        InvokeBody::Json(value) => {
            serde_json::from_value(value.clone()).map_err(|e| e.to_string())?
        }
    };
    if let Some(session) = state.session() {
        let _ = session.send(Command::Input {
            from: Some(window.label().to_string()),
            bytes,
            during_rebuild,
        });
    }
    Ok(())
}

/// A page's answer to an `op` event.
#[tauri::command]
fn reply(state: AppState<'_>, id: u64, value: Value) {
    if let Some(waiter) = state.replies.lock().unwrap().remove(&id) {
        let _ = waiter.send(value);
    }
}

/// By hand: the calling window's session moves to a new window, and the old one closes.
#[tauri::command]
async fn move_to_new_window(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: AppState<'_>,
) -> Result<(), String> {
    let shared = state.inner().clone();
    let strategy: Strategy =
        serde_json::from_value(json!(shared.arg("strategy", "replay".to_string())))
            .map_err(|e| e.to_string())?;
    let n = shared.windows_made.load(Ordering::SeqCst) + 1;
    let label = format!("w{n}");
    let ctx = scenario::Ctx::new(app, shared);
    ctx.open_window(&label).await?;
    ctx.page(&label, json!({ "op": "attach", "strategy": strategy }))
        .await?;
    ctx.detach(window.label()).await;
    let _ = window.destroy();
    Ok(())
}

#[tauri::command]
fn log(message: String) {
    eprintln!("[page] {message}");
}

pub fn write_report(args: &HashMap<String, String>, report: &Value) {
    let text = serde_json::to_string_pretty(report).unwrap_or_default();
    match args.get("out") {
        Some(path) => {
            if let Err(error) = std::fs::write(path, &text) {
                eprintln!("cannot write {path}: {error}");
            }
        }
        None => println!("{text}"),
    }
}

/// `--key value` pairs; a key with no value is `"1"`.
fn parse_args() -> HashMap<String, String> {
    let mut args = HashMap::new();
    let mut raw = std::env::args().skip(1).peekable();
    while let Some(arg) = raw.next() {
        let Some(key) = arg.strip_prefix("--") else {
            continue;
        };
        let value = match raw.peek() {
            Some(next) if !next.starts_with("--") => raw.next().unwrap(),
            _ => "1".to_string(),
        };
        args.insert(key.to_string(), value);
    }
    args
}

pub fn build_window(app: &AppHandle, label: &str, index: u64) -> Result<(), String> {
    let offset = (index.saturating_sub(1) % 6) as f64;
    WebviewWindowBuilder::new(app, label, WebviewUrl::App("index.html".into()))
        .title(format!("SpelaionSSH spike: windows (SSH-3), {label}"))
        .inner_size(1000.0, 700.0)
        .position(40.0 + 70.0 * offset, 40.0 + 50.0 * offset)
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn main() {
    let started = Instant::now();
    let args = parse_args();

    // A scenario that hangs must not hang the script that runs it.
    if args.contains_key("scenario") {
        let timeout: u64 = args
            .get("timeout")
            .and_then(|v| v.parse().ok())
            .unwrap_or(900);
        let args = args.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(timeout));
            write_report(
                &args,
                &json!({ "error": format!("no result after {timeout} s"), "args": args }),
            );
            std::process::exit(3);
        });
    }

    let shared = Arc::new(Shared {
        args,
        started,
        sampler: mem::Sampler::new(),
        session: Mutex::new(None),
        ready: Mutex::new(ReadyBook::default()),
        replies: Mutex::new(HashMap::new()),
        next_id: AtomicU64::new(1),
        windows_made: AtomicU64::new(0),
    });

    tauri::Builder::default()
        .manage(shared.clone())
        .invoke_handler(tauri::generate_handler![
            view_ready,
            attach,
            input,
            reply,
            move_to_new_window,
            log
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            shared.windows_made.store(1, Ordering::SeqCst);
            build_window(&handle, "w1", 1)?;
            let ctx = scenario::Ctx::new(handle, shared.clone());
            tauri::async_runtime::spawn(async move {
                let report = ctx.run().await;
                if ctx.shared.args.contains_key("scenario") {
                    write_report(&ctx.shared.args, &report);
                    ctx.app.exit(0);
                } else if let Some(error) = report.get("error") {
                    eprintln!("{error}");
                }
            });
            if let Some(window) = app.get_webview_window("w1") {
                let _ = window.set_focus();
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("run the spike");
}
