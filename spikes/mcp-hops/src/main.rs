//! Phase 0, experiment 4 (SSH-4): a `spelaionssh mcp` stub with `rmcp` and one tool that runs
//! a command through two hops with an agent key. Throwaway code: see README.md.

// Throwaway code: route errors carry the whole question (hop, fingerprint) by value.
#![allow(clippy::result_large_err)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand, ValueEnum};
use russh::keys::agent::client::{AgentClient, AgentStream};

mod bench;
mod config;
mod interaction;
mod pool;
mod route;
mod server;

#[derive(Parser)]
#[command(
    name = "spelaionssh",
    about = "SpelaionSSH phase 0 spike: MCP through two hops"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve MCP on standard input and output. Never asks anything.
    Mcp {
        #[arg(long, default_value = "connections.toml")]
        config: PathBuf,
        /// Close a kept connection after this many idle seconds.
        #[arg(long, default_value_t = 300)]
        idle_secs: u64,
        /// Most bytes kept of each of a command's standard output and standard error.
        #[arg(long, default_value_t = 64 * 1024)]
        max_output: usize,
        /// Longest a command may run, in seconds.
        #[arg(long, default_value_t = 30)]
        timeout_secs: u64,
        /// Append one JSON line per call (no output) to this file.
        #[arg(long)]
        log: Option<PathBuf>,
    },
    /// The stand-in for accepting host keys in the app: connects through every hop of a
    /// connection and asks about each unknown key (or accepts it with --yes).
    Trust {
        #[arg(long, default_value = "connections.toml")]
        config: PathBuf,
        connection: String,
        #[arg(long)]
        yes: bool,
    },
    /// Load the test key keys/id_agent into an agent, remove it, or say whether it is there.
    Agent {
        #[arg(value_enum)]
        action: AgentAction,
        #[arg(long, value_enum, default_value = "pageant")]
        agent: AgentArg,
        #[arg(long, default_value = "keys")]
        keys: PathBuf,
    },
    /// An MCP client that starts `spelaionssh mcp` afresh for each repetition and times calls.
    Bench {
        #[arg(long, default_value = "connections.toml")]
        config: PathBuf,
        #[arg(long, default_value = "target")]
        connection: String,
        #[arg(long, default_value = "hostname")]
        command: String,
        #[arg(long, default_value_t = 20)]
        reps: usize,
        /// Calls per server process: the first opens the connection, the rest reuse it.
        #[arg(long, default_value_t = 5)]
        calls: usize,
        /// Pause between calls, in milliseconds.
        #[arg(long, default_value_t = 0)]
        gap_ms: u64,
        #[arg(long, default_value_t = 300)]
        idle_secs: u64,
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum AgentAction {
    Status,
    Add,
    Remove,
}

#[derive(Clone, Copy, ValueEnum)]
enum AgentArg {
    Pageant,
    Openssh,
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Mcp {
            config,
            idle_secs,
            max_output,
            timeout_secs,
            log,
        } => {
            let config = config::load(&config)?;
            let limits = server::Limits {
                output_bytes: max_output,
                timeout: Duration::from_secs(timeout_secs),
            };
            server::serve(config, Duration::from_secs(idle_secs), limits, log).await
        }
        Command::Trust {
            config,
            connection,
            yes,
        } => {
            let config = config::load(&config)?;
            let c = config
                .connection(&connection)
                .ok_or_else(|| anyhow!("no connection named {connection:?}"))?;
            let terminal = Arc::new(interaction::Terminal { yes });
            let route = route::connect(c, &config.known_hosts, terminal).await?;
            eprintln!(
                "all {} hops of \"{connection}\" are known ({:?}); keys in {}",
                route.hops.len(),
                route.total,
                config.known_hosts.display()
            );
            route.close().await;
            Ok(())
        }
        Command::Agent {
            action,
            agent,
            keys,
        } => agent_admin(action, agent, &keys).await,
        Command::Bench {
            config,
            connection,
            command,
            reps,
            calls,
            gap_ms,
            idle_secs,
            out,
        } => {
            bench::run(bench::BenchArgs {
                config,
                connection,
                command,
                reps,
                calls,
                gap: Duration::from_millis(gap_ms),
                idle_secs,
                out,
            })
            .await
        }
    }
}

/// Manages the test key in an agent through the agent protocol itself, so no `.ppk`
/// conversion or `ssh-add` is needed. Never prints or touches the user's other keys.
async fn agent_admin(action: AgentAction, agent: AgentArg, keys: &std::path::Path) -> Result<()> {
    #[cfg(windows)]
    {
        let client = match agent {
            AgentArg::Pageant => AgentClient::connect_pageant().await?.dynamic(),
            AgentArg::Openssh => AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent")
                .await?
                .dynamic(),
        };
        admin(client, action, keys).await
    }
    #[cfg(not(windows))]
    {
        let _ = (action, agent, keys);
        bail!("this spike's agent commands are for Windows")
    }
}

async fn admin<S>(
    mut agent: AgentClient<S>,
    action: AgentAction,
    keys: &std::path::Path,
) -> Result<()>
where
    S: AgentStream + Send + Unpin + 'static,
{
    let public =
        russh::keys::load_public_key(keys.join("id_agent.pub")).context("keys/id_agent.pub")?;
    match action {
        AgentAction::Status => {}
        AgentAction::Add => {
            let key = russh::keys::load_secret_key(keys.join("id_agent"), None)?;
            agent
                .add_identity(&key, &[])
                .await
                .context("add_identity")?;
        }
        AgentAction::Remove => {
            agent
                .remove_identity(&public)
                .await
                .context("remove_identity")?;
        }
    }
    let identities = agent.request_identities().await?;
    let held = identities
        .iter()
        .any(|i| i.public_key().key_data() == public.key_data());
    println!(
        "agent: {} keys held, test key present: {held}",
        identities.len()
    );
    if matches!(action, AgentAction::Add) && !held {
        bail!("the agent did not keep the key");
    }
    Ok(())
}
