//! What crosses the approval endpoint (ADR-034), and how each side proves it holds the key.
//!
//! The app writes a new random key to a file of the personal folder when it starts. On
//! connecting, `spelaionssh mcp` sends a challenge; the app answers with its own challenge and
//! an HMAC-SHA256 of both under the key; `spelaionssh mcp` checks it before it sends anything
//! of the call, then proves the key the same way under another label. The key itself never
//! crosses the endpoint. Every frame after that is sealed: an HMAC under a key of this
//! connection alone (made from the key and both challenges) over which side sent it and its
//! body. So a frame cannot be forged by whoever reaches the endpoint, replayed from another
//! connection, or sent back to the side that wrote it; and every body names its request's id,
//! so an answer cannot stand for another request.
//!
//! Frames are lines of JSON, each at most [`MAX_FRAME`] bytes.

use std::io;
use std::path::Path;

use hmac::{Hmac, KeyInit, Mac};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroizing;

use super::{ApprovalCall, ApprovalTarget};

type HmacSha256 = Hmac<Sha256>;

/// The protocol both sides speak; another is refused. 2 names a container or a pod and the wait
/// (ADR-039): an app that speaks 1 would show a container's call as its server's.
pub(crate) const PROTOCOL: u32 = 2;
/// The longest frame read: a shell's screen and an input fit well within it.
pub(crate) const MAX_FRAME: usize = 1024 * 1024;

const KEY_BYTES: usize = 32;
const CHALLENGE_BYTES: usize = 32;

const PROOF_OF_APP: &[u8] = b"spelaionssh approval 1: the app holds the key";
const PROOF_OF_MCP: &[u8] = b"spelaionssh approval 1: spelaionssh mcp holds the key";
const SESSION: &[u8] = b"spelaionssh approval 1: this connection";
const FROM_APP: &[u8] = b"spelaionssh approval 1: from the app";
const FROM_MCP: &[u8] = b"spelaionssh approval 1: from spelaionssh mcp";

/// Why a step of the endpoint's conversation failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum WireError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("the other side closed the connection")]
    Closed,
    #[error("a frame was longer than {MAX_FRAME} bytes")]
    TooLong,
    #[error("a frame could not be read")]
    Malformed,
    #[error("the other side speaks another protocol")]
    Protocol,
    /// The app's answer to the challenge was wrong: it does not hold the key.
    #[error("the endpoint did not prove it holds the key")]
    AppDidNotProve,
    /// `spelaionssh mcp`'s answer to the challenge was wrong.
    #[error("the client did not prove it holds the key")]
    McpDidNotProve,
    /// A frame's seal was wrong: forged, replayed from another connection, or sent back.
    #[error("a frame's seal was wrong")]
    BadSeal,
}

/// The key the app writes when it starts. It prints as `***` and is wiped when dropped.
#[derive(Clone)]
pub(crate) struct Key(Zeroizing<[u8; KEY_BYTES]>);

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

impl Key {
    pub(crate) fn random() -> io::Result<Self> {
        let mut bytes = Zeroizing::new([0u8; KEY_BYTES]);
        getrandom::fill(bytes.as_mut()).map_err(|error| io::Error::other(error.to_string()))?;
        Ok(Self(bytes))
    }

    /// The key in `file`, as the app wrote it.
    pub(crate) fn read(file: &Path) -> io::Result<Self> {
        let text = Zeroizing::new(std::fs::read_to_string(file)?);
        let bytes = unhex(text.trim())
            .filter(|bytes| bytes.len() == KEY_BYTES)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a key"))?;
        let mut key = Zeroizing::new([0u8; KEY_BYTES]);
        key.copy_from_slice(&bytes);
        Ok(Self(key))
    }

