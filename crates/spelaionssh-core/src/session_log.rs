//! The session log (TERM-8): a session's output written to a file, in the folder and with the
//! name the person's settings give (`SessionLog`, from the configuration). Only what the server
//! sends is written: what the person types never is, so a password typed at a prompt is not in
//! the file. The file is opened, and appended to, by a thread of its own, so a slow disk never
//! holds the session's actor.

use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

use spelaionssh_config::{LogFormat, SessionLog};

/// How long written output may wait in memory before it is on disk.
const FLUSH_AFTER: Duration = Duration::from_millis(500);

/// One life of a session's log: its file, and the output on its way there.
pub(crate) struct LogFile {
    format: LogFormat,
    text: TextOf,
    sender: Sender<Vec<u8>>,
}

impl LogFile {
    /// Starts writing the log of a session of the server `name` at `host`, to a file named
    /// with today's date and the time now. `failed` is told, once, why the file cannot be
    /// written; nothing more is written then.
    pub(crate) fn start(
        log: &SessionLog,
        name: &str,
        host: &str,
        failed: impl FnOnce(String) + Send + 'static,
    ) -> LogFile {
        let now = jiff::ZonedDateTime::now();
        let file = log.file(
            name,
            host,
            &now.strftime("%Y-%m-%d").to_string(),
            &now.strftime("%H-%M-%S").to_string(),
        );
        let (sender, receiver) = mpsc::channel::<Vec<u8>>();
        let path = file;
        // A thread that cannot start leaves the log unwritten, and nothing else depends on it.
        let _ = std::thread::Builder::new()
            .name("session-log".into())
            .spawn(move || {
                if let Err(error) = write_all(&path, &receiver) {
                    failed(format!(
                        "the session's log could not be written to {}: {error}",
                        path.display()
                    ));
                }
            });
        LogFile {
            format: log.format,
            text: TextOf::default(),
            sender,
        }
    }

    /// Output from the server: `raw` as it came, `decoded` in UTF-8. The text form writes what
    /// a terminal shows of it, the raw form the bytes.
    pub(crate) fn output(&mut self, raw: &[u8], decoded: &[u8]) {
        let bytes = match self.format {
            LogFormat::Raw => raw.to_vec(),
            LogFormat::Text => self.text.of(decoded).into_bytes(),
        };
        if !bytes.is_empty() {
            // The writer has stopped only after a failure, already told.
            let _ = self.sender.send(bytes);
        }
    }
}

/// Writes what arrives to the end of `path`, creating it and its folder, until the session's
/// life ends (the sender is dropped). Flushed whenever output pauses.
fn write_all(path: &Path, receiver: &mpsc::Receiver<Vec<u8>>) -> std::io::Result<()> {
    // Nothing is created before the first output: a session that never connects leaves no file.
    let first = match receiver.recv() {
        Ok(bytes) => bytes,
        Err(_) => return Ok(()),
    };
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut out = BufWriter::new(OpenOptions::new().create(true).append(true).open(path)?);
    out.write_all(&first)?;
    loop {
        match receiver.recv_timeout(FLUSH_AFTER) {
            Ok(bytes) => out.write_all(&bytes)?,
            Err(RecvTimeoutError::Timeout) => out.flush()?,
            Err(RecvTimeoutError::Disconnected) => return out.flush(),
        }
    }
}

/// The text a terminal shows of output, as it arrives: its characters, tabs and line breaks,
/// without control sequences. A sequence cut between two pieces of output is still read whole.
#[derive(Default)]
struct TextOf {
    parser: vte::Parser,
}

impl TextOf {
    fn of(&mut self, bytes: &[u8]) -> String {
        let mut text = Collect::default();
        self.parser.advance(&mut text, bytes);
        text.out
    }
}

#[derive(Default)]
struct Collect {
    out: String,
}

impl vte::Perform for Collect {
    fn print(&mut self, c: char) {
        self.out.push(c);
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            b'\n' => self.out.push('\n'),
            b'\t' => self.out.push('\t'),
            // A backspace takes back the character before it on the line, as the screen does.
            0x08 if self.out.chars().last().is_some_and(|c| c != '\n') => {
                self.out.pop();
            }
            // A carriage return alone is the start of the same line: `\r\n` is one line break.
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_form_keeps_what_a_terminal_shows() {
        let mut text = TextOf::default();
        assert_eq!(
            text.of(b"\x1b[1;32mgreen\x1b[0m and \x1b]0;title\x07plain\r\n"),
            "green and plain\n"
        );
        // A sequence cut between two pieces of output.
        assert_eq!(text.of(b"a\x1b[3"), "a");
        assert_eq!(text.of(b"1mb\tc\n"), "b\tc\n");
        // UTF-8 cut in two, and a backspace.
        let snowman = "\u{2603}".as_bytes();
        assert_eq!(text.of(&snowman[..1]), "");
        assert_eq!(text.of(&snowman[1..]), "\u{2603}");
        assert_eq!(text.of(b"ab\x08c"), "ac");
    }

    #[test]
    fn output_lands_in_the_file_only_once_there_is_some() {
        let folder = spelaionssh_testing::folder();
        let log = SessionLog {
            directory: folder.path().join("logs"),
            file_name: "{name}.log".into(),
            format: LogFormat::Text,
        };
        let (told, failures) = mpsc::channel();
        // A session that writes nothing leaves no file.
        let quiet = LogFile::start(&log, "quiet", "h", {
            let told = told.clone();
            move |message| told.send(message).unwrap()
        });
        let quiet_file = folder.path().join("logs").join("quiet.log");
        drop(quiet);
        let mut log_file = LogFile::start(&log, "web", "h", move |message| {
            told.send(message).unwrap();
        });
        log_file.output(b"\x1b[1mhello\x1b[0m\r\n", b"\x1b[1mhello\x1b[0m\r\n");
        let file = folder.path().join("logs").join("web.log");
        drop(log_file);
        let wait = std::time::Instant::now();
        while fs::read_to_string(&file).unwrap_or_default() != "hello\n" {
            assert!(wait.elapsed() < Duration::from_secs(5), "{file:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!quiet_file.exists());
        assert!(failures.try_recv().is_err());
    }
}
