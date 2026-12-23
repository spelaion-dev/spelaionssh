//! `spelaionssh mcp`'s side of approval in the app (ADR-034): one connection per request, the
//! key proved both ways before anything of the call is sent, then the answer, a withdrawal or
//! the end of the wait. Anything but an approval bound to this request's id, sealed on this
//! connection, while the request is still open, runs nothing.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{BufReader, split};

use super::endpoint::{EndpointAddress, connect, key_file, no_room};
use super::wire::{self, Key, Side, ToApp, ToMcp, WireError, WireRequest};
use super::{ApprovalLimits, NotApproved};

/// Ends when the agent's client gives up on a call: it cancels it, or closes the server's
/// input (ADR-034). The adapter makes one per call; a call nobody can withdraw takes
/// [`Withdrawal::never`].
pub struct Withdrawal {
    when: Option<Pin<Box<dyn Future<Output = ()> + Send>>>,
    withdrawn: bool,
}

impl std::fmt::Debug for Withdrawal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Withdrawal")
            .field("withdrawn", &self.withdrawn)
            .finish_non_exhaustive()
    }
}

impl Withdrawal {
    /// Withdrawn once `when` ends.
    pub fn when(when: impl Future<Output = ()> + Send + 'static) -> Self {
        Self {
            when: Some(Box::pin(when)),
            withdrawn: false,
        }
    }

    /// Never withdrawn.
    pub fn never() -> Self {
        Self {
            when: None,
            withdrawn: false,
        }
    }

    /// Waits until the call is withdrawn; forever for one that never is.
    pub(crate) async fn wait(&mut self) {
        std::future::poll_fn(|context| self.poll_withdrawn(context)).await;
    }

    /// Whether the call has been withdrawn by now, without waiting.
    pub(crate) fn now(&mut self) -> bool {
        let mut context = Context::from_waker(std::task::Waker::noop());
        self.poll_withdrawn(&mut context).is_ready()
    }

    fn poll_withdrawn(&mut self, context: &mut Context<'_>) -> Poll<()> {
        if self.withdrawn {
            return Poll::Ready(());
        }
        match self.when.as_mut() {
            None => Poll::Pending,
            Some(when) => match when.as_mut().poll(context) {
                Poll::Ready(()) => {
                    self.withdrawn = true;
                    self.when = None;
                    Poll::Ready(())
                }
                Poll::Pending => Poll::Pending,
            },
        }
    }
}

/// Asks the app of the personal folder `personal` whether `request` may run, and waits for the
/// person, at most `limits.answer_within`. `Ok` only for the person's approval of this very
/// request, while it is still open.
pub(crate) async fn ask(
    personal: &Path,
    request: WireRequest,
    limits: ApprovalLimits,
    withdrawal: &mut Withdrawal,
) -> Result<(), NotApproved> {
    if withdrawal.now() {
        return Err(NotApproved::Withdrawn);
    }
    // No key: no app runs for this folder (it removes its key when it quits).
    let key = Key::read(&key_file(personal)).map_err(|_| NotApproved::NoApp)?;
    let address = EndpointAddress::of(personal);
    // Something holds the endpoint and gives no sign in time: the app is there, and busy.
    let stream = tokio::time::timeout(limits.connect_within, connect(&address))
        .await
        .map_err(|_| NotApproved::AppTooSlow)?
        .map_err(|error| {
            if no_room(&error) {
                NotApproved::AppTooSlow
            } else {
                NotApproved::NoApp
            }
        })?;
    let (reader, mut writer) = split(stream);
    let mut reader = BufReader::new(reader);
    let session = tokio::time::timeout(
        limits.connect_within,
        wire::prove_as_mcp(&key, &mut reader, &mut writer),
    )
    .await
    .map_err(|_| NotApproved::AppTooSlow)?
    .map_err(|error| match error {
        WireError::AppDidNotProve => NotApproved::Unproven,
        WireError::Io(_)
        | WireError::Closed
        | WireError::TooLong
        | WireError::Malformed
        | WireError::Protocol
        | WireError::McpDidNotProve
        | WireError::BadSeal => NotApproved::NoApp,
    })?;
    let id = request.id.clone();
    let line = session
        .seal(Side::Mcp, &ToApp::Request(Box::new(request)))
        .map_err(|error| match error {
            WireError::TooLong => NotApproved::TooLong,
            WireError::Io(_)
            | WireError::Closed
            | WireError::Malformed
            | WireError::Protocol
            | WireError::AppDidNotProve
            | WireError::McpDidNotProve
            | WireError::BadSeal => NotApproved::AppClosed,
        })?;
    wire::write_line(&mut writer, &line)
        .await
        .map_err(|_| NotApproved::AppClosed)?;
    let deadline = tokio::time::sleep(limits.answer_within);
    tokio::pin!(deadline);
    let ended = tokio::select! {
        // A withdrawal that comes with an answer wins: the request must still be open when
        // the approval arrives.
        biased;
        () = withdrawal.wait() => Err(NotApproved::Withdrawn),
        () = &mut deadline => Err(NotApproved::TimedOut),
        line = wire::read_line(&mut reader) => match line {
            Ok(Some(line)) => match session.open::<ToMcp>(Side::App, &line) {
                Ok(ToMcp::Answer { id: answered, approved }) if answered == id => {
                    if approved { Ok(()) } else { Err(NotApproved::Refused) }
                }
                Ok(ToMcp::Busy { id: busy }) if busy == id => Err(NotApproved::Waiting),
                Ok(ToMcp::TooMany { id: full }) if full == id => Err(NotApproved::TooManyWaiting),
                Ok(ToMcp::Answer { .. } | ToMcp::Busy { .. } | ToMcp::TooMany { .. }) => {
                    Err(NotApproved::Untrusted)
                }
                Err(_) => Err(NotApproved::Untrusted),
            },
            Ok(None) | Err(_) => Err(NotApproved::AppClosed),
        },
    };
    match ended {
        // Approved, and not withdrawn in the meantime.
        Ok(()) if !withdrawal.now() => Ok(()),
        Ok(()) => Err(NotApproved::Withdrawn),
        Err(why @ (NotApproved::Withdrawn | NotApproved::TimedOut)) => {
            // The app closes its question; whatever is answered now runs nothing.
            if let Ok(line) = session.seal(Side::Mcp, &ToApp::Withdraw { id }) {
                let _ = tokio::time::timeout(
                    Duration::from_secs(1),
                    wire::write_line(&mut writer, &line),
                )
                .await;
            }
            Err(why)
        }
        Err(why) => Err(why),
    }
}