    /// Writes the key to `file`, readable only by the person: a new file, written whole under
    /// a temporary name and renamed over any older one.
    pub(crate) fn write(&self, file: &Path) -> io::Result<()> {
        let parent = file.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent)?;
        let mut builder = tempfile::Builder::new();
        builder.prefix(".approval-key-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o600));
        }
        let mut scratch = builder.tempfile_in(parent)?;
        let text = Zeroizing::new(format!("{}\n", hex(self.0.as_ref())));
        io::Write::write_all(scratch.as_file_mut(), text.as_bytes())?;
        scratch.as_file().sync_all()?;
        scratch.persist(file).map_err(|error| error.error)?;
        Ok(())
    }

    /// Whether `file` still holds this key (and so the app that wrote it may remove it).
    pub(crate) fn is_in(&self, file: &Path) -> bool {
        Key::read(file).is_ok_and(|other| other.0.as_ref() == self.0.as_ref())
    }

    fn mac(&self, label: &[u8], parts: &[&[u8]]) -> HmacSha256 {
        let mut mac = <HmacSha256 as KeyInit>::new_from_slice(self.0.as_ref())
            .expect("HMAC takes a key of any length");
        mac.update(label);
        for part in parts {
            mac.update(&(part.len() as u64).to_be_bytes());
            mac.update(part);
        }
        mac
    }

    fn tag(&self, label: &[u8], parts: &[&[u8]]) -> Vec<u8> {
        self.mac(label, parts).finalize().into_bytes().to_vec()
    }

    /// Whether `tag` is this key's HMAC of `label` and `parts`, compared in constant time.
    fn verify(&self, label: &[u8], parts: &[&[u8]], tag: &[u8]) -> bool {
        self.mac(label, parts).verify_slice(tag).is_ok()
    }

    /// The key of the connection whose challenges are these.
    fn session(&self, mcp: &[u8], app: &[u8]) -> Key {
        let mut key = Zeroizing::new([0u8; KEY_BYTES]);
        key.copy_from_slice(&self.tag(SESSION, &[mcp, app]));
        Key(key)
    }
}

/// Which side wrote a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    App,
    Mcp,
}

impl Side {
    fn label(self) -> &'static [u8] {
        match self {
            Side::App => FROM_APP,
            Side::Mcp => FROM_MCP,
        }
    }
}

/// A connection both sides have proved: frames are sealed under its own key.
#[derive(Debug)]
pub(crate) struct Session {
    key: Key,
}

impl Session {
    /// `body` as a line, sealed as written by `from`.
    pub(crate) fn seal<T: Serialize>(&self, from: Side, body: &T) -> Result<String, WireError> {
        let body = serde_json::to_string(body).map_err(|_| WireError::Malformed)?;
        let mac = hex(&self.key.tag(from.label(), &[body.as_bytes()]));
        line(&Sealed { body, mac })
    }

    /// The body of `line`, which `from` must have sealed on this connection.
    pub(crate) fn open<T: DeserializeOwned>(&self, from: Side, line: &str) -> Result<T, WireError> {
        let sealed: Sealed = serde_json::from_str(line).map_err(|_| WireError::Malformed)?;
        let mac = unhex(&sealed.mac).ok_or(WireError::BadSeal)?;
        if !self
            .key
            .verify(from.label(), &[sealed.body.as_bytes()], &mac)
        {
            return Err(WireError::BadSeal);
        }
        serde_json::from_str(&sealed.body).map_err(|_| WireError::Malformed)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sealed {
    body: String,
    mac: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    protocol: u32,
    challenge: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AppProof {
    challenge: String,
    proof: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct McpProof {
    proof: String,
}

/// What `spelaionssh mcp` sends once both sides have proved the key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ToApp {
    /// May this call run?
    Request(Box<WireRequest>),
    /// The call was withdrawn (its client cancelled it, or went away): nothing will run.
    Withdraw { id: String },
}

/// One call to approve, as it crosses the endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WireRequest {
    pub(crate) id: String,
    /// Where it would run or write.
    pub(crate) target: ApprovalTarget,
    /// The agent's client, as it named itself.
    pub(crate) client: String,
    pub(crate) call: ApprovalCall,
    /// How long it waits for the answer, in milliseconds.
    pub(crate) wait_ms: u64,
}

/// What the app answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ToMcp {
    Answer {
        id: String,
        approved: bool,
    },
    /// Another call on the same server or cluster entry is waiting for the person: one at a time.
    Busy {
        id: String,
    },
    /// As many calls as may wait at once are waiting already.
    TooMany {
        id: String,
    },
}

/// `spelaionssh mcp`'s side of the proof: nothing of the call is sent before the app has proved
/// it holds `key`.
pub(crate) async fn prove_as_mcp<R, W>(
    key: &Key,
    reader: &mut R,
    writer: &mut W,
) -> Result<Session, WireError>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mine = challenge()?;
    write_line(
        writer,
        &line(&Hello {
            protocol: PROTOCOL,
            challenge: hex(&mine),
        })?,
    )
    .await?;
    let answer: AppProof = parse(&read_line(reader).await?.ok_or(WireError::Closed)?)?;
    let theirs = unhex(&answer.challenge)
        .filter(|bytes| bytes.len() == CHALLENGE_BYTES)
        .ok_or(WireError::Malformed)?;
    let proof = unhex(&answer.proof).ok_or(WireError::AppDidNotProve)?;
    if !key.verify(PROOF_OF_APP, &[&mine, &theirs], &proof) {
        return Err(WireError::AppDidNotProve);
    }
    write_line(
        writer,
        &line(&McpProof {
            proof: hex(&key.tag(PROOF_OF_MCP, &[&mine, &theirs])),
        })?,
    )
    .await?;
    Ok(Session {
        key: key.session(&mine, &theirs),
    })
}

