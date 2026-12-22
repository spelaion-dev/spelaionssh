//! One connection's reader: when it reads, when it pauses and when it lets go of its channel
//! (ADR-041). It knows nothing of SSH: where the figures come from is a [`Source`], and what it
//! is told (whether it is on, whether a pane is visible, when something was typed or printed)
//! comes through two channels.

use std::future::Future;
use std::time::{Duration, SystemTime};

use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, sleep_until, timeout};

use super::parse::{self, CpuTimes};
use super::{Figures, MemoryFigures, NoFigures, ServerFigures};

/// How often the CPU and the memory are read.
pub(super) const EVERY: Duration = Duration::from_secs(5);
/// How long after the first reading the second comes: the CPU in use is what changed between
/// two.
pub(super) const SECOND_READING: Duration = Duration::from_secs(1);
/// How often the disk's size is asked.
pub(super) const DISK_EVERY: Duration = Duration::from_secs(60);
/// How long a reading may go without an answer.
pub(super) const ANSWER: Duration = Duration::from_secs(5);
/// How long with nothing typed or printed in the visible panes before it pauses.
pub(super) const PAUSE_AFTER: Duration = Duration::from_secs(600);
/// How long after the last pane is hidden the channel is let go.
pub(super) const CLOSE_AFTER: Duration = Duration::from_secs(30);

/// What one reading answered. A part the server did not give, or that is not what it should be,
/// is `None`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Answers {
    pub(super) cpu: Option<CpuTimes>,
    pub(super) memory: Option<MemoryFigures>,
    pub(super) disk: Option<u8>,
}

/// Where the figures come from.
pub(super) trait Source: Send {
    type Open: Readings;
    /// Opens what is read, or says why there is nothing to read.
    fn open(&mut self) -> impl Future<Output = Result<Opened<Self::Open>, NoFigures>> + Send;
}

/// An open source.
pub(super) struct Opened<R> {
    /// Dropping it lets go of its channel.
    pub(super) readings: R,
    /// Says that the server's session is needed for something else.
    pub(super) wanted_back: oneshot::Receiver<()>,
}

pub(super) trait Readings: Send {
    /// Reads once, the disk too when `disk`.
    fn read(&mut self, disk: bool) -> impl Future<Output = Result<Answers, NoFigures>> + Send;
}

/// What the reader is told about its connection's panes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Told {
    /// The person turned the figures on for the server.
    pub(super) on: bool,
    /// One of its panes is visible.
    pub(super) visible: bool,
    /// When that last changed.
    pub(super) since: Instant,
    /// How many times a pane of it came into view.
    pub(super) shows: u64,
}

/// Why the reader has no channel, and so what it waits for.
#[derive(Debug, Clone, Copy)]
enum Stopped {
    /// No pane is visible, or none has been yet: until one is.
    Hidden,
    /// Nothing was typed or printed for a while: until something is.
    Paused { figures: Figures, at: SystemTime },
    /// The server cannot say. `shows` is how many times a pane had come into view then.
    NotAvailable { why: NoFigures, shows: u64 },
}

/// Why the reader leaves what it was doing whatever it was.
enum Over {
    /// The person turned the figures off.
    Off,
    /// The connection's last session is gone.
    Gone,
}

/// Runs until `told`'s sender is gone, saying each change of state with `say` (`None`: off).
pub(super) async fn run<S: Source>(
    mut source: S,
    mut told: watch::Receiver<Told>,
    mut activity: watch::Receiver<Instant>,
    say: impl Fn(Option<ServerFigures>) + Send + Sync,
) {
    let mut stopped = Stopped::Hidden;
    loop {
        // Read before `say`, never within it: what is borrowed stays locked to the end of its
        // statement, and `say` waits for a lock that `told` is written under.
        let on = told.borrow().on;
        say(on.then(|| state_of(stopped)));
        let done = async {
            may_read(stopped, &mut told, &mut activity).await?;
            reading(&mut source, &mut told, &mut activity, &say).await
        }
        .await;
        stopped = match done {
            Ok(stopped) => stopped,
            Err(Over::Gone) => return,
            Err(Over::Off) => {
                say(None);
                if told.wait_for(|told| told.on).await.is_err() {
                    return;
                }
                Stopped::Hidden
            }
        };
    }
}

