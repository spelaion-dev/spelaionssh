//! One shell with a PTY on a real SSH server (the container in `ssh-server/`). Only what the
//! experiment needs: one TCP connection, one channel, a password (or a key file, for the
//! macOS runner's own sshd), and any host key accepted, since the server is one started for
//! the run.
//!
//! Every connection this process opens is counted in `CONNECTS`: the experiment's first claim
//! is that moving a view never makes another one.

use russh::client;
use russh::ChannelMsg;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc;

/// TCP connections opened to an SSH server by this process, ever.
pub static CONNECTS: AtomicU64 = AtomicU64::new(0);

struct AcceptAnyHostKey;

impl client::Handler for AcceptAnyHostKey {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _server_public_key: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(true)
    }
}

/// What the session's actor sends to the shell.
pub enum ShellMsg {
    /// Bytes typed into it.
    Data(Vec<u8>),
    /// The PTY's new size, in columns and rows.
    Size(u16, u16),
}

pub struct Shell {
    pub output: mpsc::Receiver<Vec<u8>>,
    pub control: mpsc::UnboundedSender<ShellMsg>,
    /// This side's address of the one TCP connection.
    pub local_addr: String,
}

pub async fn open_shell(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
    key_file: Option<&str>,
    cols: u16,
    rows: u16,
) -> Result<Shell, String> {
    let stream = tokio::net::TcpStream::connect((host, port))
        .await
        .map_err(|e| format!("connect: {e}"))?;
    CONNECTS.fetch_add(1, Ordering::SeqCst);
    let local_addr = stream
        .local_addr()
        .map(|a| a.to_string())
        .unwrap_or_default();
    stream.set_nodelay(true).ok();
    let config = client::Config::default();
    let mut session = client::connect_stream(Arc::new(config), stream, AcceptAnyHostKey)
        .await
        .map_err(|e| format!("handshake: {e}"))?;
    let auth = match key_file {
        Some(path) => {
            let key = russh::keys::load_secret_key(path, None)
                .map_err(|e| format!("read the key {path}: {e}"))?;
            let hash = session
                .best_supported_rsa_hash()
                .await
                .ok()
                .flatten()
                .flatten();
            let key = russh::keys::PrivateKeyWithHashAlg::new(Arc::new(key), hash);
            session.authenticate_publickey(user, key).await
        }
        None => session.authenticate_password(user, password).await,
    }
    .map_err(|e| format!("authenticate: {e}"))?;
    if !auth.success() {
        return Err("the server refused the credentials".into());
    }
    let channel = session
        .channel_open_session()
        .await
        .map_err(|e| format!("open channel: {e}"))?;
    channel
        .request_pty(true, "xterm-256color", cols.into(), rows.into(), 0, 0, &[])
        .await
        .map_err(|e| format!("request pty: {e}"))?;
    channel
        .request_shell(true)
        .await
        .map_err(|e| format!("request shell: {e}"))?;

    let (mut reader, writer) = channel.split();
    let (output_tx, output_rx) = mpsc::channel::<Vec<u8>>(64);
    let (control_tx, mut control_rx) = mpsc::unbounded_channel::<ShellMsg>();

    tauri::async_runtime::spawn(async move {
        // The connection lives as long as its shell is read.
        let _session = session;
        while let Some(message) = reader.wait().await {
            let data = match message {
                ChannelMsg::Data { data } => data,
                ChannelMsg::ExtendedData { data, .. } => data,
                _ => continue,
            };
            if output_tx.send(data.to_vec()).await.is_err() {
                break;
            }
        }
    });
    tauri::async_runtime::spawn(async move {
        while let Some(message) = control_rx.recv().await {
            let sent = match message {
                ShellMsg::Data(bytes) => writer.data(&bytes[..]).await,
                ShellMsg::Size(cols, rows) => {
                    writer.window_change(cols.into(), rows.into(), 0, 0).await
                }
            };
            if sent.is_err() {
                break;
            }
        }
    });
    Ok(Shell {
        output: output_rx,
        control: control_tx,
        local_addr,
    })
}
