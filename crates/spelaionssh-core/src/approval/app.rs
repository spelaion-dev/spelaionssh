//! The app's side of approval in the app (ADR-034): it opens the endpoint while it runs,
//! writes the key, and turns each proved request into a question for the person. It decides
//! nothing about a call: `spelaionssh mcp`'s core checks, waits, audits and runs. The app only
//! shows the question and carries the person's answer back.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::io::{BufReader, split};
use tokio::sync::{mpsc, oneshot, watch};

use super::endpoint::{EndpointAddress, EndpointError, Listener, Stream, key_file};
use super::wire::{self, Key, Side, ToApp, ToMcp, WireError};
use super::{ApprovalAnswer, ApprovalId, ApprovalRequest, MOST_WAITING};

/// How long a client has to prove the key and send its request.
const OPENING: Duration = Duration::from_secs(10);
/// A request still open after this is dropped: `spelaionssh mcp` gives up before, after the ten
/// minutes `approval_wait_seconds` may say at most.
pub(super) const LONGEST_OPEN: Duration = Duration::from_secs(11 * 60);

/// What the app is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalNotice {
    /// A call waits for the person.
    Asked(Box<ApprovalRequest>),
    /// A question is over: the app closes it.
    Ended { id: ApprovalId, why: ApprovalEnded },
}

/// Why a question is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalEnded {
    /// The person answered.
    Answered(ApprovalAnswer),
    /// The agent's client withdrew the call, or `spelaionssh mcp` stopped waiting (its time
    /// passed): whatever is answered now runs nothing.
    Withdrawn,
    /// `spelaionssh mcp` went away.
    Gone,
}

/// The person's answer came for a question that is not open any more.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("that call is not waiting for an answer any more")]
pub struct NotWaiting;

struct Open {
    request: ApprovalRequest,
    reply: oneshot::Sender<ApprovalAnswer>,
}

struct Shared {
    open: Mutex<BTreeMap<ApprovalId, Open>>,
    notices: mpsc::UnboundedSender<ApprovalNotice>,
    /// Turns true when the endpoint closes: every connection ends with it.
    closed: watch::Sender<bool>,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<ApprovalId, Open>> {
        self.open
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Closes `id` if it is still open, telling the app why.
    fn end(&self, id: &ApprovalId, why: ApprovalEnded) {
        if self.lock().remove(id).is_some() {
            let _ = self.notices.send(ApprovalNotice::Ended {
                id: id.clone(),
                why,
            });
        }
    }
}

/// The endpoint the app holds while it runs. Dropped (the app quits), it stops listening and
/// removes its key, so no `spelaionssh mcp` finds an app that is not there.
pub struct ApprovalEndpoint {
    shared: Arc<Shared>,
    address: EndpointAddress,
    key: Key,
    key_file: PathBuf,
    task: tokio::task::JoinHandle<()>,
}

impl std::fmt::Debug for ApprovalEndpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApprovalEndpoint")
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

/// What the app reads: every question and its end, in order.
pub type ApprovalNotices = mpsc::UnboundedReceiver<ApprovalNotice>;

impl ApprovalEndpoint {
    /// Opens the endpoint of the personal folder `personal` and writes a new key for it. Refused
    /// with [`EndpointError::Taken`] when another program holds its name: then no key is
    /// written, so the one of whoever holds it stays. Must run inside a Tokio runtime.
    pub fn open(personal: &Path) -> Result<(Self, ApprovalNotices), EndpointError> {
        let address = EndpointAddress::of(personal);
        let listener = Listener::bind(&address)?;
        let key = Key::random().map_err(|source| EndpointError::Key {
            file: key_file(personal),
            source,
        })?;
        let file = key_file(personal);
        key.write(&file).map_err(|source| EndpointError::Key {
            file: file.clone(),
            source,
        })?;
        let (notices, receiver) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            open: Mutex::new(BTreeMap::new()),
            notices,
            closed: watch::Sender::new(false),
        });
        let task = tokio::spawn(listen(listener, key.clone(), shared.clone()));
        Ok((
            Self {
                shared,
                address,
                key,
                key_file: file,
                task,
            },
            receiver,
        ))
    }

    /// Where it listens.
    pub fn address(&self) -> &EndpointAddress {
        &self.address
    }

    /// The questions open now, the oldest first by id: what a window that opens shows.
    pub fn waiting(&self) -> Vec<ApprovalRequest> {
        self.shared
            .lock()
            .values()
            .map(|open| open.request.clone())
            .collect()
    }

    /// Carries the person's answer to `id` back. Refused when the question is over (withdrawn,
    /// gone, already answered): nothing is sent then.
    pub fn answer(&self, id: &ApprovalId, answer: ApprovalAnswer) -> Result<(), NotWaiting> {
        let open = self.shared.lock().remove(id).ok_or(NotWaiting)?;
        let _ = self.shared.notices.send(ApprovalNotice::Ended {
            id: id.clone(),
            why: ApprovalEnded::Answered(answer),
        });
        open.reply.send(answer).map_err(|_| NotWaiting)
    }
}

