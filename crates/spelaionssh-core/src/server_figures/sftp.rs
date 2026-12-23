//! Where the figures come from (ADR-041): `/proc/stat`, `/proc/meminfo` and the size of `/`, over
//! an SFTP channel of a connection that is up. No command is run, no other path is read, and
//! nothing a server sends is kept but the numbers [`parse`] finds.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::{Config, RawSftpSession};
use russh_sftp::extensions::STATVFS;
use russh_sftp::protocol::{FileAttributes, OpenFlags, SftpHandle};
use spelaion_transport::{HopProblem, TransportError};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::oneshot;
use tokio::time::timeout;

use super::NoFigures;
use super::loan::Borrowed;
use super::parse::{self, MOST_BYTES};
use super::reader::{ANSWER, Answers, Opened, Readings, Source};
use crate::routes::{FiguresDoor, Lent};

/// The CPU's times since the server started.
const STAT: &str = "/proc/stat";
/// The memory it has and what a program could still have of it.
const MEMINFO: &str = "/proc/meminfo";
/// The disk asked about: the one `/` is on, and no other.
const ROOT: &str = "/";
/// The largest answer taken: what is read, with room for the packet around it. More ends the
/// channel.
const MOST_PACKET: u32 = 16 * 1024;

/// The server's connection, as the reader's source.
pub(super) struct Server {
    pub(super) door: FiguresDoor,
    /// Its file says to use SCP: SFTP is not tried.
    pub(super) no_sftp: bool,
}

impl Source for Server {
    type Open = Sftp;

    async fn open(&mut self) -> Result<Opened<Sftp>, NoFigures> {
        if self.no_sftp {
            return Err(NoFigures::NoSftp);
        }
        // Not timed: the route may be waiting for the person's answer to something else.
        let Lent {
            mut channel,
            borrowed: Borrowed { wanted_back, held },
        } = self.door.channel().await?;
        let started = async {
            channel
                .subsystem("sftp")
                .await
                .map_err(|error| without_sftp(&error))?;
            let stream = channel.into_stream().map_err(|_| NoFigures::NoAnswer)?;
            Sftp::start(stream, held).await
        };
        let mut wanted_back = wanted_back;
        let readings = tokio::select! {
            biased;
            _ = &mut wanted_back => return Err(NoFigures::NoFreeSession),
            started = timeout(ANSWER, started) => started.unwrap_or(Err(NoFigures::NoAnswer))?,
        };
        Ok(Opened {
            readings,
            wanted_back,
        })
    }
}

/// Why SFTP did not start on a channel.
fn without_sftp(error: &TransportError) -> NoFigures {
    match error {
        TransportError::Hop {
            problem: HopProblem::Refused { .. },
            ..
        } => NoFigures::NoSftp,
        // It did not say: the connection went, or the answer did not come.
        _ => NoFigures::NoAnswer,
    }
}

/// An SFTP session with the two files open. Its channel goes with it.
pub(super) struct Sftp {
    raw: RawSftpSession,
    /// The files' handles; `None` for one that did not open.
    stat: Option<SftpHandle>,
    meminfo: Option<SftpHandle>,
    /// The server says it can tell the size of a file system.
    says_sizes: bool,
    /// Dropped with the session: whatever the server was not taking goes too.
    _cut: oneshot::Sender<()>,
}

impl Sftp {
    /// Starts SFTP on `stream`, whose subsystem the server accepted, and opens the files.
    /// `held` goes once the stream has.
    async fn start<S, H>(stream: S, held: H) -> Result<Self, NoFigures>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
        H: Unpin + Send + 'static,
    {
        let (stream, cut) = cut_short(stream, held);
        let raw = RawSftpSession::new_with_config(
            stream,
            Config {
                max_packet_len: MOST_PACKET,
                ..Config::default()
            },
        );
        let version = raw.init().await.map_err(|_| NoFigures::NoSftp)?;
        let (stat, meminfo) = tokio::join!(file(&raw, STAT), file(&raw, MEMINFO));
        let (stat, meminfo) = (stat?, meminfo?);
        if stat.is_none() && meminfo.is_none() {
            return Err(NoFigures::NoProc);
        }
        Ok(Self {
            raw,
            stat,
            meminfo,
            says_sizes: version.extensions.contains_key(STATVFS),
            _cut: cut,
        })
    }

    /// The first bytes of an open file; `None` when it is not there or cannot be read.
    async fn beginning(&self, file: Option<&SftpHandle>) -> Result<Option<Vec<u8>>, NoFigures> {
        let Some(file) = file else { return Ok(None) };
        let most = u32::try_from(MOST_BYTES).unwrap_or(u32::MAX);
        given(
            self.raw
                .read(file.clone(), 0, most)
                .await
                .map(|data| data.data),
        )
    }

