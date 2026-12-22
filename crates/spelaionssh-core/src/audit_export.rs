//! The audit of agents' calls as a file for the person (SSH-301): what the Activity page's
//! filters keep, as CSV or JSON, where the person chose. The entries themselves are never
//! changed (ADR-013), and a file says what the page shows and nothing else: an entry holds no
//! secret (ADR-011), so neither does its line.
//!
//! What an agent asked is its own text, and a spreadsheet runs a cell that begins like a
//! formula. In a CSV such a cell gets a `'` in front ([`harmless`]); a JSON file keeps every
//! text exactly as the audit has it.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Serialize;
use spelaionssh_store::{AuditQuery, AuditRecord, StoreError};

use crate::Core;

/// Entries read at a time, so a long audit does not hold the store while it is written.
const PAGE: usize = 1000;

/// What kind of file an export is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditFormat {
    Csv,
    Json,
}

/// Why the audit was not exported. No file is left half written.
#[derive(Debug, thiserror::Error)]
pub enum AuditExportError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("could not write {}: {source}", file.display())]
    Io {
        file: PathBuf,
        source: std::io::Error,
    },
}

/// One entry of the file. The order is the CSV's, whose first line is [`COLUMNS`].
#[derive(Serialize)]
struct Exported {
    /// In UTC, to the millisecond: `2026-12-22T09:30:00.125Z`.
    time: String,
    session: Option<String>,
    client: String,
    /// The team folder of the server or cluster; none when it is the person's own.
    folder: Option<String>,
    server: Option<String>,
    cluster: Option<String>,
    inside: Option<String>,
    tool: &'static str,
    request: String,
    outcome: &'static str,
    duration_ms: Option<u64>,
    message: String,
}

const COLUMNS: &str =
    "time,session,client,folder,server,cluster,inside,tool,request,outcome,duration_ms,message";

impl Exported {
    fn of(record: AuditRecord) -> Self {
        let entry = record.entry;
        let folder = [&entry.connection, &entry.cluster]
            .into_iter()
            .flatten()
            .find_map(|named| named.folder.as_ref())
            .map(|folder| folder.display().to_string());
        Self {
            time: utc(entry.at),
            session: entry.session,
            client: entry.client,
            folder,
            server: entry.connection.map(|connection| connection.id),
            cluster: entry.cluster.map(|cluster| cluster.id),
            inside: entry.inside,
            tool: entry.action.as_text(),
            request: entry.request,
            outcome: entry.outcome.as_text(),
            duration_ms: entry.duration.map(milliseconds),
            message: entry.message,
        }
    }

    fn csv(&self) -> String {
        let duration = self.duration_ms.map(|ms| ms.to_string());
        [
            Some(self.time.as_str()),
            self.session.as_deref(),
            Some(&self.client),
            self.folder.as_deref(),
            self.server.as_deref(),
            self.cluster.as_deref(),
            self.inside.as_deref(),
            Some(self.tool),
            Some(&self.request),
            Some(self.outcome),
            duration.as_deref(),
            Some(&self.message),
        ]
        .map(|cell| csv_cell(cell.unwrap_or_default()))
        .join(",")
    }
}

/// `at` in UTC, to the millisecond: `2026-12-22T09:30:00.125Z`.
pub(crate) fn utc(at: SystemTime) -> String {
    jiff::Timestamp::try_from(at)
        .map(|at| format!("{at:.3}"))
        .unwrap_or_default()
}

fn milliseconds(took: Duration) -> u64 {
    u64::try_from(took.as_millis()).unwrap_or(u64::MAX)
}

/// A cell of the CSV: [`harmless`], and in quotes when it holds what would end it.
fn csv_cell(text: &str) -> String {
    let text = harmless(text);
    if text.contains([',', ';', '"', '\n', '\r', '\t', '\'']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text
    }
}

/// `text` with a `'` before every place where a spreadsheet would start to read a formula: the
/// start of the cell, and what follows a `;`, a tab or a new line inside it, since a
/// spreadsheet told to split at one of those (as Excel does at `;` in many languages) starts a
/// cell there. Spaces and quotes in front do not hide it, and the full-width signs count.
fn harmless(text: &str) -> String {
    let mut safe = String::with_capacity(text.len() + 1);
    for part in text.split_inclusive([';', '\t', '\n', '\r']) {
        if starts_formula(part) {
            safe.push('\'');
        }
        safe.push_str(part);
    }
    safe
}

