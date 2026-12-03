//! When a window became usable, for the performance budgets in CI (SSH-77, PERF-1). The page
//! calls `page_ready` once it has drawn for the first time; with `SPELAION_REPORT_STARTUP` set,
//! the app writes one line to its standard error, which `scripts/budgets.mjs` times from the
//! moment it started the process. Without the variable it does nothing: this is the binary
//! that ships, measured as it ships.

use spelaionssh_desktop_macros::command;

use crate::error::CmdResult;

/// The line `scripts/budgets.mjs` waits for.
pub const READY_LINE: &str = "spelaionssh: a window is usable";

/// The page has drawn for the first time.
#[command]
pub async fn page_ready() -> CmdResult<()> {
    if std::env::var_os("SPELAION_REPORT_STARTUP").is_some() {
        eprintln!("{READY_LINE}");
    }
    Ok(())
}
