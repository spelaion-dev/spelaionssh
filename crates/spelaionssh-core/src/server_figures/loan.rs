//! The session channel a connection lends its figures (ADR-041), and how it is had back.
//!
//! The figures take a session of the connection only while nothing else needs it. When the
//! server refuses one more for a terminal, a transfer or a check of the session's own, the
//! figures' channel is taken back and the server asked again, before anybody is asked about a
//! second connection (ADR-021).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use spelaion_transport::{Connection, SessionChannel, TransportError};
use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, sleep, timeout};

/// How long the figures' channel is given to go once it is wanted back: only this machine's
/// work.
const GOES_WITHIN: Duration = Duration::from_secs(2);
/// How long after the channel went the server may still count it: it does until the program
/// that served it ends.
const STILL_COUNTED: Duration = Duration::from_secs(2);
/// When the server is asked again once the channel went, each after the one before.
const ASKED_AGAIN: [Duration; 6] = [
    Duration::ZERO,
    Duration::from_millis(50),
    Duration::from_millis(100),
    Duration::from_millis(200),
    Duration::from_millis(400),
    Duration::from_millis(800),
];

/// What one connection has lent its figures. Cloning it gives another handle to the same one.
#[derive(Clone, Default)]
pub(crate) struct Loan(Arc<Mutex<Lending>>);

#[derive(Default)]
struct Lending {
    /// The last loan, still out or not.
    last: Option<OnLoan>,
    /// How many wait for the figures' session now: nothing is lent under them.
    waiting: usize,
}

struct OnLoan {
    /// Says that the channel is wanted back; `None` once said.
    back: Option<oneshot::Sender<()>>,
    /// When the channel went, or the one before when they were refused this one. Its sender
    /// gone without saying it, there was none.
    gone: watch::Receiver<Option<Instant>>,
}

/// The figures' side of a loan.
pub(crate) struct Borrowed {
    /// Resolves when the channel is wanted back.
    pub(crate) wanted_back: oneshot::Receiver<()>,
    /// Goes with the channel, after it.
    pub(crate) held: Holding,
}

/// Dropping it says that the figures' channel is gone, if they had one.
pub(crate) struct Holding {
    gone: watch::Sender<Option<Instant>>,
    had: bool,
    /// When the one before went.
    before: Option<Instant>,
}

impl Holding {
    /// The server gave them the channel.
    pub(crate) fn opened(&mut self) {
        self.had = true;
    }
}

impl Drop for Holding {
    fn drop(&mut self) {
        let went = if self.had {
            Some(Instant::now())
        } else {
            self.before
        };
        self.gone.send_replace(went);
    }
}

/// While it lasts, somebody waits for the figures' session.
struct Waiting(Loan);

impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.lending().waiting -= 1;
    }
}

impl Loan {
    /// The figures may ask the server for a channel: said before they do, so that whoever is
    /// refused meanwhile waits for it. `None` while somebody already waits for what they had.
    pub(crate) fn lend(&self) -> Option<Borrowed> {
        let mut lending = self.lending();
        if lending.waiting > 0 {
            return None;
        }
        let before = lending.last.as_ref().and_then(|last| *last.gone.borrow());
        let (back, wanted_back) = oneshot::channel();
        let (held, gone) = watch::channel(None);
        lending.last = Some(OnLoan {
            back: Some(back),
            gone,
        });
        Some(Borrowed {
            wanted_back,
            held: Holding {
                gone: held,
                had: false,
                before,
            },
        })
    }

    fn wait(&self) -> Waiting {
        self.lending().waiting += 1;
        Waiting(self.clone())
    }

    /// Takes the figures' channel back and waits for it to go. Whether asking the server again
    /// may get its session: they had one, now or a moment ago.
    async fn take_back(&self) -> bool {
        let (back, mut gone) = match self.lending().last.as_mut() {
            Some(lent) => (lent.back.take(), lent.gone.clone()),
            None => return false,
        };
        if let Some(back) = back {
            // Its reader may have let go of it already.
            let _ = back.send(());
        }
        // An error is the sender gone, which says when first.
        let went = timeout(GOES_WITHIN, gone.wait_for(Option::is_some))
            .await
            .is_ok();
        let at = *gone.borrow();
        went && at.is_some_and(|at| at.elapsed() < STILL_COUNTED)
    }