fn state_of(stopped: Stopped) -> ServerFigures {
    match stopped {
        Stopped::Hidden => ServerFigures::Starting,
        Stopped::Paused { figures, at } => ServerFigures::Paused { figures, at },
        Stopped::NotAvailable { why, shows: _ } => ServerFigures::NotAvailable { why },
    }
}

/// Waits for what `stopped` waits for, asking the server nothing.
async fn may_read(
    stopped: Stopped,
    told: &mut watch::Receiver<Told>,
    activity: &mut watch::Receiver<Instant>,
) -> Result<(), Over> {
    let after = match stopped {
        Stopped::Hidden => 0,
        Stopped::Paused { .. } => {
            tokio::select! {
                biased;
                over = over(told) => return Err(over),
                again = activity.changed() => again.map_err(|_| Over::Gone)?,
            }
            0
        }
        Stopped::NotAvailable { why, shows } => match why {
            // Nothing changes that while the connection lasts.
            NoFigures::NoSftp | NoFigures::NoProc => return Err(over(told).await),
            NoFigures::NoFreeSession | NoFigures::NoAnswer => shows,
        },
    };
    let now = *told
        .wait_for(|told| !told.on || (told.visible && told.shows > after))
        .await
        .map_err(|_| Over::Gone)?;
    if now.on { Ok(()) } else { Err(Over::Off) }
}

/// Resolves when the figures are turned off or the connection's last session is gone.
async fn over(told: &mut watch::Receiver<Told>) -> Over {
    match told.wait_for(|told| !told.on).await {
        Ok(_) => Over::Off,
        Err(_) => Over::Gone,
    }
}

/// Without figures from now on: the panes shown so far have been, and only one shown later makes
/// it try again. So the session it gives back is not asked for again under who wanted it.
fn not_available(told: &watch::Receiver<Told>, why: NoFigures) -> Result<Stopped, Over> {
    let shows = told.borrow().shows;
    Ok(Stopped::NotAvailable { why, shows })
}

