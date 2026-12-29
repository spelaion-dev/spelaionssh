// No extra console window on Windows in release builds. DO NOT REMOVE.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    // `<app> mcp` is what the app writes in an AI client's configuration (SSH-300): that process
    // is `spelaionssh mcp` (ADR-011), with no window and nothing of the app started.
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next().is_some_and(|first| first == "mcp") && arguments.next().is_none() {
        return spelaionssh_mcp::run_stdio(spelaionssh_mcp::Program::App);
    }
    spelaionssh_desktop_lib::run();
    ExitCode::SUCCESS
}
