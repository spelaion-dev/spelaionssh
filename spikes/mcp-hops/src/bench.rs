//! `spelaionssh bench`: an MCP client over stdio (rmcp's child-process transport) that starts
//! `spelaionssh mcp` as a fresh process for every repetition and times each call from the
//! client's side, next to what the server reports. Used for the timings; the real-client run
//! is Claude Code (see the README).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::transport::{ConfigureCommandExt, TokioChildProcess};
use serde::Serialize;

pub struct BenchArgs {
    pub config: PathBuf,
    pub connection: String,
    pub command: String,
    pub reps: usize,
    pub calls: usize,
    pub gap: Duration,
    pub idle_secs: u64,
    pub out: Option<PathBuf>,
}

#[derive(Serialize)]
struct Call {
    rep: usize,
    call: usize,
    client_ms: f64,
    is_error: bool,
    server_connection: Option<String>,
    server_connect_ms: Option<f64>,
    server_command_ms: Option<f64>,
    server_total_ms: Option<f64>,
    text_head: String,
}

#[derive(Serialize)]
struct Summary {
    connection: String,
    command: String,
    reps: usize,
    calls_per_process: usize,
    gap_ms: u128,
    spawn_and_initialize_ms: Stats,
    /// Client-side round trip of each call, by its position in a fresh server process.
    client_ms_by_call: Vec<Stats>,
    server_total_ms_by_call: Vec<Stats>,
    server_connect_ms_by_call: Vec<Stats>,
    server_command_ms_by_call: Vec<Stats>,
}

#[derive(Serialize, Default)]
struct Stats {
    n: usize,
    median: f64,
    p95: f64,
    min: f64,
    max: f64,
}

fn stats(mut v: Vec<f64>) -> Stats {
    if v.is_empty() {
        return Stats::default();
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f64| v[((v.len() as f64 - 1.0) * q).round() as usize];
    Stats {
        n: v.len(),
        median: at(0.5),
        p95: at(0.95),
        min: v[0],
        max: v[v.len() - 1],
    }
}

fn ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 10_000.0).round() / 10.0
}

pub async fn run(args: BenchArgs) -> Result<()> {
    let exe = std::env::current_exe()?;
    let mut calls: Vec<Call> = Vec::new();
    let mut spawn = Vec::new();

    for rep in 0..args.reps {
        let t0 = Instant::now();
        let config = args.config.clone();
        let idle = args.idle_secs.to_string();
        let transport = TokioChildProcess::new(tokio::process::Command::new(&exe).configure(|c| {
            c.arg("mcp")
                .arg("--config")
                .arg(&config)
                .arg("--idle-secs")
                .arg(&idle);
            // The server's notes go to standard error; keep them out of the measurement.
            c.stderr(std::process::Stdio::null());
        }))
        .context("starting spelaionssh mcp")?;
        let client = ().serve(transport).await.context("MCP initialize")?;
        spawn.push(ms(t0.elapsed()));

        for call in 0..args.calls {
            if call > 0 && !args.gap.is_zero() {
                tokio::time::sleep(args.gap).await;
            }
            let mut params = CallToolRequestParams::new("run_command");
            params.arguments = Some(
                serde_json::json!({ "connection": args.connection, "command": args.command })
                    .as_object()
                    .cloned()
                    .unwrap(),
            );
            let t = Instant::now();
            let result: CallToolResult = client.call_tool(params).await.context("tools/call")?;
            let client_ms = ms(t.elapsed());
            calls.push(describe(rep, call, client_ms, &result));
        }
        client.cancel().await.ok();
    }

    let by_call = |f: &dyn Fn(&Call) -> Option<f64>| -> Vec<Stats> {
        (0..args.calls)
            .map(|i| stats(calls.iter().filter(|c| c.call == i).filter_map(f).collect()))
            .collect()
    };
    let summary = Summary {
        connection: args.connection.clone(),
        command: args.command.clone(),
        reps: args.reps,
        calls_per_process: args.calls,
        gap_ms: args.gap.as_millis(),
        spawn_and_initialize_ms: stats(spawn),
        client_ms_by_call: by_call(&|c| Some(c.client_ms)),
        server_total_ms_by_call: by_call(&|c| c.server_total_ms),
        server_connect_ms_by_call: by_call(&|c| c.server_connect_ms),
        server_command_ms_by_call: by_call(&|c| c.server_command_ms),
    };
    let report = serde_json::json!({ "summary": summary, "calls": calls });
    let text = serde_json::to_string_pretty(&report)?;
    if let Some(out) = &args.out {
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(out, &text)?;
    }
    println!("{}", serde_json::to_string_pretty(&summary)?);
    for c in calls.iter().filter(|c| c.rep == 0) {
        println!(
            "rep 0 call {}: error={} {}",
            c.call, c.is_error, c.text_head
        );
    }
    if calls.iter().any(|c| c.is_error) && args.connection == "target" {
        bail!("some calls failed");
    }
    Ok(())
}

fn describe(rep: usize, call: usize, client_ms: f64, result: &CallToolResult) -> Call {
    let text = result
        .content
        .first()
        .and_then(|c| c.as_text())
        .map(|t| t.text.clone())
        .unwrap_or_default();
    let parsed: Option<serde_json::Value> = serde_json::from_str(&text).ok();
    let timing = parsed.as_ref().and_then(|v| v.get("timing"));
    let num = |k: &str| timing.and_then(|t| t.get(k)).and_then(|v| v.as_f64());
    Call {
        rep,
        call,
        client_ms,
        is_error: result.is_error.unwrap_or(false),
        server_connection: timing
            .and_then(|t| t.get("connection"))
            .and_then(|v| v.as_str())
            .map(String::from),
        server_connect_ms: num("connect_ms"),
        server_command_ms: num("command_ms"),
        server_total_ms: num("total_ms"),
        text_head: text
            .chars()
            .take(400)
            .collect::<String>()
            .replace('\n', " "),
    }
}
