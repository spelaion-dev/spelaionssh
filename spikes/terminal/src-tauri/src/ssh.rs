//! The second source of bytes: a shell with a PTY on a real SSH server (the container in
//! `ssh-server/`). Only what the experiment needs: one connection, one channel, a password,
//! and any host key accepted, since the server is a container started for the run.
//!
//! Output goes into a bounded queue. When the page falls behind, the pump stops taking from
//! that queue, this task stops reading the channel, russh's own per-channel buffer fills
//! (`channel_buffer_size` messages) and it stops reading the socket: the server blocks in
//! `write`. Typed bytes travel on their own task, so a key still leaves during a flood.

use russh::client;
use russh::ChannelMsg;
use std::sync::Arc;
use tokio::sync::mpsc;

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

pub async fn open_shell(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
    command: Option<String>,
    cols: u32,
    rows: u32,
) -> Result<(mpsc::Receiver<Vec<u8>>, mpsc::UnboundedSender<Vec<u8>>), String> {
    let config = client::Config { nodelay: true, ..Default::default() };
    let mut session = client::connect(Arc::new(config), (host, port), AcceptAnyHostKey)
        .await
        .map_err(|e| format!("connect: {e}"))?;
    let auth = session
        .authenticate_password(user, password)
        .await
        .map_err(|e| format!("authenticate: {e}"))?;
    if !auth.success() {
        return Err("the server refused the password".into());
    }
    let channel = session
        .channel_open_session()
        .await
        .map_err(|e| format!("open channel: {e}"))?;
    channel
        .request_pty(true, "xterm-256color", cols, rows, 0, 0, &[])
        .await
        .map_err(|e| format!("request pty: {e}"))?;
    channel
        .request_shell(true)
        .await
        .map_err(|e| format!("request shell: {e}"))?;

    let (mut reader, writer) = channel.split();
    let (output_tx, output_rx) = mpsc::channel::<Vec<u8>>(8);
    let (input_tx, mut input_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    if let Some(command) = command {
        let _ = input_tx.send(format!("{command}\n").into_bytes());
    }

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
        while let Some(bytes) = input_rx.recv().await {
            if writer.data(&bytes[..]).await.is_err() {
                break;
            }
        }
    });
    Ok((output_rx, input_tx))
}