impl Drop for ApprovalEndpoint {
    fn drop(&mut self) {
        self.task.abort();
        // Every connection ends: whatever waits on this app is told it closed.
        self.shared.closed.send_replace(true);
        // Only its own key: another app of the folder may have written one since.
        if self.key.is_in(&self.key_file) {
            let _ = std::fs::remove_file(&self.key_file);
        }
    }
}

async fn listen(mut listener: Listener, key: Key, shared: Arc<Shared>) {
    loop {
        match listener.accept().await {
            Ok(stream) => {
                tokio::spawn(serve(stream, key.clone(), shared.clone()));
            }
            // A client that failed to connect: wait a moment, and listen on.
            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
}

/// One connection: the proof, one request, then its answer, its withdrawal or its end.
async fn serve(stream: Stream, key: Key, shared: Arc<Shared>) {
    let mut closed = shared.closed.subscribe();
    tokio::select! {
        () = converse(stream, key, &shared) => {}
        _ = closed.wait_for(|closed| *closed) => {}
    }
}

async fn converse(stream: Stream, key: Key, shared: &Shared) {
    let (reader, mut writer) = split(stream);
    let mut reader = BufReader::new(reader);
    let opened = tokio::time::timeout(OPENING, async {
        let session = wire::prove_as_app(&key, &mut reader, &mut writer).await?;
        let line = wire::read_line(&mut reader)
            .await?
            .ok_or(WireError::Closed)?;
        let body: ToApp = session.open(Side::Mcp, &line)?;
        Ok::<_, WireError>((session, body))
    })
    .await;
    // A client that did not prove the key, sent something unsealed or too slowly: closed, and
    // the app is told nothing.
    let Ok(Ok((session, ToApp::Request(request)))) = opened else {
        return;
    };
    if !wire::is_id(&request.id) {
        return;
    }
    let id = ApprovalId(request.id.clone());
    let (reply, answered) = oneshot::channel();
    let asked = ApprovalRequest {
        id: id.clone(),
        target: request.target,
        client: request.client,
        call: request.call,
        until: Instant::now() + Duration::from_millis(request.wait_ms).min(LONGEST_OPEN),
    };
    // One question at a time per server and per cluster entry, and so many in all, across every
    // `spelaionssh mcp`: counted and opened under one lock.
    let refused = {
        let mut open = shared.lock();
        let place = asked.target.one_at_a_time();
        if open.contains_key(&id)
            || open
                .values()
                .any(|other| other.request.target.one_at_a_time() == place)
        {
            Some(ToMcp::Busy { id: id.0.clone() })
        } else if open.len() >= MOST_WAITING {
            Some(ToMcp::TooMany { id: id.0.clone() })
        } else {
            open.insert(
                id.clone(),
                Open {
                    request: asked.clone(),
                    reply,
                },
            );
            None
        }
    };
    if let Some(refused) = refused {
        if let Ok(line) = session.seal(Side::App, &refused) {
            let _ = wire::write_line(&mut writer, &line).await;
        }
        return;
    }
    let _ = shared.notices.send(ApprovalNotice::Asked(Box::new(asked)));
    let ended = tokio::select! {
        answer = answered => match answer {
            Ok(answer) => {
                let body = ToMcp::Answer {
                    id: id.0.clone(),
                    approved: matches!(answer, ApprovalAnswer::Approve),
                };
                if let Ok(line) = session.seal(Side::App, &body) {
                    let _ = wire::write_line(&mut writer, &line).await;
                }
                None
            }
            Err(_) => Some(ApprovalEnded::Gone),
        },
        why = withdrawn(&mut reader, &session, &id) => Some(why),
        () = tokio::time::sleep(LONGEST_OPEN) => Some(ApprovalEnded::Gone),
    };
    if let Some(why) = ended {
        shared.end(&id, why);
    }
}

/// Waits until the client withdraws `id` or goes away. Any other frame, or one not sealed on
/// this connection, counts as going away.
async fn withdrawn<R>(reader: &mut R, session: &wire::Session, id: &ApprovalId) -> ApprovalEnded
where
    R: tokio::io::AsyncBufRead + Unpin,
{
    match wire::read_line(reader).await {
        Ok(Some(line)) => match session.open::<ToApp>(Side::Mcp, &line) {
            Ok(ToApp::Withdraw { id: withdrawn }) if withdrawn == id.0 => ApprovalEnded::Withdrawn,
            Ok(ToApp::Withdraw { .. } | ToApp::Request(_)) | Err(_) => ApprovalEnded::Gone,
        },
        Ok(None) | Err(_) => ApprovalEnded::Gone,
    }
}