/// The app's side of the proof: a client that does not prove `key` gets nothing further.
pub(crate) async fn prove_as_app<R, W>(
    key: &Key,
    reader: &mut R,
    writer: &mut W,
) -> Result<Session, WireError>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let hello: Hello = parse(&read_line(reader).await?.ok_or(WireError::Closed)?)?;
    if hello.protocol != PROTOCOL {
        return Err(WireError::Protocol);
    }
    let theirs = unhex(&hello.challenge)
        .filter(|bytes| bytes.len() == CHALLENGE_BYTES)
        .ok_or(WireError::Malformed)?;
    let mine = challenge()?;
    write_line(
        writer,
        &line(&AppProof {
            challenge: hex(&mine),
            proof: hex(&key.tag(PROOF_OF_APP, &[&theirs, &mine])),
        })?,
    )
    .await?;
    let answer: McpProof = parse(&read_line(reader).await?.ok_or(WireError::Closed)?)?;
    let proof = unhex(&answer.proof).ok_or(WireError::McpDidNotProve)?;
    if !key.verify(PROOF_OF_MCP, &[&theirs, &mine], &proof) {
        return Err(WireError::McpDidNotProve);
    }
    Ok(Session {
        key: key.session(&theirs, &mine),
    })
}

fn challenge() -> Result<[u8; CHALLENGE_BYTES], WireError> {
    let mut bytes = [0u8; CHALLENGE_BYTES];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(bytes)
}

/// A new request's id: 128 random bits, as hex.
pub(crate) fn new_id() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(hex(&bytes))
}

/// Whether `id` has the form of a request's id.
pub(crate) fn is_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn parse<T: DeserializeOwned>(line: &str) -> Result<T, WireError> {
    serde_json::from_str(line).map_err(|_| WireError::Malformed)
}

fn line<T: Serialize>(value: &T) -> Result<String, WireError> {
    let text = serde_json::to_string(value).map_err(|_| WireError::Malformed)?;
    if text.len() > MAX_FRAME {
        return Err(WireError::TooLong);
    }
    Ok(text)
}

/// Writes `line` and its end, and flushes.
pub(crate) async fn write_line<W: AsyncWrite + Unpin>(
    writer: &mut W,
    line: &str,
) -> Result<(), WireError> {
    if line.len() > MAX_FRAME {
        return Err(WireError::TooLong);
    }
    writer.write_all(line.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await?;
    Ok(())
}

/// The next line, without its end; `None` at the end of the stream. A line longer than
/// [`MAX_FRAME`] is refused before it is all read.
pub(crate) async fn read_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
) -> Result<Option<String>, WireError> {
    let mut bytes = Vec::new();
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return if bytes.is_empty() {
                Ok(None)
            } else {
                Err(WireError::Closed)
            };
        }
        match available.iter().position(|byte| *byte == b'\n') {
            Some(at) => {
                bytes.extend_from_slice(&available[..at]);
                reader.consume(at + 1);
                break;
            }
            None => {
                let count = available.len();
                bytes.extend_from_slice(available);
                reader.consume(count);
            }
        }
        if bytes.len() > MAX_FRAME {
            return Err(WireError::TooLong);
        }
    }
    if bytes.len() > MAX_FRAME {
        return Err(WireError::TooLong);
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| WireError::Malformed)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    text
}

