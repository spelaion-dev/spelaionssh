//! The three uses of the target's connection: a shell with a PTY, SFTP and a forward.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use russh::client::{Handle, Msg};
use russh::{ChannelMsg, ChannelStream, ChannelWriteHalf};
use russh_sftp::client::SftpSession;
use tokio::sync::watch;

use crate::conn::Spike;

/// An interactive shell on a PTY. Its output is collected by a task, so a slow reader of the
/// shell never holds back the connection.
pub struct Shell {
    pub channel_id: String,
    writer: ChannelWriteHalf<Msg>,
    output: Arc<Mutex<Vec<u8>>>,
    grown: watch::Receiver<usize>,
}

pub const PROMPT: &[u8] = b"spike> ";

impl Shell {
    pub async fn open(handle: &Handle<Spike>) -> Result<Shell> {
        let channel = handle.channel_open_session().await.context("shell channel")?;
        channel
            .request_pty(true, "xterm-256color", 120, 40, 0, 0, &[])
            .await?;
        channel.request_shell(true).await?;
        let channel_id = format!("{:?}", channel.id());
        let (mut reader, writer) = channel.split();

        let output = Arc::new(Mutex::new(Vec::new()));
        let (grew, grown) = watch::channel(0usize);
        let sink = output.clone();
        tokio::spawn(async move {
            while let Some(message) = reader.wait().await {
                match message {
                    ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                        let len = {
                            let mut sink = sink.lock().unwrap();
                            sink.extend_from_slice(&data);
                            sink.len()
                        };
                        let _ = grew.send(len);
                    }
                    ChannelMsg::Failure => {
                        eprintln!("shell: the server refused a request (PTY or shell)");
                    }
                    _ => {}
                }
            }
        });

        let shell = Shell { channel_id, writer, output, grown };
        // A prompt that no command's echo contains, so "the shell is ready" can be seen.
        let from = shell.mark();
        shell.send(b"PS1='spike> '\n").await?;
        // Once in the echo of the command, once as the new prompt.
        let after_echo = shell.wait_for(from, b"PS1='spike> '", Duration::from_secs(10)).await?;
        shell.wait_for(after_echo, PROMPT, Duration::from_secs(10)).await?;
        Ok(shell)
    }

    /// Closes the channel. Dropping a `Shell` is not enough: the reading task keeps its half,
    /// and the session keeps counting against the server's MaxSessions.
    pub async fn close(self) {
        let _ = self.writer.close().await;
    }

    pub fn mark(&self) -> usize {
        self.output.lock().unwrap().len()
    }

    pub async fn send(&self, bytes: &[u8]) -> Result<()> {
        self.writer.data(bytes).await.map_err(|e| anyhow!("writing to the shell: {e:?}"))
    }

    /// Waits until `needle` shows up in the output after `from`; returns the offset after it.
    pub async fn wait_for(&self, from: usize, needle: &[u8], limit: Duration) -> Result<usize> {
        let deadline = Instant::now() + limit;
        let mut grown = self.grown.clone();
        loop {
            {
                let output = self.output.lock().unwrap();
                if let Some(at) = find(&output[from.min(output.len())..], needle) {
                    return Ok(from + at + needle.len());
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                bail!("the shell did not print {:?} in {limit:?}", String::from_utf8_lossy(needle));
            }
            if tokio::time::timeout(left, grown.changed()).await.is_err() {
                bail!("the shell did not print {:?} in {limit:?}", String::from_utf8_lossy(needle));
            }
        }
    }

    /// One key press: the time until the remote terminal echoes it back.
    pub async fn keystroke(&self, key: u8) -> Result<Duration> {
        let from = self.mark();
        let pressed = Instant::now();
        self.send(&[key]).await?;
        self.wait_for(from, &[key], Duration::from_secs(30)).await?;
        Ok(pressed.elapsed())
    }

    /// Types `echo R$((n+1000))E` key by key, then Enter. Returns each key's echo time and
    /// the time from Enter to the command's output (which the typed text does not contain).
    pub async fn type_command(&self, n: u32, gap: Duration) -> Result<(Vec<Duration>, Duration)> {
        let command = format!("echo R$(({n}+1000))E");
        let mut keys = Vec::with_capacity(command.len());
        for key in command.bytes() {
            keys.push(self.keystroke(key).await?);
            tokio::time::sleep(gap).await;
        }
        let from = self.mark();
        let entered = Instant::now();
        self.send(b"\n").await?;
        let expected = format!("R{}E", n + 1000);
        let after = self.wait_for(from, expected.as_bytes(), Duration::from_secs(30)).await?;
        let round_trip = entered.elapsed();
        self.wait_for(after, PROMPT, Duration::from_secs(30)).await?;
        Ok((keys, round_trip))
    }

}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

