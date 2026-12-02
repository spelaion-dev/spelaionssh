//! ADR-007's `Interaction`: everything that needs a person goes through one trait. The MCP
//! server answers it with `NonInteractive`, which refuses every question and never reads
//! anything (its standard input is the MCP stream). `trust`, the spike's stand-in for
//! accepting a key in the app, answers it on the terminal.

use std::future::Future;
use std::io::{BufRead, Write};

/// A host key that no known-hosts file holds, at one hop of one connection.
#[derive(Clone, Debug)]
pub struct HostKeyQuestion {
    pub connection: String,
    /// Counted from 0; messages count from 1.
    pub hop: usize,
    pub hops: usize,
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    /// `SHA256:…`, as OpenSSH prints it.
    pub fingerprint: String,
}

impl HostKeyQuestion {
    /// "hop 3 of 3 (stranger:22) of connection \"stranger\"".
    pub fn whereabouts(&self) -> String {
        format!(
            "hop {} of {} ({}:{}) of connection \"{}\"",
            self.hop + 1,
            self.hops,
            self.host,
            self.port,
            self.connection
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Accept the key and record it in the app's own known-hosts file.
    Accept,
    Refuse,
}

pub trait Interaction: Send + Sync + 'static {
    fn unknown_host_key(&self, question: &HostKeyQuestion) -> impl Future<Output = Answer> + Send;
}

/// The MCP server's answer to every question: no. It never blocks and never prints.
pub struct NonInteractive;

impl Interaction for NonInteractive {
    async fn unknown_host_key(&self, _question: &HostKeyQuestion) -> Answer {
        Answer::Refuse
    }
}

/// `spelaionssh trust`: shows the fingerprint and asks on the terminal (or accepts with
/// `--yes`). The stand-in for the app's dialog.
pub struct Terminal {
    pub yes: bool,
}

impl Interaction for Terminal {
    async fn unknown_host_key(&self, question: &HostKeyQuestion) -> Answer {
        eprintln!(
            "{} presents a host key nobody accepted yet:\n  {} {}",
            question.whereabouts(),
            question.algorithm,
            question.fingerprint
        );
        if self.yes {
            eprintln!("  accepted (--yes)");
            return Answer::Accept;
        }
        let answer = tokio::task::spawn_blocking(|| {
            eprint!("  accept it? [y/N] ");
            let _ = std::io::stderr().flush();
            let mut line = String::new();
            let _ = std::io::stdin().lock().read_line(&mut line);
            line
        })
        .await
        .unwrap_or_default();
        if answer.trim().eq_ignore_ascii_case("y") {
            Answer::Accept
        } else {
            Answer::Refuse
        }
    }
}