    async fn disk(&self, wanted: bool) -> Option<u8> {
        if !(wanted && self.says_sizes) {
            return None;
        }
        let size = self.raw.statvfs(ROOT.to_owned()).await.ok()?;
        parse::disk_percent(&size)
    }
}

/// `path` open for reading; `None` when the server has it not, or does not let it be read.
async fn file(raw: &RawSftpSession, path: &str) -> Result<Option<SftpHandle>, NoFigures> {
    let opened = raw.open(path.to_owned(), OpenFlags::READ, FileAttributes::empty());
    given(opened.await.map(|handle| handle.handle))
}

/// What the server gave; `None` when it answered that it cannot. Anything else is a session that
/// is of no more use.
fn given<T>(answer: Result<T, SftpError>) -> Result<Option<T>, NoFigures> {
    match answer {
        Ok(given) => Ok(Some(given)),
        Err(SftpError::Status(_)) => Ok(None),
        Err(
            SftpError::IO(_)
            | SftpError::Timeout
            | SftpError::Limited(_)
            | SftpError::UnexpectedPacket
            | SftpError::UnexpectedBehavior(_),
        ) => Err(NoFigures::NoAnswer),
    }
}

impl Readings for Sftp {
    async fn read(&mut self, disk: bool) -> Result<Answers, NoFigures> {
        let (stat, meminfo, disk) = tokio::join!(
            self.beginning(self.stat.as_ref()),
            self.beginning(self.meminfo.as_ref()),
            self.disk(disk),
        );
        Ok(Answers {
            cpu: stat?.as_deref().and_then(parse::cpu_times),
            memory: meminfo?.as_deref().and_then(parse::memory),
            disk,
        })
    }
}

/// `stream` with `held`, which goes after it; both go when the other half does.
fn cut_short<S, H>(stream: S, held: H) -> (CutShort<S, H>, oneshot::Sender<()>) {
    let (keep, cut) = oneshot::channel();
    (
        CutShort {
            stream,
            cut,
            _held: held,
        },
        keep,
    )
}

/// A stream whose writes fail once its [`cut_short`]'s sender is dropped, even one the server
/// is not taking: the SFTP client then lets go of it.
struct CutShort<S, H> {
    stream: S,
    cut: oneshot::Receiver<()>,
    /// Dropped after the stream.
    _held: H,
}

impl<S: AsyncRead + Unpin, H: Unpin> AsyncRead for CutShort<S, H> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl<S, H> CutShort<S, H> {
    /// Fails once it is cut; until then, wakes the writer when it is.
    fn uncut(&mut self, cx: &mut Context<'_>) -> std::io::Result<()> {
        match Pin::new(&mut self.cut).poll(cx) {
            Poll::Ready(_) => Err(std::io::ErrorKind::BrokenPipe.into()),
            Poll::Pending => Ok(()),
        }
    }
}

impl<S: AsyncWrite + Unpin, H: Unpin> AsyncWrite for CutShort<S, H> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        self.uncut(cx)?;
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        self.uncut(cx)?;
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        self.uncut(cx)?;
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