/// Opens the source and reads it while it has to. The channel goes when this returns.
async fn reading<S: Source>(
    source: &mut S,
    told: &mut watch::Receiver<Told>,
    activity: &mut watch::Receiver<Instant>,
    say: &(impl Fn(Option<ServerFigures>) + Send + Sync),
) -> Result<Stopped, Over> {
    let started = Instant::now();
    let opened = tokio::select! {
        biased;
        over = over(told) => return Err(over),
        opened = source.open() => opened,
    };
    let Opened {
        mut readings,
        mut wanted_back,
    } = match opened {
        Ok(opened) => opened,
        Err(why) => return not_available(told, why),
    };
    let mut next = Instant::now();
    let mut before: Option<Answers> = None;
    let mut disk: Option<(Instant, Option<u8>)> = None;
    let mut last: Option<(Figures, SystemTime)> = None;
    loop {
        let now = *told.borrow_and_update();
        if !now.on {
            return Err(Over::Off);
        }
        // Counted from what happened last: a key or output, a pane coming into view, or the
        // figures being turned on.
        let shown = started.max(now.since);
        let pauses = shown.max(*activity.borrow()) + PAUSE_AFTER;
        let due = match (now.visible, last) {
            (false, _) => now.since + CLOSE_AFTER,
            (true, Some(_)) => next.min(pauses),
            (true, None) => next,
        };
        tokio::select! {
            biased;
            _ = &mut wanted_back => return not_available(told, NoFigures::NoFreeSession),
            changed = told.changed() => {
                changed.map_err(|_| Over::Gone)?;
                continue;
            }
            () = sleep_until(due) => {}
        }
        if !now.visible {
            return Ok(Stopped::Hidden);
        }
        // What it goes on with is the next key or output after this one.
        let active = shown.max(*activity.borrow_and_update());
        if let Some((figures, at)) = last
            && Instant::now() >= active + PAUSE_AFTER
        {
            return Ok(Stopped::Paused { figures, at });
        }
        let asked = Instant::now();
        if asked < next {
            // Something was typed or printed while it waited to pause.
            continue;
        }
        let with_disk = disk.is_none_or(|(at, _)| asked - at >= DISK_EVERY);
        let answered = tokio::select! {
            biased;
            _ = &mut wanted_back => return not_available(told, NoFigures::NoFreeSession),
            over = over(told) => return Err(over),
            answered = timeout(ANSWER, readings.read(with_disk)) => answered,
        };
        let answers = match answered {
            Ok(Ok(answers)) => answers,
            Ok(Err(why)) => return not_available(told, why),
            Err(_) => return not_available(told, NoFigures::NoAnswer),
        };
        if answers.cpu.is_none() && answers.memory.is_none() {
            return not_available(told, NoFigures::NoProc);
        }
        if with_disk {
            disk = Some((asked, answers.disk));
        }
        next = asked
            + match before {
                None => SECOND_READING,
                Some(_) => EVERY,
            };
        if let Some(before) = before {
            let figures = Figures {
                cpu_percent: before
                    .cpu
                    .zip(answers.cpu)
                    .and_then(|(before, now)| parse::cpu_percent(before, now)),
                memory: answers.memory,
                disk_percent: disk.and_then(|(_, disk)| disk),
            };
            last = Some((figures, SystemTime::now()));
            say(Some(ServerFigures::Reading { figures }));
        }
        before = Some(answers);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    use super::*;

    /// What the stand-in server does, and what it was asked.
    #[derive(Default)]
    struct Server {
        /// Every opening that is not `Ok`, in order; then it opens.
        refuses: VecDeque<NoFigures>,
        opened: usize,
        /// How many channels are held now.
        held: usize,
        /// When each reading came, and whether it asked for the disk.
        read: Vec<(Instant, bool)>,
        /// What each reading answers, in order; then a CPU that is half busy, some memory and a
        /// disk.
        answers: VecDeque<Result<Answers, NoFigures>>,
        /// From now on a reading is never answered.
        silent: bool,
        want_back: Option<oneshot::Sender<()>>,
    }

    #[derive(Clone, Default)]
    struct Standin(Arc<Mutex<Server>>);

    struct OpenStandin {
        server: Standin,
        ticks: u64,
    }

    impl Drop for OpenStandin {
        fn drop(&mut self) {
            self.server.0.lock().unwrap().held -= 1;
        }
    }

    const MEMORY: MemoryFigures = MemoryFigures {
        used: 5 << 30,
        total: 16 << 30,
    };

    impl Source for Standin {
        type Open = OpenStandin;

        async fn open(&mut self) -> Result<Opened<OpenStandin>, NoFigures> {
            let mut server = self.0.lock().unwrap();
            if let Some(why) = server.refuses.pop_front() {
                return Err(why);
            }
            server.opened += 1;
            server.held += 1;
            let (want, wanted_back) = oneshot::channel();
            server.want_back = Some(want);
            Ok(Opened {
                readings: OpenStandin {
                    server: self.clone(),
                    ticks: 0,
                },
                wanted_back,
            })
        }
    }

    impl Readings for OpenStandin {
        async fn read(&mut self, disk: bool) -> Result<Answers, NoFigures> {
            let (silent, answer) = {
                let mut server = self.server.0.lock().unwrap();
                server.read.push((Instant::now(), disk));
                (server.silent, server.answers.pop_front())
            };
            if silent {
                std::future::pending::<()>().await;
            }
            self.ticks += 1;
            let line = format!("cpu {0} 0 0 {0}\n", self.ticks * 100);
            answer.unwrap_or(Ok(Answers {
                cpu: parse::cpu_times(line.as_bytes()),
                memory: Some(MEMORY),
                disk: disk.then_some(62),
            }))
        }
    }

    /// A reader on a stand-in, and what drives it.
    struct Bench {
        server: Standin,
        told: watch::Sender<Told>,
        activity: watch::Sender<Instant>,
        said: Arc<Mutex<Vec<Option<ServerFigures>>>>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Bench {
        fn start(on: bool, server: Server) -> Self {
            let server = Standin(Arc::new(Mutex::new(server)));
            let now = Instant::now();
            let (told, hears) = watch::channel(Told {
                on,
                visible: false,
                since: now,
                shows: 0,
            });
            let (activity, active) = watch::channel(now);
            let said = Arc::new(Mutex::new(Vec::new()));
            let says = said.clone();
            let task = tokio::spawn(run(server.clone(), hears, active, move |state| {
                says.lock().unwrap().push(state);
            }));
            Self {
                server,
                told,
                activity,
                said,
                task,
            }
        }

        /// On, with a pane in view, and its first figures there.
        async fn reading() -> Self {
            let bench = Self::start(true, Server::default());
            bench.show();
            seconds(2).await;
            assert!(matches!(bench.state(), Some(ServerFigures::Reading { .. })));
            bench
        }

        fn show(&self) {
            self.told.send_modify(|told| {
                told.visible = true;
                told.since = Instant::now();
                told.shows += 1;
            });
        }

        fn hide(&self) {
            self.told.send_modify(|told| {
                told.visible = false;
                told.since = Instant::now();
            });
        }

        fn turn(&self, on: bool) {
            self.told.send_modify(|told| told.on = on);
        }

        fn type_a_key(&self) {
            self.activity.send_replace(Instant::now());
        }

        fn state(&self) -> Option<ServerFigures> {
            *self.said.lock().unwrap().last().unwrap_or(&None)
        }

        fn asked(&self) -> usize {
            self.server.0.lock().unwrap().read.len()
        }

        fn opened(&self) -> usize {
            self.server.0.lock().unwrap().opened
        }

        fn held(&self) -> usize {
            self.server.0.lock().unwrap().held
        }

        fn figures(&self) -> Figures {
            match self.state() {
                Some(ServerFigures::Reading { figures }) => figures,
                other => panic!("not reading: {other:?}"),
            }
        }
    }

    /// Time passes, and everything due in it happens.
    async fn seconds(seconds: u64) {
        for _ in 0..seconds * 4 {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// What it says takes the lock its connection's sessions tell it things under
    /// (`Panes`), so it says nothing while it reads what it was told: a session that joined
    /// just then waited for the reader, and the reader for the session, for good.
    #[tokio::test]
    async fn what_it_was_told_can_change_while_it_says_something() {
        let (told, hears) = watch::channel(Told {
            on: true,
            visible: false,
            since: Instant::now(),
            shows: 0,
        });
        let (_activity, active) = watch::channel(Instant::now());
        let told = Arc::new(told);
        let (done, mut changed) = tokio::sync::mpsc::unbounded_channel();
        let say = move |_| {
            let (told, (now, soon)) = (told.clone(), std::sync::mpsc::channel());
            std::thread::spawn(move || {
                told.send_if_modified(|_| false);
                let _ = now.send(());
            });
            let _ = done.send(soon.recv_timeout(Duration::from_secs(5)).is_ok());
        };
        let reader = tokio::spawn(run(Standin::default(), hears, active, say));
        assert_eq!(changed.recv().await, Some(true));
        reader.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn off_it_asks_for_nothing_and_says_nothing() {
        let bench = Bench::start(false, Server::default());
        bench.show();
        bench.type_a_key();
        seconds(60).await;
        assert_eq!((bench.opened(), bench.asked()), (0, 0));
        assert_eq!(bench.state(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_asked_while_no_pane_is_visible() {
        let bench = Bench::start(true, Server::default());
        bench.type_a_key();
        seconds(60).await;
        assert_eq!((bench.opened(), bench.asked()), (0, 0));
        assert_eq!(bench.state(), Some(ServerFigures::Starting));
    }

    #[tokio::test(start_paused = true)]
    async fn the_figures_come_with_the_second_reading_a_second_later() {
        let bench = Bench::start(true, Server::default());
        bench.show();
        tokio::time::sleep(Duration::from_millis(900)).await;
        assert_eq!(bench.asked(), 1);
        assert_eq!(bench.state(), Some(ServerFigures::Starting));
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(bench.asked(), 2);
        assert_eq!(
            bench.figures(),
            Figures {
                cpu_percent: Some(50),
                memory: Some(MEMORY),
                disk_percent: Some(62),
            }
        );
    }

    #[tokio::test(start_paused = true)]
    async fn it_reads_every_five_seconds_and_the_disk_once_a_minute() {
        let bench = Bench::reading().await;
        for _ in 0..6 {
            bench.type_a_key();
            seconds(20).await;
        }
        let read = bench.server.0.lock().unwrap().read.clone();
        for pair in read[1..].windows(2) {
            assert_eq!(pair[1].0 - pair[0].0, EVERY);
        }
        let disks: Vec<Instant> = read
            .iter()
            .filter(|(_, disk)| *disk)
            .map(|(at, _)| *at)
            .collect();
        assert_eq!(disks.len(), 3, "in two minutes");
        assert!(disks.windows(2).all(|pair| pair[1] - pair[0] >= DISK_EVERY));
        // Between two, the last one stays shown.
        assert_eq!(bench.figures().disk_percent, Some(62));
        assert_eq!(bench.opened(), 1, "one channel for all of it");
    }

    #[tokio::test(start_paused = true)]
    async fn hidden_it_asks_for_nothing_and_lets_go_of_its_channel_after_thirty_seconds() {
        let bench = Bench::reading().await;
        let asked = bench.asked();
        bench.hide();
        seconds(29).await;
        assert_eq!((bench.asked(), bench.held()), (asked, 1));
        seconds(2).await;
        assert_eq!((bench.asked(), bench.held()), (asked, 0));
        seconds(600).await;
        assert_eq!((bench.asked(), bench.opened()), (asked, 1));
        // In view again: another channel, and two readings before the figures.
        bench.show();
        seconds(2).await;
        assert_eq!((bench.opened(), bench.asked()), (2, asked + 2));
        bench.figures();
    }

    #[tokio::test(start_paused = true)]
    async fn hidden_for_a_moment_it_goes_on_with_the_same_channel() {
        let bench = Bench::reading().await;
        bench.hide();
        seconds(20).await;
        let asked = bench.asked();
        bench.show();
        seconds(1).await;
        assert_eq!(bench.asked(), asked + 1, "what was due is read at once");
        assert_eq!((bench.opened(), bench.held()), (1, 1));
    }

    #[tokio::test(start_paused = true)]
    async fn with_nothing_typed_or_printed_it_pauses_and_a_key_makes_it_go_on() {
        let bench = Bench::reading().await;
        seconds(300).await;
        bench.type_a_key();
        seconds(599).await;
        let shown = bench.figures();
        seconds(2).await;
        let Some(ServerFigures::Paused { figures, .. }) = bench.state() else {
            panic!("not paused: {:?}", bench.state());
        };
        assert_eq!(figures, shown, "the last figures stay");
        assert_eq!(bench.held(), 0, "the channel goes at once");
        let asked = bench.asked();
        seconds(3600).await;
        assert_eq!((bench.asked(), bench.opened()), (asked, 1));
        // Hidden and in view again: still nothing typed or printed.
        bench.hide();
        seconds(60).await;
        bench.show();
        seconds(60).await;
        assert_eq!(bench.asked(), asked);
        assert!(matches!(bench.state(), Some(ServerFigures::Paused { .. })));
        bench.type_a_key();
        seconds(2).await;
        assert_eq!((bench.asked(), bench.opened()), (asked + 2, 2));
        bench.figures();
    }

    /// A pane that comes into view after hours is looked at now: it does not count as ten
    /// minutes with nothing printed.
    #[tokio::test(start_paused = true)]
    async fn the_ten_minutes_count_from_when_a_pane_came_into_view_and_it_was_turned_on() {
        let bench = Bench::start(false, Server::default());
        seconds(7200).await;
        bench.show();
        seconds(7200).await;
        bench.turn(true);
        seconds(500).await;
        bench.figures();
        seconds(110).await;
        assert!(matches!(bench.state(), Some(ServerFigures::Paused { .. })));
    }

    #[tokio::test(start_paused = true)]
    async fn a_reading_with_no_answer_ends_it_and_no_other_is_sent_meanwhile() {
        let bench = Bench::reading().await;
        bench.server.0.lock().unwrap().silent = true;
        let asked = bench.asked();
        seconds(5).await;
        assert_eq!(bench.asked(), asked + 1);
        seconds(5).await;
        assert_eq!(
            bench.state(),
            Some(ServerFigures::NotAvailable {
                why: NoFigures::NoAnswer
            })
        );
        assert_eq!((bench.asked(), bench.held()), (asked + 1, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn refused_a_session_it_tries_again_only_when_a_pane_is_next_shown() {
        let bench = Bench::start(
            true,
            Server {
                refuses: VecDeque::from([NoFigures::NoFreeSession]),
                ..Server::default()
            },
        );
        let none = Some(ServerFigures::NotAvailable {
            why: NoFigures::NoFreeSession,
        });
        bench.show();
        seconds(3600).await;
        bench.type_a_key();
        seconds(60).await;
        assert_eq!((bench.state(), bench.opened()), (none, 0));
        bench.hide();
        seconds(60).await;
        assert_eq!((bench.state(), bench.opened()), (none, 0));
        bench.show();
        seconds(2).await;
        bench.figures();
    }

    /// What the server has not got it will not have later on the same connection: it is asked
    /// once.
    #[tokio::test(start_paused = true)]
    async fn a_server_without_sftp_or_proc_is_asked_once() {
        for why in [NoFigures::NoSftp, NoFigures::NoProc] {
            let bench = Bench::start(
                true,
                Server {
                    refuses: VecDeque::from([why]),
                    ..Server::default()
                },
            );
            bench.show();
            seconds(5).await;
            bench.hide();
            seconds(60).await;
            bench.show();
            seconds(60).await;
            assert_eq!(bench.state(), Some(ServerFigures::NotAvailable { why }));
            assert_eq!(bench.opened(), 0);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn wanted_back_it_lets_go_at_once_even_in_the_middle_of_a_reading() {
        for silent in [false, true] {
            let bench = Bench::reading().await;
            bench.server.0.lock().unwrap().silent = silent;
            seconds(5).await;
            let want = bench.server.0.lock().unwrap().want_back.take();
            want.expect("open").send(()).expect("still held");
            tokio::time::sleep(Duration::from_millis(1)).await;
            assert_eq!(bench.held(), 0);
            assert_eq!(
                bench.state(),
                Some(ServerFigures::NotAvailable {
                    why: NoFigures::NoFreeSession
                })
            );
            let asked = bench.asked();
            seconds(600).await;
            assert_eq!((bench.asked(), bench.opened()), (asked, 1));
        }
    }

    /// The panes that came into view while it read have been shown already: the session it gave
    /// back is not asked for again until another one is.
    #[tokio::test(start_paused = true)]
    async fn once_it_lets_go_only_a_pane_shown_later_makes_it_try_again() {
        for wanted_back in [true, false] {
            let bench = Bench::reading().await;
            bench.show();
            bench.show();
            seconds(5).await;
            if wanted_back {
                let want = bench.server.0.lock().unwrap().want_back.take();
                want.expect("open").send(()).expect("still held");
            } else {
                bench.server.0.lock().unwrap().silent = true;
            }
            seconds(60).await;
            assert_eq!(bench.opened(), 1, "wanted back: {wanted_back}");
            assert!(matches!(
                bench.state(),
                Some(ServerFigures::NotAvailable { .. })
            ));
            bench.server.0.lock().unwrap().silent = false;
            bench.show();
            seconds(2).await;
            assert_eq!(bench.opened(), 2);
            bench.figures();
        }
    }

    #[tokio::test(start_paused = true)]
    async fn turned_off_it_lets_go_at_once_and_on_again_it_starts_again() {
        let bench = Bench::reading().await;
        bench.turn(false);
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!((bench.state(), bench.held()), (None, 0));
        let asked = bench.asked();
        seconds(60).await;
        assert_eq!(bench.asked(), asked);
        bench.turn(true);
        seconds(2).await;
        bench.figures();
    }

    #[tokio::test(start_paused = true)]
    async fn with_its_last_session_gone_it_ends_and_lets_go() {
        let bench = Bench::reading().await;
        let server = bench.server.clone();
        drop(bench.told);
        bench.task.await.expect("it ends");
        assert_eq!(server.0.lock().unwrap().held, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn what_is_missing_is_left_out_and_the_rest_is_shown() {
        let only_memory = Answers {
            memory: Some(MEMORY),
            ..Answers::default()
        };
        let bench = Bench::start(
            true,
            Server {
                answers: VecDeque::from([Ok(only_memory), Ok(only_memory)]),
                ..Server::default()
            },
        );
        bench.show();
        seconds(2).await;
        assert_eq!(
            bench.figures(),
            Figures {
                cpu_percent: None,
                memory: Some(MEMORY),
                disk_percent: None,
            }
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_reading_that_fails_says_why() {
        let bench = Bench::start(
            true,
            Server {
                answers: VecDeque::from([Err(NoFigures::NoProc)]),
                ..Server::default()
            },
        );
        bench.show();
        seconds(2).await;
        assert_eq!(
            bench.state(),
            Some(ServerFigures::NotAvailable {
                why: NoFigures::NoProc
            })
        );
        assert_eq!((bench.asked(), bench.held()), (1, 0));
    }

    /// The disk alone says nothing of a Linux server's load.
    #[tokio::test(start_paused = true)]
    async fn with_neither_the_cpu_nor_the_memory_there_are_no_figures() {
        let only_disk = Answers {
            disk: Some(62),
            ..Answers::default()
        };
        let bench = Bench::start(
            true,
            Server {
                answers: VecDeque::from([Ok(only_disk)]),
                ..Server::default()
            },
        );
        bench.show();
        seconds(2).await;
        assert_eq!(
            bench.state(),
            Some(ServerFigures::NotAvailable {
                why: NoFigures::NoProc
            })
        );
        assert_eq!((bench.asked(), bench.held()), (1, 0));
    }
}