/// The SFTP subsystem on a new channel of the same connection.
pub async fn open_sftp(
    handle: &Handle<Spike>,
    config: russh_sftp::client::Config,
) -> Result<SftpSession> {
    let channel = handle.channel_open_session().await.context("SFTP channel")?;
    channel.request_subsystem(true, "sftp").await?;
    SftpSession::new_with_config(channel.into_stream(), config)
        .await
        .map_err(|e| anyhow!("SFTP init: {e}"))
}

/// A `direct-tcpip` channel from the target to a port it can reach: what a local forward is.
pub async fn open_forward(
    handle: &Handle<Spike>,
    host: &str,
    port: u16,
) -> Result<ChannelStream<Msg>> {
    let channel = handle
        .channel_open_direct_tcpip(host, u32::from(port), "127.0.0.1", 0)
        .await
        .with_context(|| format!("forward to {host}:{port}"))?;
    Ok(channel.into_stream())
}

/// Runs a command without a PTY and returns its standard output and exit status.
pub async fn exec(handle: &Handle<Spike>, command: &str) -> Result<(Vec<u8>, Option<u32>)> {
    exec_with(handle, command, false).await
}

/// The same, optionally closing the command's standard input at once, as `ssh host cmd`
/// does when its own input is not a terminal.
pub async fn exec_with(
    handle: &Handle<Spike>,
    command: &str,
    eof: bool,
) -> Result<(Vec<u8>, Option<u32>)> {
    let mut channel = handle.channel_open_session().await.context("exec channel")?;
    channel.exec(true, command).await?;
    if eof {
        channel.eof().await?;
    }
    let mut out = Vec::new();
    let mut status = None;
    while let Some(message) = channel.wait().await {
        match message {
            ChannelMsg::Data { data } => out.extend_from_slice(&data),
            ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status),
            _ => {}
        }
    }
    Ok((out, status))
}

pub struct Stats {
    pub count: usize,
    pub median: Duration,
    pub p95: Duration,
    pub max: Duration,
}

pub fn stats(samples: &[Duration]) -> Option<Stats> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort();
    let at = |q: f64| sorted[((sorted.len() - 1) as f64 * q).round() as usize];
    Some(Stats { count: sorted.len(), median: at(0.5), p95: at(0.95), max: at(1.0) })
}

pub fn show(label: &str, samples: &[Duration]) {
    match stats(samples) {
        Some(s) => println!(
            "  {label}: n={} median={:.2} ms p95={:.2} ms max={:.2} ms",
            s.count,
            s.median.as_secs_f64() * 1000.0,
            s.p95.as_secs_f64() * 1000.0,
            s.max.as_secs_f64() * 1000.0
        ),
        None => println!("  {label}: no samples"),
    }
}

/// Runs `echo hi` and returns when its output, its exit status and the channel's close
/// arrived, each counted from before the channel was opened.
pub async fn exec_stages(handle: &Handle<Spike>, want_reply: bool) -> Result<[Duration; 4]> {
    let started = Instant::now();
    let mut channel = handle.channel_open_session().await.context("exec channel")?;
    let opened = started.elapsed();
    channel.exec(want_reply, "echo hi").await?;
    let (mut output, mut status) = (None, None);
    while let Some(message) = channel.wait().await {
        match message {
            ChannelMsg::Data { .. } => output = output.or(Some(started.elapsed())),
            ChannelMsg::ExitStatus { .. } => status = Some(started.elapsed()),
            _ => {}
        }
    }
    let closed = started.elapsed();
    Ok([opened, output.unwrap_or(closed), status.unwrap_or(closed), closed])
}
