//! Connections opened for an agent, kept for reuse and closed after an idle time (ADR-011).
//! An actor owns them; callers ask through a channel and get an `Arc` of the route.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, oneshot};

use crate::config::Config;
use crate::interaction::NonInteractive;
use crate::route::{self, Route, RouteError};

pub type AgentRoute = Route<NonInteractive>;

pub struct Lease {
    pub route: Arc<AgentRoute>,
    /// False when this call opened the connection.
    pub reused: bool,
    /// True when a kept connection had been closed (by the server, or the network) and this
    /// call opened a new one. The command that ran on the old one is never run again.
    pub replaced_closed: bool,
}

pub enum LeaseError {
    UnknownConnection,
    Route(RouteError),
}

struct Get {
    name: String,
    reply: oneshot::Sender<Result<Lease, LeaseError>>,
}

#[derive(Clone)]
pub struct Pool {
    tx: mpsc::Sender<Get>,
}

impl Pool {
    pub fn start(config: Arc<Config>, idle: Duration) -> Pool {
        let (tx, rx) = mpsc::channel(16);
        tokio::spawn(run(config, idle, rx));
        Pool { tx }
    }

    pub async fn get(&self, name: &str) -> Result<Lease, LeaseError> {
        let (reply, answer) = oneshot::channel();
        let ask = Get {
            name: name.to_string(),
            reply,
        };
        if self.tx.send(ask).await.is_err() {
            return Err(LeaseError::Route(RouteError::Russh(
                russh::Error::Disconnect,
            )));
        }
        answer
            .await
            .unwrap_or(Err(LeaseError::Route(RouteError::Russh(
                russh::Error::Disconnect,
            ))))
    }
}

struct Entry {
    route: Arc<AgentRoute>,
    last_used: Instant,
}

async fn run(config: Arc<Config>, idle: Duration, mut rx: mpsc::Receiver<Get>) {
    let mut kept: HashMap<String, Entry> = HashMap::new();
    let mut tick = tokio::time::interval(Duration::from_millis(500).min(idle));
    loop {
        tokio::select! {
            ask = rx.recv() => {
                let Some(Get { name, reply }) = ask else { break };
                let mut replaced_closed = false;
                if let Some(entry) = kept.get_mut(&name) {
                    if !entry.route.is_closed() {
                        entry.last_used = Instant::now();
                        let lease = Lease { route: entry.route.clone(), reused: true, replaced_closed };
                        let _ = reply.send(Ok(lease));
                        continue;
                    }
                    kept.remove(&name);
                    replaced_closed = true;
                }
                let Some(connection) = config.connection(&name) else {
                    let _ = reply.send(Err(LeaseError::UnknownConnection));
                    continue;
                };
                // Connecting inside the actor serializes new connections: fine for a spike.
                let opened = route::connect(connection, &config.known_hosts, Arc::new(NonInteractive)).await;
                match opened {
                    Ok(route) => {
                        let route = Arc::new(route);
                        kept.insert(name, Entry { route: route.clone(), last_used: Instant::now() });
                        let _ = reply.send(Ok(Lease { route, reused: false, replaced_closed }));
                    }
                    Err(error) => {
                        let _ = reply.send(Err(LeaseError::Route(error)));
                    }
                }
            }
            _ = tick.tick() => {
                // Idle, and nobody holds it (no command running on it).
                let expired: Vec<String> = kept
                    .iter()
                    .filter(|(_, e)| e.last_used.elapsed() >= idle && Arc::strong_count(&e.route) == 1)
                    .map(|(name, _)| name.clone())
                    .collect();
                for name in expired {
                    if let Some(entry) = kept.remove(&name) {
                        eprintln!("closing connection \"{name}\": idle for {idle:?}");
                        entry.route.close().await;
                    }
                }
            }
        }
    }
    for (_, entry) in kept {
        entry.route.close().await;
    }
}
