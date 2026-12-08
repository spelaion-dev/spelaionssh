//! Phase 0, experiment 1 (SSH-1): the terminal in the three webviews.
//!
//! Throwaway code. A Tauri window whose page runs xterm.js, fed raw bytes from here over a
//! Tauri channel with acknowledgements and backpressure. The page drives one scenario, named
//! on the command line, and hands its figures to `finish`, which adds what only this side can
//! see (memory of every process, flow counters) and writes one JSON file.

mod keys;
mod mem;
mod session;
#[cfg(feature = "ssh")]
mod ssh;

use serde::Deserialize;
use serde_json::{json, Value};
use session::{Flow, FlowConfig, FlowStats, Source};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::ipc::{Channel, InvokeBody, InvokeResponseBody};
use tauri::{AppHandle, Manager, State};
use tokio::sync::mpsc;

pub struct SessionHandle {
    flow: Arc<Flow>,
    /// Where bytes typed into the session go.
    input: Option<mpsc::UnboundedSender<Vec<u8>>>,
}

pub struct Shared {
    args: HashMap<String, String>,
    sessions: Mutex<HashMap<u32, SessionHandle>>,
    sampler: Arc<mem::Sampler>,
    keys: keys::KeyProbe,
    loop_probe_on: AtomicBool,
    loop_probe_ms: Mutex<Vec<f64>>,
    raw_inputs: AtomicU64,
    json_inputs: AtomicU64,
}

type AppState<'a> = State<'a, Arc<Shared>>;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum SourceSpec {
    /// `bytes` of generated output, ending in a marker line.
    Synthetic { bytes: u64, pattern: String },
    /// `lines` full rows of `cols` columns.
    Lines { lines: u64, cols: u16 },
    /// What is typed comes back.
    Echo,
    /// A shell on a real SSH server; `command` is typed into it once it is up.
    #[allow(dead_code)]
    Ssh { host: String, port: u16, user: String, password: String, command: Option<String>, cols: u32, rows: u32 },
}

#[tauri::command]
fn get_config(state: AppState<'_>) -> HashMap<String, String> {
    state.args.clone()
}

#[tauri::command]
async fn open_session(
    state: AppState<'_>,
    id: u32,
    source: SourceSpec,
    flow: Option<FlowConfig>,
    on_data: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    let config = flow.unwrap_or_default();
    let flow = Arc::new(Flow::default());
    let (source, input) = match source {
        SourceSpec::Synthetic { bytes, pattern } => {
            let tail = session::end_marker(bytes);
            if bytes < tail.len() as u64 {
                return Err("too few bytes for the end marker".into());
            }
            let block = Arc::new(session::synthetic_block(&pattern));
            (Source::Synthetic { block, offset: 0, remaining: bytes, tail }, None)
        }
        SourceSpec::Lines { lines, cols } => {
            let block = Arc::new(session::full_lines(lines, cols));
            let remaining = block.len() as u64;
            (Source::Synthetic { block, offset: 0, remaining, tail: Vec::new() }, None)
        }
        SourceSpec::Echo => {
            let (tx, rx) = mpsc::unbounded_channel();
            (Source::Echo { rx }, Some(tx))
        }
        #[cfg(feature = "ssh")]
        SourceSpec::Ssh { host, port, user, password, command, cols, rows } => {
            let (rx, tx) = ssh::open_shell(&host, port, &user, &password, command, cols, rows).await?;
            (Source::Stream { rx, pending: Vec::new() }, Some(tx))
        }
        #[cfg(not(feature = "ssh"))]
        SourceSpec::Ssh { .. } => return Err("built without the `ssh` feature".into()),
    };
    state
        .sessions
        .lock()
        .unwrap()
        .insert(id, SessionHandle { flow: flow.clone(), input });
    tauri::async_runtime::spawn(session::pump(id, source, on_data, flow, config));
    Ok(())
}

/// The page drew `bytes` more of session `id`.
#[tauri::command]
fn ack(state: AppState<'_>, id: u32, bytes: u64) {
    if let Some(session) = state.sessions.lock().unwrap().get(&id) {
        session.flow.ack(bytes);
    }
}

/// Bytes typed into a session, as a raw body. Getting here is "the byte is ready for the
/// network": the real app hands it to the session's actor at this point.
#[tauri::command]
fn input(request: tauri::ipc::Request<'_>, state: AppState<'_>) -> Result<(), String> {
    let received = Instant::now();
    let bytes: Vec<u8> = match request.body() {
        InvokeBody::Raw(bytes) => {
            state.raw_inputs.fetch_add(1, Ordering::Relaxed);
            bytes.clone()
        }
        // Tauri falls back to JSON over postMessage when its IPC protocol is unavailable.
        // It still works, but it is the path ADR-005 rules out, so it is counted.
        InvokeBody::Json(value) => {
            state.json_inputs.fetch_add(1, Ordering::Relaxed);
            serde_json::from_value(value.clone()).map_err(|e| e.to_string())?
        }
    };
    let id: u32 = request
        .headers()
        .get("x-session")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .ok_or("missing x-session header")?;
    session::LAST_INPUT_SESSION.store(u64::from(id), Ordering::Release);
    session::LAST_INPUT_MS.store(session::now_ms(), Ordering::Release);
    state.keys.on_input(received);
    if let Some(session) = state.sessions.lock().unwrap().get(&id) {
        if let Some(tx) = &session.input {
            let _ = tx.send(bytes);
        }
    }
    Ok(())
}

#[tauri::command]
fn session_stats(state: AppState<'_>, id: u32) -> Option<FlowStats> {
    state.sessions.lock().unwrap().get(&id).map(|s| s.flow.stats())
}