    fn lending(&self) -> MutexGuard<'_, Lending> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One more session on `connection` with what its figures had, once the server refused it.
    /// `None` when they had nothing, or it is refused all the same.
    pub(crate) async fn instead(&self, connection: &Connection) -> Option<SessionChannel> {
        let _waiting = self.wait();
        if !self.take_back().await {
            return None;
        }
        for wait in ASKED_AGAIN {
            sleep(wait).await;
            match connection.open_session().await {
                Ok(channel) => return Some(channel),
                Err(TransportError::SessionRefused { .. }) => {}
                Err(_) => return None,
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The figures asked for a channel and have it.
    fn lent(loan: &Loan) -> Borrowed {
        let mut borrowed = loan.lend().expect("nobody waits");
        borrowed.held.opened();
        borrowed
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_lent_while_somebody_waits() {
        let loan = Loan::default();
        let (one, other) = (loan.wait(), loan.wait());
        assert!(loan.lend().is_none());
        drop(one);
        assert!(loan.lend().is_none());
        drop(other);
        assert!(loan.lend().is_some());
    }

    /// The figures were asking the server when somebody else was refused: they may be who has
    /// the session. Refused too, they had none, and nobody waits for it.
    #[tokio::test(start_paused = true)]
    async fn a_channel_being_opened_is_waited_for_and_one_refused_is_not() {
        for opens in [true, false] {
            let loan = Loan::default();
            let mut borrowed = loan.lend().expect("nobody waits");
            let figures = tokio::spawn(async move {
                sleep(Duration::from_millis(200)).await;
                if opens {
                    borrowed.held.opened();
                    borrowed.wanted_back.await.expect("told");
                }
            });
            let before = Instant::now();
            assert_eq!(loan.take_back().await, opens);
            assert_eq!(before.elapsed(), Duration::from_millis(200));
            figures.await.unwrap();
        }
    }

    /// The one that went just now is still counted, though they were refused another since.
    #[tokio::test(start_paused = true)]
    async fn a_refused_one_does_not_hide_the_one_before() {
        let loan = Loan::default();
        drop(lent(&loan));
        drop(loan.lend());
        assert!(loan.take_back().await);
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_lent_is_nothing_to_have_back() {
        assert!(!Loan::default().take_back().await);
    }

    #[tokio::test(start_paused = true)]
    async fn it_is_told_and_waited_for() {
        let loan = Loan::default();
        let Borrowed { wanted_back, held } = lent(&loan);
        let figures = tokio::spawn(async move {
            wanted_back.await.expect("told");
            sleep(Duration::from_millis(300)).await;
            drop(held);
        });
        let before = Instant::now();
        assert!(loan.take_back().await);
        assert_eq!(before.elapsed(), Duration::from_millis(300));
        figures.await.unwrap();
    }

    /// The server counts a channel a moment longer than this side: the figures that closed by
    /// themselves just now still explain a refusal, and those of an hour ago do not.
    #[tokio::test(start_paused = true)]
    async fn a_channel_that_went_just_now_counts_and_an_old_one_does_not() {
        let loan = Loan::default();
        drop(lent(&loan));
        sleep(Duration::from_secs(1)).await;
        assert!(loan.take_back().await);
        sleep(Duration::from_secs(3600)).await;
        assert!(!loan.take_back().await);
        // Lent again after that, it is had back again.
        let Borrowed { wanted_back, held } = lent(&loan);
        tokio::spawn(async move {
            let _ = wanted_back.await;
            drop(held);
        });
        assert!(loan.take_back().await);
    }

    #[tokio::test(start_paused = true)]
    async fn a_channel_that_does_not_go_holds_nobody_for_long() {
        let loan = Loan::default();
        let borrowed = lent(&loan);
        let before = Instant::now();
        assert!(!loan.take_back().await);
        assert_eq!(before.elapsed(), GOES_WITHIN);
        drop(borrowed);
    }
}