fn starts_formula(part: &str) -> bool {
    part.trim_start_matches(|character: char| {
        character.is_whitespace() || character.is_control() || matches!(character, '"' | '\u{feff}')
    })
    .starts_with([
        '=', '+', '-', '@', '\u{ff1d}', '\u{ff0b}', '\u{ff0d}', '\u{ff20}',
    ])
}

/// The file being made, one page of entries after another.
struct Export {
    format: AuditFormat,
    text: String,
    count: u64,
}

impl Export {
    fn new(format: AuditFormat) -> Self {
        let text = match format {
            AuditFormat::Csv => format!("{COLUMNS}\r\n"),
            AuditFormat::Json => "[".to_owned(),
        };
        Self {
            format,
            text,
            count: 0,
        }
    }

    fn add(&mut self, record: AuditRecord) -> std::io::Result<()> {
        let entry = Exported::of(record);
        match self.format {
            AuditFormat::Csv => {
                self.text.push_str(&entry.csv());
                self.text.push_str("\r\n");
            }
            AuditFormat::Json => {
                self.text
                    .push_str(if self.count == 0 { "\n" } else { ",\n" });
                self.text.push_str(&serde_json::to_string(&entry)?);
            }
        }
        self.count += 1;
        Ok(())
    }

    fn finish(mut self) -> (String, u64) {
        match self.format {
            AuditFormat::Csv => {}
            AuditFormat::Json => self.text.push_str("\n]\n"),
        }
        (self.text, self.count)
    }
}

impl Core {
    /// Writes every audit entry the filters of `query` keep to `file`, the latest first, and
    /// says how many. Its page (`older_than`, `limit`) does not count. The file is replaced
    /// whole or left as it was; on Unix a new one is its owner's only.
    pub async fn export_agent_audit(
        &self,
        query: AuditQuery,
        format: AuditFormat,
        file: &Path,
    ) -> Result<u64, AuditExportError> {
        let io_error = |source| AuditExportError::Io {
            file: file.to_path_buf(),
            source,
        };
        let store = self.audit_store().await?;
        let mut export = Export::new(format);
        let mut older_than = None;
        loop {
            // Entries are only added at the end, so going back from the latest one reads each
            // once, whatever agents do meanwhile.
            let records = store
                .audit_query(AuditQuery {
                    older_than,
                    limit: PAGE,
                    ..query.clone()
                })
                .await?;
            older_than = records.last().map(|record| record.sequence);
            let last = records.len() < PAGE;
            for record in records {
                export.add(record).map_err(io_error)?;
            }
            if last {
                break;
            }
        }
        let (text, count) = export.finish();
        let target = file.to_path_buf();
        tokio::task::spawn_blocking(move || {
            spelaionssh_config::replace_file(&target, text.as_bytes())
        })
        .await
        .unwrap_or_else(|stopped| Err(std::io::Error::other(stopped)))
        .map_err(io_error)?;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_a_spreadsheet_would_run_is_made_harmless() {
        for (text, cell) in [
            ("uptime", "uptime"),
            ("", ""),
            ("a, b", "\"a, b\""),
            ("say \"hi\"", "\"say \"\"hi\"\"\""),
            // Every sign a formula starts with, plain and full-width.
            ("=1+1", "\"'=1+1\""),
            ("+1", "\"'+1\""),
            ("-1", "\"'-1\""),
            ("@SUM(A1)", "\"'@SUM(A1)\""),
            ("\u{ff1d}1", "\"'\u{ff1d}1\""),
            // Behind what a spreadsheet may drop.
            ("  =1", "\"'  =1\""),
            ("\"=1", "\"'\"\"=1\""),
            ("\u{feff}=1", "\"'\u{feff}=1\""),
            ("\u{0}=1", "\"'\u{0}=1\""),
            // Where another separator would start a cell.
            ("ls;=1", "\"ls;'=1\""),
            ("ls; =1", "\"ls;' =1\""),
            ("ls;\"=1", "\"ls;'\"\"=1\""),
            ("ls\t=1", "\"ls\t'=1\""),
            ("ls\r\n=1", "\"ls\r\n'=1\""),
            // Not a formula: the sign is inside.
            ("a=1;b=2", "\"a=1;b=2\""),
        ] {
            assert_eq!(csv_cell(text), cell, "{text:?}");
        }
    }
}