#[tauri::command]
async fn mem_snapshot(state: AppState<'_>) -> Result<mem::Snapshot, String> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || shared.sampler.snapshot())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn mem_reset_peak(state: AppState<'_>) {
    state.sampler.reset_peak();
}

#[tauri::command]
fn mem_peak(state: AppState<'_>) -> mem::Peak {
    state.sampler.peak()
}

/// Starts timing how long the native event loop takes to run a closure: what a person
/// dragging the window would feel while the page is busy.
#[tauri::command]
fn loop_probe_start(app: AppHandle, state: AppState<'_>) {
    if state.loop_probe_on.swap(true, Ordering::AcqRel) {
        return;
    }
    state.loop_probe_ms.lock().unwrap().clear();
    let shared = state.inner().clone();
    std::thread::spawn(move || {
        while shared.loop_probe_on.load(Ordering::Acquire) {
            let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
            let asked = Instant::now();
            if app.run_on_main_thread(move || { let _ = tx.send(()); }).is_err() {
                break;
            }
            let ms = match rx.recv_timeout(Duration::from_secs(10)) {
                Ok(()) => asked.elapsed().as_secs_f64() * 1000.0,
                Err(_) => 10_000.0,
            };
            shared.loop_probe_ms.lock().unwrap().push(ms);
            std::thread::sleep(Duration::from_millis(20));
        }
    });
}

#[tauri::command]
fn loop_probe_stop(state: AppState<'_>) -> Vec<f64> {
    state.loop_probe_on.store(false, Ordering::Release);
    std::mem::take(&mut *state.loop_probe_ms.lock().unwrap())
}

/// Presses a real key `count` times, through the system's input queue, and times each press
/// until its byte reaches `input`. Both ends are read on the same clock, in this process.
#[tauri::command]
async fn key_probe(
    window: tauri::WebviewWindow,
    state: AppState<'_>,
    count: u32,
    min_gap_ms: u64,
    max_gap_ms: u64,
) -> Result<keys::KeyProbeResult, String> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        shared.keys.run(&window, count, min_gap_ms, max_gap_ms)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn log(message: String) {
    eprintln!("[page] {message}");
}

/// The page is done: add this side's figures, write the file, leave.
#[tauri::command]
fn finish(app: AppHandle, state: AppState<'_>, result: Value) {
    let report = json!({
        "result": result,
        "host": host_info(&state),
        "args": state.args,
    });
    write_report(&state.args, &report);
    app.exit(0);
}

fn host_info(shared: &Shared) -> Value {
    let env = |name: &str| std::env::var(name).ok();
    json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "osVersion": sysinfo::System::long_os_version().ok(),
        "kernel": sysinfo::System::kernel_version().ok(),
        "webview": tauri::webview_version().ok(),
        "tauri": tauri::VERSION,
        "debugBuild": cfg!(debug_assertions),
        "rawInputs": shared.raw_inputs.load(Ordering::Relaxed),
        "jsonInputs": shared.json_inputs.load(Ordering::Relaxed),
        "env": {
            "XDG_SESSION_TYPE": env("XDG_SESSION_TYPE"),
            "GDK_BACKEND": env("GDK_BACKEND"),
            "WAYLAND_DISPLAY": env("WAYLAND_DISPLAY"),
            "DISPLAY": env("DISPLAY"),
            "WSL_DISTRO_NAME": env("WSL_DISTRO_NAME"),
            "WEBKIT_DISABLE_DMABUF_RENDERER": env("WEBKIT_DISABLE_DMABUF_RENDERER"),
            "WEBKIT_DISABLE_COMPOSITING_MODE": env("WEBKIT_DISABLE_COMPOSITING_MODE"),
            "LIBGL_ALWAYS_SOFTWARE": env("LIBGL_ALWAYS_SOFTWARE"),
            "GITHUB_ACTIONS": env("GITHUB_ACTIONS"),
        },
    })
}

fn write_report(args: &HashMap<String, String>, report: &Value) {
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
        let Some(key) = arg.strip_prefix("--") else { continue };
        let value = match raw.peek() {
            Some(next) if !next.starts_with("--") => raw.next().unwrap(),
            _ => "1".to_string(),
        };
        args.insert(key.to_string(), value);
    }
    args
}

fn main() {
    let args = parse_args();

    // A scenario that hangs must not hang the script that runs it.
    if args.contains_key("scenario") {
        let timeout: u64 = args.get("timeout").and_then(|v| v.parse().ok()).unwrap_or(600);
        let args = args.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(timeout));
            write_report(&args, &json!({ "error": format!("no result after {timeout} s"), "args": args }));
            std::process::exit(3);
        });
    }

    let shared = Arc::new(Shared {
        args,
        sessions: Mutex::new(HashMap::new()),
        sampler: mem::Sampler::start(Duration::from_millis(200)),
        keys: keys::KeyProbe::default(),
        loop_probe_on: AtomicBool::new(false),
        loop_probe_ms: Mutex::new(Vec::new()),
        raw_inputs: AtomicU64::new(0),
        json_inputs: AtomicU64::new(0),
    });

    tauri::Builder::default()
        .manage(shared)
        .invoke_handler(tauri::generate_handler![
            get_config,
            open_session,
            ack,
            input,
            session_stats,
            mem_snapshot,
            mem_reset_peak,
            mem_peak,
            loop_probe_start,
            loop_probe_stop,
            key_probe,
            log,
            finish,
        ])
        .setup(|app| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_focus();
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("run the spike");
}
