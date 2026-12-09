//! The command bar (WORK-5, ADR-009): one line, then Enter, sent to the sessions the person
//! chose, without making them a group.
//!
//! The line goes to each chosen session as [`InputOrigin::CommandBar`](crate::InputOrigin)
//! input, which never reaches an input group: a chosen session in a group gets the line, and
//! the other members do not. A session that is not connected is skipped, and never gets the
//! line later. A session whose connection asks first (a production server) gets it only once
//! the window asked, naming it, and the person said yes. Nothing is sent again on its own: the
//! history only gives the window back what was sent, for the person to send again.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::session::SessionId;

/// How many lines the history keeps, the newest last.
pub const HISTORY_LINES: usize = 100;

/// Whether the person was asked before a line goes to a session whose connection asks first
/// ([`spelaionssh_config::ResolvedConnection::guarded`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sending {
    /// Nobody was asked: a line reaches no session that asks first.
    NotAsked,
    /// The window asked the person, naming every session that asks first, and they said yes.
    PersonAgreed,
}

/// What became of a line: the sessions it was written to, and those skipped because they were
/// not connected (they never get it later). Each in the order they were chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineSent {
    pub sent: Vec<SessionId>,
    pub not_connected: Vec<SessionId>,
}

/// Why a line was sent to none of the chosen sessions.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LineError {
    /// A line break, an escape or any other control character but a tab: the command bar sends
    /// one line of text, and Enter after it.
    #[error("the line has a control character or a line break: the command bar sends one line")]
    NotOneLine,
    #[error("there is no session {0}")]
    NoSession(u64),
    /// Sessions whose connections ask first were chosen, and the call did not say the person
    /// agreed: their names, in the order they were chosen.
    #[error("{} ask before a line is sent to them: the person must agree first", names.join(", "))]
    MustAsk { names: Vec<String> },
}

/// Whether `line` is one line the command bar may send: no control character but a tab.
pub(crate) fn is_one_line(line: &str) -> bool {
    !line.chars().any(|c| c.is_control() && c != '\t')
}

/// The lines sent, the newest last, for the window to offer again; kept in memory only, never
/// written anywhere.
#[derive(Debug, Default)]
pub(crate) struct History {
    lines: VecDeque<String>,
}

impl History {
    /// Keeps `line`, unless it is empty or the same as the last; the oldest goes past
    /// [`HISTORY_LINES`].
    pub(crate) fn keep(&mut self, line: &str) {
        if line.is_empty() || self.lines.back().is_some_and(|last| last == line) {
            return;
        }
        if self.lines.len() == HISTORY_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line.to_owned());
    }

    pub(crate) fn lines(&self) -> Vec<String> {
        self.lines.iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_has_no_control_character_but_a_tab() {
        assert!(is_one_line("uptime"));
        assert!(is_one_line("printf 'a\tb'"));
        assert!(is_one_line("echo ñandú 你好"));
        assert!(is_one_line(""));
        for refused in [
            "ls\nrm -rf /",
            "ls\r",
            "a\u{1b}[A",
            "\u{3}",
            "x\u{7f}",
            "a\u{85}b",
        ] {
            assert!(!is_one_line(refused), "{refused:?}");
        }
    }

    #[test]
    fn the_history_keeps_the_newest_lines_without_repeats_in_a_row() {
        let mut history = History::default();
        history.keep("uptime");
        history.keep("uptime");
        history.keep("");
        history.keep("df -h");
        history.keep("uptime");
        assert_eq!(history.lines(), ["uptime", "df -h", "uptime"]);
        for n in 0..HISTORY_LINES {
            history.keep(&format!("line {n}"));
        }
        let lines = history.lines();
        assert_eq!(lines.len(), HISTORY_LINES);
        assert_eq!(lines.first().map(String::as_str), Some("line 0"));
        assert_eq!(
            lines.last().map(String::as_str),
            Some(format!("line {}", HISTORY_LINES - 1).as_str())
        );
    }
}
