//! Phase 0, experiment 2 (SSH-2): one SSH connection for a shell, SFTP and a forward, through
//! two hops. Throwaway code; see README.md for how it was run.

mod conn;
mod probe;
mod uses;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand};
use russh::ChannelMsg;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use conn::{AgentAction, AuthKind, RouteSpec};
use uses::{Shell, exec, open_forward, open_sftp, show};

#[derive(Parser)]
struct Cli {
    /// The first hop, as seen from this machine.
    #[arg(long, default_value = "127.0.0.1")]
    host: String,
    #[arg(long, default_value_t = 42221)]
    port: u16,
    /// The hops after the first, each as its previous hop sees it. Empty for no more hops.
    #[arg(long, default_value = "bastion2:22,target:22")]
    via: String,
    #[arg(long, default_value = "spike")]
    user: String,
    #[arg(long, value_enum, default_value = "key")]
    auth: AuthKind,
    #[arg(long, default_value = "keys")]
    keys_dir: PathBuf,
    /// Force one cipher on every hop (for example aes256-gcm@openssh.com).
    #[arg(long)]
    cipher: Option<String>,
    /// russh's channel window, in bytes (its default is 2 MiB).
    #[arg(long)]
    window: Option<u32>,
    /// russh's maximum packet size, in bytes (its default is 32768).
    #[arg(long)]
    max_packet: Option<u32>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Connects and disconnects the whole route several times; prints the time per hop.
    Connect {
        #[arg(long, default_value_t = 10)]
        runs: usize,
    },
    /// Opens the shell, SFTP and a forward on the target's connection and uses them at once.
    Three {
        #[arg(long, default_value_t = 5)]
        seconds: u64,
    },
    /// Downloads a file while typing in the shell.
    Download {
        #[arg(long, default_value = "/data/big.bin")]
        remote: String,
        #[arg(long, value_enum, default_value = "sftp")]
        mode: Mode,
        /// Where to write it; without it the bytes are counted and dropped.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Compare the SHA-256 of `out` with the target's (needs `--out`).
        #[arg(long)]
        verify: bool,
        /// Do not type while downloading.
        #[arg(long)]
        no_typing: bool,
        /// russh-sftp's `max_concurrent_reads` (its default is 16).
        #[arg(long)]
        reads: Option<usize>,
        /// Use a second connection of the same route for the transfer (ADR-010's fallback).
        #[arg(long)]
        second_connection: bool,
    },
    /// Uploads random bytes with SFTP while typing in the shell, then removes them.
    Upload {
        #[arg(long, default_value_t = 128)]
        mib: u64,
        #[arg(long, default_value = "/data/upload.bin")]
        remote: String,
        /// `exec` writes to `cat > file` on an exec channel: the channel without SFTP.
        #[arg(long, value_enum, default_value = "sftp")]
        mode: Mode,
        /// russh-sftp's `max_concurrent_writes` (its default is 16).
        #[arg(long)]
        writes: Option<usize>,
        /// russh-sftp's `max_write_packet_len`, in bytes (its default is 32768).
        #[arg(long)]
        write_len: Option<u32>,
        /// Do not type while uploading.
        #[arg(long)]
        no_typing: bool,
    },
    /// Times opening more channels on a connection that is already up.
    Channels {
        #[arg(long, default_value_t = 20)]
        runs: usize,
    },
    /// Times the stages of a short command on a connection that is already up.
    Stages {
        #[arg(long, default_value_t = 20)]
        runs: usize,
        /// Do not ask the server to confirm the exec request.
        #[arg(long)]
        no_reply: bool,
    },
    /// Opens session channels until the server refuses one (OpenSSH's MaxSessions).
    Sessions,
    /// What `russh-sftp` gives a file explorer, and what it does not.
    Probe,
    /// Puts the test key into an agent, or takes it out, through the agent protocol.
    Agent {
        #[arg(value_enum)]
        action: AgentAction,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
enum Mode {
    /// russh-sftp's `File` (pipelined reads).
    Sftp,
    /// `cat` on an exec channel: the channel's own ceiling, without SFTP.
    Exec,
}

fn route(cli: &Cli) -> Result<RouteSpec> {
    let mut via = Vec::new();
    for hop in cli.via.split(',').filter(|hop| !hop.is_empty()) {
        let (host, port) = hop.rsplit_once(':').ok_or_else(|| anyhow!("hop {hop} needs host:port"))?;
        via.push((host.to_string(), port.parse()?));
    }
    Ok(RouteSpec {
        host: cli.host.clone(),
        port: cli.port,
        via,
        user: cli.user.clone(),
        auth: cli.auth,
        keys_dir: cli.keys_dir.clone(),
        cipher: cli.cipher.clone(),
        window: cli.window,
        max_packet: cli.max_packet,
    })
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let spec = route(&cli)?;
    match &cli.command {
        Command::Connect { runs } => connect_times(&spec, *runs).await,
        Command::Three { seconds } => three(&spec, *seconds).await,
        Command::Download { remote, mode, out, verify, no_typing, reads, second_connection } => {
            download(&spec, remote, *mode, out.clone(), *verify, !*no_typing, *reads, *second_connection)
                .await
        }
        Command::Upload { mib, remote, mode, writes, write_len, no_typing } => {
            upload(&spec, *mib, remote, *mode, *writes, *write_len, !*no_typing).await
        }
        Command::Channels { runs } => channels(&spec, *runs).await,
        Command::Stages { runs, no_reply } => stages(&spec, *runs, !*no_reply).await,
        Command::Sessions => sessions(&spec).await,
        Command::Probe => probe::run(&spec).await,
        Command::Agent { action } => conn::agent_admin(spec.auth, *action, &spec.keys_dir).await,
    }
}

fn ms(duration: Duration) -> String {
    format!("{:.1}", duration.as_secs_f64() * 1000.0)
}

async fn connect_times(spec: &RouteSpec, runs: usize) -> Result<()> {
    let mut all: Vec<Vec<conn::HopTiming>> = Vec::new();
    let mut totals = Vec::new();
    let mut key_loads = Vec::new();
    for _ in 0..runs {
        let started = Instant::now();
        let route = conn::connect(spec).await?;
        totals.push(started.elapsed());
        key_loads.push(route.key_load);
        all.push(route.timings.clone());
        route.close().await;
    }
    let first = &all[0];
    println!("auth: {:?}; runs: {runs}", spec.auth);
    for (index, hop) in first.iter().enumerate() {
        let pick = |f: fn(&conn::HopTiming) -> Duration| -> Vec<Duration> {
            all.iter().map(|run| f(&run[index])).collect()
        };
        println!(
            "hop {} {}: kex={} cipher={} auth=[{}]",
            index + 1,
            hop.name,
            hop.negotiated.kex,
            hop.negotiated.cipher,
            hop.auth_detail
        );
        show("transport (TCP or direct-tcpip open)", &pick(|t| t.transport));
        show("handshake (version + key exchange)", &pick(|t| t.kex));
        show("authentication", &pick(|t| t.auth));
        show("hop total", &pick(|t| t.total()));
    }
    show("reading the key, once per route (inside the whole route)", &key_loads);
    show("whole route", &totals);
    if spec.auth == AuthKind::Passphrase {
        println!("  a wrong passphrase gives: {}", conn::wrong_passphrase_is_refused(&spec.keys_dir));
    }
    Ok(())
}

/// The heart of the experiment: three channels of one connection, all busy at once.
async fn three(spec: &RouteSpec, seconds: u64) -> Result<()> {
    let route = conn::connect(spec).await?;
    for (index, hop) in route.timings.iter().enumerate() {
        println!("hop {} {} connected in {} ms ({})", index + 1, hop.name, ms(hop.total()), hop.auth_detail);
    }
    let target = route.target();

    let shell = Shell::open(target).await?;
    let sftp = open_sftp(target, Default::default()).await?;
    let mut forward = open_forward(target, "127.0.0.1", 7777).await?;
    println!("opened on the target's connection: shell {}, SFTP, direct-tcpip to 127.0.0.1:7777", shell.channel_id);

    let stop = Arc::new(AtomicBool::new(false));
    let deadline = Duration::from_secs(seconds);

    // SFTP: read the big file from the start, counting bytes, until told to stop.
    let sftp_task = {
        let stop = stop.clone();
        let mut file = sftp.open("/data/big.bin").await.map_err(|e| anyhow!("open: {e}"))?;
        tokio::spawn(async move {
            let mut buffer = vec![0u8; 1 << 20];
            let mut total = 0u64;
            let started = Instant::now();
            while !stop.load(Ordering::Relaxed) {
                let read = file.read(&mut buffer).await?;
                if read == 0 {
                    break;
                }
                total += read as u64;
            }
            anyhow::Ok((total, started.elapsed()))
        })
    };

    // Forward: 1 KiB messages to the echo service, each checked byte for byte.
    let forward_task = {
        let stop = stop.clone();
        tokio::spawn(async move {
            let mut times = Vec::new();
            let mut counter = 0u8;
            while !stop.load(Ordering::Relaxed) {
                let message = vec![counter; 1024];
                let sent = Instant::now();
                forward.write_all(&message).await?;
                let mut back = vec![0u8; 1024];
                forward.read_exact(&mut back).await?;
                times.push(sent.elapsed());
                if back != message {
                    bail!("the forward returned different bytes");
                }
                counter = counter.wrapping_add(1);
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Ok(times)
        })
    };

    // Shell: type commands key by key.
    let mut keys = Vec::new();
    let mut commands = Vec::new();
    let started = Instant::now();
    let mut n = 0;
    while started.elapsed() < deadline {
        let (k, c) = shell.type_command(n, Duration::from_millis(50)).await?;
        keys.extend(k);
        commands.push(c);
        n += 1;
    }
    stop.store(true, Ordering::Relaxed);
    let (sftp_bytes, sftp_time) = sftp_task.await??;
    let forward_times = forward_task.await??;

    println!("for {seconds} s, at the same time:");
    println!(
        "  SFTP read {} MiB at {:.1} MiB/s",
        sftp_bytes >> 20,
        sftp_bytes as f64 / 1048576.0 / sftp_time.as_secs_f64()
    );
    show("forward echo round trip (1 KiB)", &forward_times);
    show("shell key echo", &keys);
    show("shell command round trip", &commands);

    // The server's view: how many sshd processes serve this user, and from which connection.
    let (out, _) = exec(target, "echo $SSH_CONNECTION; ps -o pid,args | grep '[s]shd.*spike'").await?;
    println!("target's view (exec on a fourth channel):\n{}", String::from_utf8_lossy(&out).trim_end());
    route.close().await;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn download(
    spec: &RouteSpec,
    remote: &str,
    mode: Mode,
    out: Option<PathBuf>,
    verify: bool,
    typing: bool,
    reads: Option<usize>,
    second_connection: bool,
) -> Result<()> {
    let route = conn::connect(spec).await?;
    let target = route.target();
    println!(
        "route: {} hops, cipher {}, mode {mode:?}, typing {typing}, second connection {second_connection}",
        route.timings.len(),
        route.timings.last().unwrap().negotiated.cipher
    );
    let shell = Shell::open(target).await?;
    let gap = Duration::from_millis(50);

    // Idle baseline, before any transfer.
    let mut idle_keys = Vec::new();
    let mut idle_commands = Vec::new();
    for n in 0..5 {
        let (k, c) = shell.type_command(n, gap).await?;
        idle_keys.extend(k);
        idle_commands.push(c);
    }

    // ADR-010's fallback: the transfer on a second connection of the same route.
    let transfer_route = if second_connection { Some(conn::connect(spec).await?) } else { None };
    let transfer_target = transfer_route.as_ref().map(|r| r.target()).unwrap_or(target);

    let total = Arc::new(AtomicU64::new(0));
    let done = Arc::new(AtomicBool::new(false));

    // Bytes per second, sampled once a second, to see whether the rate is steady.
    let sampler = {
        let total = total.clone();
        let done = done.clone();
        tokio::spawn(async move {
            let mut rates = Vec::new();
            let mut last = 0u64;
            let mut ticker = tokio::time::interval(Duration::from_secs(1));
            ticker.tick().await;
            loop {
                ticker.tick().await;
                if done.load(Ordering::Relaxed) {
                    break;
                }
                let now = total.load(Ordering::Relaxed);
                rates.push((now - last) as f64 / 1048576.0);
                last = now;
            }
            rates
        })
    };

    let mut sink = match &out {
        Some(path) => {
            if let Some(parent) = path.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            Some(tokio::io::BufWriter::with_capacity(1 << 20, tokio::fs::File::create(path).await?))
        }
        None => None,
    };

    let started = Instant::now();
    let transfer = {
        let total = total.clone();
        let remote = remote.to_string();
        match mode {
            Mode::Sftp => {
                let mut config = russh_sftp::client::Config::default();
                if let Some(reads) = reads {
                    config.max_concurrent_reads = reads;
                }
                let sftp = open_sftp(transfer_target, config).await?;
                tokio::spawn(async move {
                    let mut file = sftp.open(remote).await.map_err(|e| anyhow!("open: {e}"))?;
                    let mut buffer = vec![0u8; 1 << 20];
                    loop {
                        let read = file.read(&mut buffer).await?;
                        if read == 0 {
                            break;
                        }
                        if let Some(sink) = sink.as_mut() {
                            sink.write_all(&buffer[..read]).await?;
                        }
                        total.fetch_add(read as u64, Ordering::Relaxed);
                    }
                    if let Some(mut sink) = sink {
                        sink.flush().await?;
                    }
                    anyhow::Ok(started.elapsed())
                })
            }
            Mode::Exec => {
                let mut channel = transfer_target.channel_open_session().await?;
                channel.exec(true, format!("cat {remote}")).await?;
                tokio::spawn(async move {
                    while let Some(message) = channel.wait().await {
                        if let ChannelMsg::Data { data } = message {
                            if let Some(sink) = sink.as_mut() {
                                sink.write_all(&data).await?;
                            }
                            total.fetch_add(data.len() as u64, Ordering::Relaxed);
                        }
                    }
                    if let Some(mut sink) = sink {
                        sink.flush().await?;
                    }
                    anyhow::Ok(started.elapsed())
                })
            }
        }
    };

    // Type while the transfer runs.
    let mut busy_keys = Vec::new();
    let mut busy_commands = Vec::new();
    let mut n = 100;
    while typing && !transfer.is_finished() {
        let (k, c) = shell.type_command(n, gap).await?;
        // A command typed across the end of the transfer is not "during" it.
        if transfer.is_finished() {
            break;
        }
        busy_keys.extend(k);
        busy_commands.push(c);
        n += 1;
    }
    let elapsed = transfer.await??;
    done.store(true, Ordering::Relaxed);
    let rates = sampler.await?;
    let bytes = total.load(Ordering::Relaxed);

    println!(
        "downloaded {bytes} bytes in {:.2} s: {:.1} MiB/s ({:.0} Mbit/s)",
        elapsed.as_secs_f64(),
        bytes as f64 / 1048576.0 / elapsed.as_secs_f64(),
        bytes as f64 * 8.0 / 1e6 / elapsed.as_secs_f64()
    );
    if !rates.is_empty() {
        let low = rates.iter().cloned().fold(f64::INFINITY, f64::min);
        let high = rates.iter().cloned().fold(0.0, f64::max);
        println!("  per-second rate: min {low:.1} MiB/s, max {high:.1} MiB/s over {} samples", rates.len());
    }
    println!("shell, idle (before the transfer):");
    show("key echo", &idle_keys);
    show("command round trip", &idle_commands);
    if typing {
        println!("shell, during the transfer:");
        show("key echo", &busy_keys);
        show("command round trip", &busy_commands);
    }

    if verify {
        let path = out.context("--verify needs --out")?;
        let (remote_sum, _) = exec(target, &format!("sha256sum {remote} | cut -d' ' -f1")).await?;
        let remote_sum = String::from_utf8_lossy(&remote_sum).trim().to_string();
        let local_sum = tokio::task::spawn_blocking(move || -> Result<String> {
            let mut file = std::fs::File::open(path)?;
            let mut hasher = Sha256::new();
            std::io::copy(&mut file, &mut hasher)?;
            Ok(hex(&hasher.finalize()))
        })
        .await??;
        println!("sha256 local  {local_sum}\nsha256 remote {remote_sum}");
        if local_sum != remote_sum {
            bail!("the downloaded file differs from the remote one");
        }
        println!("  identical");
    }
    if let Some(extra) = transfer_route {
        extra.close().await;
    }
    route.close().await;
    Ok(())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn upload(
    spec: &RouteSpec,
    mib: u64,
    remote: &str,
    mode: Mode,
    writes: Option<usize>,
    write_len: Option<u32>,
    typing: bool,
) -> Result<()> {
    let route = conn::connect(spec).await?;
    let target = route.target();
    let shell = Shell::open(target).await?;
    let mut config = russh_sftp::client::Config::default();
    if let Some(writes) = writes {
        config.max_concurrent_writes = writes;
    }
    if let Some(write_len) = write_len {
        config.max_write_packet_len = write_len;
    }
    println!(
        "route: {} hops, mode {mode:?}, writes {writes:?}, write packet {write_len:?}, typing {typing}",
        route.timings.len()
    );
    // What the bytes are written to: an SFTP file, or `cat > file` on an exec channel.
    let mut file: Box<dyn tokio::io::AsyncWrite + Send + Unpin> = match mode {
        Mode::Sftp => {
            let sftp = open_sftp(target, config).await?;
            Box::new(sftp.create(remote.to_string()).await.map_err(|e| anyhow!("create: {e}"))?)
        }
        Mode::Exec => {
            let channel = target.channel_open_session().await?;
            channel.exec(true, format!("cat > {remote}")).await?;
            Box::new(channel.into_stream())
        }
    };

    // Bytes that do not compress and can be checked.
    let mut block = vec![0u8; 1 << 20];
    let mut hasher = Sha256::new();
    let started = Instant::now();
    let transfer = tokio::spawn(async move {
        let mut state = 0x9e3779b97f4a7c15u64;
        for _ in 0..mib {
            // xorshift64: cheap, and nothing a compressor can shrink.
            for chunk in block.chunks_mut(8) {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                chunk.copy_from_slice(&state.to_le_bytes()[..chunk.len()]);
            }
            hasher.update(&block);
            file.write_all(&block).await?;
        }
        file.shutdown().await?;
        anyhow::Ok((started.elapsed(), hex(&hasher.finalize())))
    });

    let mut keys = Vec::new();
    let mut commands = Vec::new();
    let mut n = 0;
    while typing && !transfer.is_finished() {
        let (k, c) = shell.type_command(n, Duration::from_millis(50)).await?;
        if transfer.is_finished() {
            break;
        }
        keys.extend(k);
        commands.push(c);
        n += 1;
    }
    let (elapsed, local_sum) = transfer.await??;
    // `cat` may still be writing its last bytes after the channel's end of file.
    tokio::time::sleep(Duration::from_millis(300)).await;
    println!(
        "uploaded {mib} MiB in {:.2} s: {:.1} MiB/s (the clock includes hashing the data locally)",
        elapsed.as_secs_f64(),
        mib as f64 / elapsed.as_secs_f64()
    );
    println!("shell, during the upload:");
    show("key echo", &keys);
    show("command round trip", &commands);
    let (remote_sum, _) = exec(target, &format!("sha256sum {remote} | cut -d' ' -f1; rm -f {remote}")).await?;
    let remote_sum = String::from_utf8_lossy(&remote_sum).trim().to_string();
    println!("sha256 local  {local_sum}\nsha256 remote {remote_sum}");
    if local_sum != remote_sum {
        bail!("the uploaded file differs");
    }
    println!("  identical");
    route.close().await;
    Ok(())
}

/// OpenSSH's `MaxSessions` (10 by default) counts shells, SFTP and commands of one connection.
async fn sessions(spec: &RouteSpec) -> Result<()> {
    let route = conn::connect(spec).await?;
    let target = route.target();
    let mut open = Vec::new();
    for index in 1..=14 {
        let attempt = async {
            let channel = target.channel_open_session().await?;
            // `cat` ends when the channel closes; a command that ignores it would keep its slot.
            channel.exec(true, "cat").await?;
            Ok::<_, russh::Error>(channel)
        };
        match tokio::time::timeout(Duration::from_secs(5), attempt).await {
            Ok(Ok(channel)) => open.push(channel),
            Ok(Err(error)) => {
                println!("session channel {index} refused: {error:?}");
                break;
            }
            Err(_) => {
                println!("session channel {index}: no answer in 5 s");
                break;
            }
        }
    }
    println!("{} session channels open at once on one connection", open.len());
    // Forwards are not sessions: they must still open.
    let mut forward = open_forward(target, "127.0.0.1", 7777).await?;
    forward.write_all(b"still here").await?;
    let mut back = [0u8; 10];
    forward.read_exact(&mut back).await?;
    println!("a direct-tcpip channel still opens and echoes: {}", &back == b"still here");
    // And the connection survives the refusal.
    let (out, status) = match exec(target, "echo alive").await {
        Ok(result) => result,
        Err(error) => {
            println!("after the refusal a new exec fails while the others are open: {error:#}");
            // Dropping a `Channel` does not close it (only `ChannelStream` closes on drop).
            for channel in open.drain(..) {
                let _ = channel.close().await;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            exec(target, "echo alive").await?
        }
    };
    println!("after closing them: {:?} (exit {status:?})", String::from_utf8_lossy(&out).trim());
    route.close().await;
    Ok(())
}

/// What one more use costs once the connection is up: a channel, not a connection.
async fn channels(spec: &RouteSpec, runs: usize) -> Result<()> {
    let started = Instant::now();
    let route = conn::connect(spec).await?;
    let connected = started.elapsed();
    let target = route.target();
    println!("route of {} hops connected in {} ms", route.timings.len(), ms(connected));

    // The very first channel after authenticating, apart from the rest.
    let started = Instant::now();
    drop(open_forward(target, "127.0.0.1", 7777).await?);
    println!("  first direct-tcpip right after authenticating: {} ms", ms(started.elapsed()));

    let mut forwards = Vec::new();
    let mut sftps = Vec::new();
    let mut execs = Vec::new();
    let mut execs_eof = Vec::new();
    let mut shells = Vec::new();
    for _ in 0..runs {
        let started = Instant::now();
        let forward = open_forward(target, "127.0.0.1", 7777).await?;
        forwards.push(started.elapsed());
        drop(forward);

        let started = Instant::now();
        let sftp = open_sftp(target, Default::default()).await?;
        sftps.push(started.elapsed());
        let _ = sftp.close().await;

        let started = Instant::now();
        let (_, status) = exec(target, "true").await?;
        execs.push(started.elapsed());
        if status != Some(0) {
            bail!("exec true returned {status:?}");
        }

        let started = Instant::now();
        uses::exec_with(target, "true", true).await?;
        execs_eof.push(started.elapsed());

        let started = Instant::now();
        let shell = Shell::open(target).await?;
        shells.push(started.elapsed());
        shell.close().await;
        // Let the server reap the sessions, so MaxSessions is not what gets measured.
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    show("direct-tcpip channel open", &forwards);
    show("SFTP channel + subsystem + init (and limits)", &sftps);
    show("exec `true` to its exit status", &execs);
    show("exec `true`, sending end-of-file at once", &execs_eof);
    show("shell with a PTY to its second prompt", &shells);
    route.close().await;
    Ok(())
}

/// Where the time of a short command goes: channel open, output, exit status, close.
async fn stages(spec: &RouteSpec, runs: usize, want_reply: bool) -> Result<()> {
    let route = conn::connect(spec).await?;
    let target = route.target();
    // Not the first channel after authenticating: that one is slow on its own.
    drop(open_forward(target, "127.0.0.1", 7777).await?);
    let mut all = vec![Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for _ in 0..runs {
        let stages = uses::exec_stages(target, want_reply).await?;
        for (index, stage) in stages.into_iter().enumerate() {
            all[index].push(stage);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!(
        "exec `echo hi` (want_reply {want_reply}) on a live connection of {} hops, from before the channel opens:",
        route.timings.len()
    );
    show("session channel open", &all[0]);
    show("first output byte", &all[1]);
    show("exit status", &all[2]);
    show("channel closed by the server", &all[3]);
    route.close().await;
    Ok(())
}
