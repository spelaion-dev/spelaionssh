//! Login commands (TERM-11, SSH-73): a server's `[session] login_commands`, sent after each
//! login the person asked for (opening the server, or reconnecting it on request) and never
//! again on their own.
//!
//! They are not typed ahead. A shell that asks the terminal where its cursor is at its prompt
//! (BusyBox's `ash`) reads the answer from its input, and would take lines already waiting there
//! as part of it, or drop them (SSH-184). So the lines wait until the shell has printed what it
//! prints first and gone quiet for [`SETTLE`], and, while it waits for a terminal's answer, until
//! that answer came and [`SETTLE`] passed after it. A program that prints nothing gets them
//! [`SILENT`] after the login; one whose question no terminal answers gets them [`UNANSWERED`]
//! after it asked. Each line goes once, in order, followed by Enter.

use std::time::{Duration, Instant};

pub(crate) use crate::settle::SETTLE;

/// How long after the login the lines wait for the program's first output, at most.
pub(crate) const SILENT: Duration = Duration::from_secs(2);

/// How long the lines wait for a terminal's answer the program is waiting for, at most.
pub(crate) const UNANSWERED: Duration = Duration::from_secs(2);

/// One login's commands, until they are sent.
#[derive(Debug)]
pub(crate) struct LoginCommands {
    lines: Vec<String>,
    logged_in: Instant,
    /// When the program last printed something, or a view last wrote to it.
    last_activity: Option<Instant>,
}

impl LoginCommands {
    /// The commands of a login that happened at `now`; nothing to send when `lines` is empty.
    pub(crate) fn after_login(lines: &[String], now: Instant) -> Self {
        Self {
            lines: lines.to_vec(),
            logged_in: now,
            last_activity: None,
        }
    }

    /// The program printed something, or a view wrote to it (an answer to its question), at
    /// `now`.
    pub(crate) fn activity(&mut self, now: Instant) {
        self.last_activity = Some(now);
    }

    /// When the lines may go, given whether the program is waiting for a terminal's answer:
    /// `None` when there is nothing to send.
    pub(crate) fn due(&self, waiting_for_answer: bool) -> Option<Instant> {
        if self.lines.is_empty() {
            return None;
        }
        Some(match self.last_activity {
            None => self.logged_in + SILENT,
            Some(last) if waiting_for_answer => last + UNANSWERED,
            Some(last) => last + SETTLE,
        })
    }

    /// The bytes to write if the lines are due at `now`: each line followed by Enter, all at
    /// once, and never again.
    pub(crate) fn take_if_due(
        &mut self,
        now: Instant,
        waiting_for_answer: bool,
    ) -> Option<Vec<u8>> {
        let due = self.due(waiting_for_answer)?;
        if now < due {
            return None;
        }
        let mut bytes = Vec::new();
        for line in self.lines.drain(..) {
            bytes.extend_from_slice(line.as_bytes());
            bytes.push(b'\r');
        }
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines() -> Vec<String> {
        vec!["cd /srv".into(), "source env.sh".into()]
    }

    #[test]
    fn nothing_to_send_is_never_due() {
        let now = Instant::now();
        let mut login = LoginCommands::after_login(&[], now);
        assert_eq!(login.due(false), None);
        assert_eq!(login.due(false), None);
        assert_eq!(login.take_if_due(now + SILENT * 10, false), None);
    }

    #[test]
    fn the_lines_wait_for_the_prompt_to_settle_and_go_once() {
        let now = Instant::now();
        let mut login = LoginCommands::after_login(&lines(), now);
        let prompt = now + Duration::from_millis(300);
        login.activity(prompt);
        assert_eq!(login.take_if_due(prompt + SETTLE / 2, false), None);
        // More output moves the moment on.
        let more = prompt + SETTLE / 2;
        login.activity(more);
        assert_eq!(login.take_if_due(more + SETTLE / 2, false), None);
        assert_eq!(
            login.take_if_due(more + SETTLE, false),
            Some(b"cd /srv\rsource env.sh\r".to_vec())
        );
        assert_eq!(login.due(false), None);
        assert_eq!(login.take_if_due(more + SILENT * 10, false), None);
    }

    #[test]
    fn a_question_holds_the_lines_until_its_answer_settles() {
        let now = Instant::now();
        let mut login = LoginCommands::after_login(&lines(), now);
        let asked = now + Duration::from_millis(200);
        login.activity(asked);
        // Waiting for the terminal's answer: well past the settling, nothing goes.
        assert_eq!(login.take_if_due(asked + SETTLE * 5, true), None);
        // The answer came: the settling counts from it.
        let answered = asked + SETTLE * 5;
        login.activity(answered);
        assert_eq!(login.take_if_due(answered + SETTLE / 2, false), None);
        assert!(login.take_if_due(answered + SETTLE, false).is_some());
    }

    #[test]
    fn a_silent_program_or_an_unanswered_question_does_not_hold_them_forever() {
        let now = Instant::now();
        let mut silent = LoginCommands::after_login(&lines(), now);
        assert_eq!(silent.take_if_due(now + SILENT / 2, false), None);
        assert!(silent.take_if_due(now + SILENT, false).is_some());

        let mut unanswered = LoginCommands::after_login(&lines(), now);
        unanswered.activity(now);
        assert_eq!(unanswered.take_if_due(now + UNANSWERED / 2, true), None);
        assert!(unanswered.take_if_due(now + UNANSWERED, true).is_some());
    }
}