pub(crate) fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    };
    text.as_bytes()
        .chunks(2)
        .map(|pair| Some(digit(pair[0])? << 4 | digit(pair[1])?))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{BufReader, duplex, split};

    async fn handshake(
        app_key: Key,
        mcp_key: Key,
    ) -> (Result<Session, WireError>, Result<Session, WireError>) {
        let (mcp_end, app_end) = duplex(64 * 1024);
        let (mcp_read, mut mcp_write) = split(mcp_end);
        let (app_read, mut app_write) = split(app_end);
        let mut mcp_read = BufReader::new(mcp_read);
        let mut app_read = BufReader::new(app_read);
        let mcp = async move { prove_as_mcp(&mcp_key, &mut mcp_read, &mut mcp_write).await };
        let app = async move { prove_as_app(&app_key, &mut app_read, &mut app_write).await };
        tokio::join!(mcp, app)
    }

    #[tokio::test]
    async fn both_sides_holding_the_key_share_a_connection_key() {
        let key = Key::random().unwrap();
        let (mcp, app) = handshake(key.clone(), key).await;
        let (mcp, app) = (mcp.unwrap(), app.unwrap());
        let sealed = mcp
            .seal(Side::Mcp, &ToApp::Withdraw { id: "a".repeat(32) })
            .unwrap();
        let opened: ToApp = app.open(Side::Mcp, &sealed).unwrap();
        assert_eq!(opened, ToApp::Withdraw { id: "a".repeat(32) });
    }

    #[tokio::test]
    async fn an_endpoint_without_the_key_is_caught_before_anything_of_the_call_is_sent() {
        let (mcp, _) = handshake(Key::random().unwrap(), Key::random().unwrap()).await;
        assert!(matches!(mcp, Err(WireError::AppDidNotProve)), "{mcp:?}");
    }

    #[tokio::test]
    async fn a_client_without_the_key_is_refused_by_the_app() {
        let key = Key::random().unwrap();
        let (mcp_end, app_end) = duplex(64 * 1024);
        let (mcp_read, mut mcp_write) = split(mcp_end);
        let (app_read, mut app_write) = split(app_end);
        let mut mcp_read = BufReader::new(mcp_read);
        let mut app_read = BufReader::new(app_read);
        let app = async move { prove_as_app(&key, &mut app_read, &mut app_write).await };
        // A client that answers the app's challenge with anything but its HMAC under the key.
        let client = async move {
            write_line(
                &mut mcp_write,
                &line(&Hello {
                    protocol: PROTOCOL,
                    challenge: hex(&[7; CHALLENGE_BYTES]),
                })
                .unwrap(),
            )
            .await
            .unwrap();
            let _ = read_line(&mut mcp_read).await.unwrap();
            write_line(
                &mut mcp_write,
                &line(&McpProof {
                    proof: hex(&[0; 32]),
                })
                .unwrap(),
            )
            .await
            .unwrap();
        };
        let (app, ()) = tokio::join!(app, client);
        assert!(matches!(app, Err(WireError::McpDidNotProve)), "{app:?}");
    }

    #[tokio::test]
    async fn a_frame_forged_replayed_from_another_connection_or_sent_back_is_refused() {
        let key = Key::random().unwrap();
        let (mcp, app) = handshake(key.clone(), key.clone()).await;
        let (mcp, app) = (mcp.unwrap(), app.unwrap());
        let answer = ToMcp::Answer {
            id: "b".repeat(32),
            approved: true,
        };
        let sealed = app.seal(Side::App, &answer).unwrap();
        assert_eq!(mcp.open::<ToMcp>(Side::App, &sealed).unwrap(), answer);
        // Sent back to the side that wrote it.
        assert!(matches!(
            app.open::<ToMcp>(Side::App, &app.seal(Side::Mcp, &answer).unwrap()),
            Err(WireError::BadSeal)
        ));
        // Its body changed and its seal kept.
        let forged = sealed.replace("true", "false");
        assert!(matches!(
            mcp.open::<ToMcp>(Side::App, &forged),
            Err(WireError::BadSeal)
        ));
        // A seal of anyone's own making.
        let made = line(&Sealed {
            body: serde_json::to_string(&answer).unwrap(),
            mac: hex(&[0; 32]),
        })
        .unwrap();
        assert!(matches!(
            mcp.open::<ToMcp>(Side::App, &made),
            Err(WireError::BadSeal)
        ));
        // The same answer, replayed on another connection of the same key.
        let (other_mcp, _other_app) = handshake(key.clone(), key).await;
        assert!(matches!(
            other_mcp.unwrap().open::<ToMcp>(Side::App, &sealed),
            Err(WireError::BadSeal)
        ));
    }

    #[tokio::test]
    async fn a_line_longer_than_the_limit_is_refused_before_it_is_all_read() {
        let long = vec![b'x'; MAX_FRAME + 2];
        let mut reader = BufReader::new(&long[..]);
        assert!(matches!(
            read_line(&mut reader).await,
            Err(WireError::TooLong)
        ));
    }

    #[test]
    fn the_key_prints_as_stars_and_its_file_reads_back() {
        let folder = spelaionssh_testing::folder();
        let file = folder.path().join("ssh").join("approval.key");
        let key = Key::random().unwrap();
        assert_eq!(format!("{key:?}"), "***");
        key.write(&file).unwrap();
        assert!(key.is_in(&file));
        assert!(!Key::random().unwrap().is_in(&file));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(file.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
    }

    #[test]
    fn ids_are_random_and_of_one_form() {
        let one = new_id().unwrap();
        assert!(is_id(&one));
        assert_ne!(one, new_id().unwrap());
        assert!(!is_id("../x"));
        assert!(!is_id(&"A".repeat(32)));
    }
}