/// Against servers written here, each packet by hand: an ordinary one, and hostile ones.
#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex};

    use super::super::MemoryFigures;
    use super::*;
    use spelaion_transport::ChannelRequest;

    const INIT: u8 = 1;
    const OPEN: u8 = 3;
    const READ: u8 = 5;
    const EXTENDED: u8 = 200;

    /// One request: its type and what follows it.
    type Request = (u8, Vec<u8>);

    async fn request(server: &mut DuplexStream) -> Option<Request> {
        let len = server.read_u32().await.ok()?;
        let mut packet = vec![0; len as usize];
        server.read_exact(&mut packet).await.ok()?;
        let kind = packet.remove(0);
        Some((kind, packet))
    }

    fn string(bytes: &[u8]) -> Vec<u8> {
        let mut out = u32::try_from(bytes.len()).unwrap().to_be_bytes().to_vec();
        out.extend(bytes);
        out
    }

    fn packet(kind: u8, parts: &[&[u8]]) -> Vec<u8> {
        let mut body = vec![kind];
        for part in parts {
            body.extend(*part);
        }
        string(&body)
    }

    fn version(extension: bool) -> Vec<u8> {
        let mut parts = 3u32.to_be_bytes().to_vec();
        if extension {
            parts.extend(string(b"statvfs@openssh.com"));
            parts.extend(string(b"2"));
        }
        packet(2, &[&parts])
    }

    fn status(id: &[u8], code: u32) -> Vec<u8> {
        let message = b"\x1b[31mno\x07";
        packet(
            101,
            &[id, &code.to_be_bytes(), &string(message), &string(b"")],
        )
    }

    fn data(id: &[u8], bytes: &[u8]) -> Vec<u8> {
        packet(103, &[id, &string(bytes)])
    }

    /// A file system of 1000 blocks, 400 free, 350 of them for anybody: 64 %.
    fn sizes(id: &[u8]) -> Vec<u8> {
        let numbers: Vec<u8> = [4096u64, 4096, 1000, 400, 350, 10, 5, 5, 1, 0, 255]
            .iter()
            .flat_map(|number| number.to_be_bytes())
            .collect();
        packet(201, &[id, &numbers])
    }

    /// What a server that behaves answers. The files' handles are `s` and `m`.
    fn linux((kind, body): &Request) -> Vec<u8> {
        if *kind == INIT {
            return version(true);
        }
        let (id, rest) = body.split_at(4);
        match *kind {
            OPEN if rest.starts_with(&string(b"/proc/stat")) => packet(102, &[id, &string(b"s")]),
            OPEN if rest.starts_with(&string(b"/proc/meminfo")) => {
                packet(102, &[id, &string(b"m")])
            }
            READ if rest.starts_with(&string(b"s")) => data(id, b"cpu 30 0 10 60\ncpu0 1 1 1 1\n"),
            READ => data(
                id,
                b"MemTotal: 1000 kB\nMemFree: 1 kB\nMemAvailable: 400 kB\n",
            ),
            EXTENDED => sizes(id),
            other => panic!("asked for something else: {other}"),
        }
    }

    /// Answers every request with `answer`; what was asked is in the list.
    fn serve(
        answer: impl Fn(&Request) -> Option<Vec<u8>> + Send + 'static,
    ) -> (DuplexStream, Arc<Mutex<Vec<Request>>>) {
        let (client, mut server) = duplex(64 * 1024);
        let asked = Arc::new(Mutex::new(Vec::new()));
        let list = asked.clone();
        tokio::spawn(async move {
            while let Some(request) = request(&mut server).await {
                let answer = answer(&request);
                list.lock().unwrap().push(request);
                if let Some(answer) = answer
                    && server.write_all(&answer).await.is_err()
                {
                    return;
                }
            }
        });
        (client, asked)
    }

    const MEMORY: MemoryFigures = MemoryFigures {
        used: 600 * 1024,
        total: 1000 * 1024,
    };

    /// "It has no SFTP" is for good, and only the server's own refusal says so.
    #[test]
    fn only_a_refusal_says_that_there_is_no_sftp() {
        let (hop, host) = (0, "web".to_owned());
        let refused = TransportError::Hop {
            hop,
            host: host.clone(),
            problem: HopProblem::Refused {
                request: ChannelRequest::Subsystem {
                    name: "sftp".to_owned(),
                },
            },
        };
        assert_eq!(without_sftp(&refused), NoFigures::NoSftp);
        let late = TransportError::Timeout {
            hop,
            host,
            after: ANSWER,
        };
        assert_eq!(without_sftp(&late), NoFigures::NoAnswer);
    }

    #[tokio::test(start_paused = true)]
    async fn it_opens_two_files_once_and_reads_them_again_from_the_start() {
        let (stream, asked) = serve(|request| Some(linux(request)));
        let mut sftp = Sftp::start(stream, ()).await.expect("it starts");
        let first = sftp.read(true).await.expect("an answer");
        assert_eq!(first.cpu, parse::cpu_times(b"cpu 30 0 10 60\n"));
        assert_eq!((first.memory, first.disk), (Some(MEMORY), Some(64)));
        let second = sftp.read(false).await.expect("an answer");
        assert_eq!((second.memory, second.disk), (Some(MEMORY), None));

        let asked = asked.lock().unwrap();
        let of = |kind| asked.iter().filter(|(asked, _)| *asked == kind).count();
        assert_eq!((of(OPEN), of(READ), of(EXTENDED)), (2, 4, 1));
        for (_, body) in asked.iter().filter(|(kind, _)| *kind == OPEN) {
            let flags = &body[body.len() - 8..body.len() - 4];
            assert_eq!(flags, 1u32.to_be_bytes(), "for reading only");
        }
        for (_, body) in asked.iter().filter(|(kind, _)| *kind == READ) {
            let (offset, len) = body[body.len() - 12..].split_at(8);
            assert_eq!(offset, 0u64.to_be_bytes());
            assert_eq!(len, 4096u32.to_be_bytes(), "at most 4 KB");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_server_that_cannot_say_its_disk_is_not_asked() {
        let (stream, asked) = serve(|request| match request.0 {
            INIT => Some(version(false)),
            _ => Some(linux(request)),
        });
        let mut sftp = Sftp::start(stream, ()).await.expect("it starts");
        let answers = sftp.read(true).await.expect("an answer");
        assert_eq!((answers.memory, answers.disk), (Some(MEMORY), None));
        assert!(
            asked
                .lock()
                .unwrap()
                .iter()
                .all(|(kind, _)| *kind != EXTENDED)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn one_file_missing_leaves_the_other() {
        let (stream, _) = serve(|request| match request {
            (OPEN, body) if body[4..].starts_with(&string(b"/proc/stat")) => {
                Some(status(&body[..4], 2))
            }
            request => Some(linux(request)),
        });
        let mut sftp = Sftp::start(stream, ()).await.expect("it starts");
        let answers = sftp.read(true).await.expect("an answer");
        assert_eq!(
            (answers.cpu, answers.memory, answers.disk),
            (None, Some(MEMORY), Some(64))
        );
    }

    /// Windows, a BSD, or an account kept in a folder of its own.
    #[tokio::test(start_paused = true)]
    async fn without_proc_there_is_nothing_to_read() {
        let (stream, _) = serve(|request| match request {
            (OPEN, body) => Some(status(&body[..4], 2)),
            request => Some(linux(request)),
        });
        assert_eq!(Sftp::start(stream, ()).await.err(), Some(NoFigures::NoProc));
    }

    #[tokio::test(start_paused = true)]
    async fn a_file_that_opens_and_cannot_be_read_gives_nothing() {
        let (stream, _) = serve(|request| match request {
            (READ, body) => Some(status(&body[..4], 3)),
            request => Some(linux(request)),
        });
        let mut sftp = Sftp::start(stream, ()).await.expect("it starts");
        let answers = sftp.read(false).await.expect("an answer");
        assert_eq!(answers, Answers::default());
    }

    /// Escape sequences, a file with no end, numbers that are not: nothing comes out but
    /// "nothing".
    #[tokio::test(start_paused = true)]
    async fn what_a_hostile_server_writes_gives_nothing() {
        let texts: [&[u8]; 4] = [
            b"cpu \x1b]0;owned\x07 1 2 3 4\n",
            &[b'9'; 12 * 1024],
            b"MemTotal: -1 kB\nMemAvailable: \xff\xfe kB\n",
            b"",
        ];
        for text in texts {
            let (stream, _) = serve(move |request| match request {
                (READ, body) => Some(data(&body[..4], text)),
                request => Some(linux(request)),
            });
            let mut sftp = Sftp::start(stream, ()).await.expect("it starts");
            let answers = sftp.read(false).await.expect("an answer");
            assert_eq!(answers, Answers::default());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_answer_larger_than_asked_ends_the_channel() {
        let (stream, _) = serve(|request| match request {
            (READ, body) => Some(data(&body[..4], &[b'c'; 64 * 1024])),
            request => Some(linux(request)),
        });
        let mut sftp = Sftp::start(stream, ()).await.expect("it starts");
        assert_eq!(sftp.read(false).await, Err(NoFigures::NoAnswer));
    }

    #[tokio::test(start_paused = true)]
    async fn a_server_that_talks_no_sftp_or_closes_has_none() {
        let (stream, _) = serve(|_| Some(b"This account is not available.\r\n".to_vec()));
        assert_eq!(Sftp::start(stream, ()).await.err(), Some(NoFigures::NoSftp));
        let (client, server) = duplex(1024);
        drop(server);
        assert_eq!(Sftp::start(client, ()).await.err(), Some(NoFigures::NoSftp));
    }

    #[tokio::test(start_paused = true)]
    async fn a_server_that_says_nothing_is_not_waited_for() {
        let (stream, asked) = serve(|_| None);
        assert!(timeout(ANSWER, Sftp::start(stream, ())).await.is_err());
        assert_eq!(asked.lock().unwrap().len(), 1, "and nothing more is sent");
    }

    /// A server that takes nothing more (its window is full) cannot keep the channel: it goes
    /// when the reader lets go of it.
    #[tokio::test(start_paused = true)]
    async fn a_server_that_takes_nothing_cannot_hold_the_channel() {
        // Not even the first packet fits, and nobody reads.
        let (client, mut server) = duplex(2);
        let (held, gone) = oneshot::channel::<()>();
        assert!(timeout(ANSWER, Sftp::start(client, held)).await.is_err());
        timeout(Duration::from_secs(1), gone)
            .await
            .expect("the stream is gone")
            .expect_err("nothing is sent");
        let mut rest = Vec::new();
        server.read_to_end(&mut rest).await.expect("read");
        assert_eq!(rest.len(), 2);
    }
}
