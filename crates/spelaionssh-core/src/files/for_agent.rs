//! File reads for the agent API. The caller also sets a deadline around opening the route
//! and consuming the response. File and directory limits are enforced as data arrives.

use super::*;
use tokio::io::AsyncReadExt;

const MAX_LINE: usize = 8192;

fn problem(path: &RemotePath, message: impl Into<String>) -> FilesError {
    FilesError::Failed {
        path: path.display(),
        message: message.into(),
    }
}

fn check_size(path: &RemotePath, size: u64, limit: u64) -> Result<(), FilesError> {
    if size > limit {
        return Err(problem(
            path,
            format!("{size} bytes, more than the {limit} an agent may read at once"),
        ));
    }
    Ok(())
}

async fn read_bounded(
    reader: impl tokio::io::AsyncRead + Unpin,
    limit: u64,
) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .await?;
    Ok(bytes)
}

#[derive(Default)]
struct Lines {
    pending: Vec<u8>,
    entries: Vec<Entry>,
}

impl Lines {
    /// Returns true on the first valid entry beyond the limit. The current SSH packet
    /// can contain several lines or just a fragment of one.
    fn consume(
        &mut self,
        data: &[u8],
        limit: usize,
        path: &RemotePath,
    ) -> Result<bool, FilesError> {
        for &byte in data {
            if byte == b'\n' {
                if let Some((metadata, name)) = parse_stat(&self.pending) {
                    if self.entries.len() >= limit {
                        return Ok(true);
                    }
                    self.entries.push(Entry { name, metadata });
                }
                self.pending.clear();
            } else {
                if self.pending.len() >= MAX_LINE {
                    return Err(problem(path, "a listing entry is too long"));
                }
                self.pending.push(byte);
            }
        }
        Ok(false)
    }
}

impl Files {
    /// Runs a bounded shell response consumer. Dropping its channel on truncation or
    /// cancellation stops reading; the receiver never collects the remainder of the listing.
    async fn agent_shell(
        &self,
        path: &RemotePath,
        script: &'static str,
        mut consume: impl FnMut(&[u8]) -> Result<bool, FilesError>,
    ) -> Result<bool, FilesError> {
        self.needs("stat")?;
        let command = self.opener.command(&Script::new(script).path(path)?, false);
        let opened = self
            .opener
            .session(self.opener.route()?, self.opener.asker)
            .await?;
        let mut channel = opened.channel;
        channel
            .exec_answered(&command)
            .await
            .map_err(|e| FilesError::Unavailable(crate::Unreached::transport(&e)))?;
        let mut status = None;
        let mut error = Vec::new();
        while let Some(event) = channel.next().await {
            use spelaion_transport::ChannelEvent;
            match event {
                ChannelEvent::Data(bytes) => {
                    if consume(&bytes)? {
                        return Ok(true);
                    }
                }
                ChannelEvent::Stderr(bytes) => {
                    let keep = (MAX_LINE - error.len()).min(bytes.len());
                    error.extend_from_slice(&bytes[..keep]);
                }
                ChannelEvent::ExitStatus(code) => status = Some(code),
                ChannelEvent::Eof | ChannelEvent::ExitSignal { .. } => {}
            }
        }
        if status != Some(0) {
            return Err(shell_failure(path, &String::from_utf8_lossy(&error)));
        }
        Ok(false)
    }

    pub(crate) async fn list_for_agent(
        &self,
        path: &RemotePath,
        limit: usize,
    ) -> Result<(Vec<Entry>, bool), FilesError> {
        if self.explorer.is_none() {
            let mut lines = Lines::default();
            let truncated = self
                .agent_shell(path, LIST, |bytes| lines.consume(bytes, limit, path))
                .await?;
            return Ok((lines.entries, truncated));
        }
        let explorer = self.explorer()?;
        let handle = match explorer.raw.opendir(path.as_bytes()).await {
            Ok(reply) => reply.handle,
            Err(error) => return Err(explorer.ended.sftp(path, error).await),
        };
        let mut entries = Vec::new();
        let result = loop {
            match explorer.raw.readdir(handle.clone()).await {
                Ok(reply) => {
                    let mut batch = directory_entries(reply);
                    entries.extend(batch.by_ref().take(limit - entries.len()));
                    if batch.next().is_some() {
                        break Ok((entries, true));
                    }
                }
                Err(SftpError::Status(status)) if status.status_code == StatusCode::Eof => {
                    break Ok((entries, false));
                }
                Err(error) => break Err(explorer.ended.sftp(path, error).await),
            }
        };
        let _ = explorer.raw.close(handle).await;
        result
    }

    pub(crate) async fn read_for_agent(
        &self,
        path: &RemotePath,
        limit: u64,
    ) -> Result<Vec<u8>, FilesError> {
        // What the link points at, as the open below follows it too: a link to a file reads,
        // and a link to a device, a FIFO or a folder is still refused as not a regular file.
        let metadata = if self.explorer.is_some() {
            self.stat(path).await?
        } else {
            let mut stat = Vec::new();
            self.agent_shell(path, STAT_FOLLOWED, |bytes| {
                if bytes.len() > MAX_LINE - stat.len() {
                    return Err(problem(path, "the metadata response is too long"));
                }
                stat.extend_from_slice(bytes);
                Ok(false)
            })
            .await?;
            parse_stat(stat.strip_suffix(b"\n").unwrap_or(&stat))
                .map(|(meta, _)| meta)
                .ok_or_else(|| problem(path, "stat returned invalid metadata"))?
        };
        if metadata.kind != EntryKind::File {
            return Err(FilesError::NotARegularFile {
                path: path.display(),
                kind: metadata.kind,
            });
        }
        if let Some(size) = metadata.size {
            check_size(path, size, limit)?;
        }
        if self.explorer.is_none() {
            return self.agent_scp_read(path, limit).await;
        }
        let session = self.transfer_session(path).await?;
        let file = match session
            .sftp
            .open_with_flags(path.as_bytes(), OpenFlags::READ)
            .await
        {
            Ok(file) => file,
            Err(error) => return Err(session.sftp_failed(path, error).await),
        };
        let bytes = match read_bounded(file, limit).await {
            Ok(bytes) => bytes,
            Err(error) => return Err(session.io_failed(path, &error).await),
        };
        check_size(path, bytes.len() as u64, limit)?;
        Ok(bytes)
    }

    async fn agent_scp_read(&self, path: &RemotePath, limit: u64) -> Result<Vec<u8>, FilesError> {
        let opened = self
            .opener
            .session(self.opener.route()?, self.opener.asker)
            .await?;
        let mut channel = opened.channel;
        let transport = |e| FilesError::Unavailable(crate::Unreached::transport(&e));
        channel
            .exec_answered(&format!("scp -f -- {}", quote(path)?))
            .await
            .map_err(transport)?;
        channel.write(&[0]).await.map_err(transport)?;
        let mut reader = ScpReader {
            channel,
            buffer: Default::default(),
        };
        let size = reader.file_size(path).await?;
        check_size(path, size, limit)?;
        reader.channel.write(&[0]).await.map_err(transport)?;
        let mut bytes = Vec::new();
        while (bytes.len() as u64) < size {
            if reader.buffer.is_empty() {
                reader.fill().await?;
            }
            let take = (size - bytes.len() as u64).min(reader.buffer.len() as u64) as usize;
            bytes.extend(reader.buffer.drain(..take));
        }
        reader.answer(path).await?;
        reader.channel.write(&[0]).await.map_err(transport)?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn a_growing_response_is_read_only_through_the_first_excess_byte() {
        let mut input = &b"0123456789"[..];
        let bytes = read_bounded(&mut input, 3).await.unwrap();
        assert_eq!(bytes, b"0123");
        assert_eq!(input, b"456789");
        assert!(check_size(&RemotePath::from("a"), bytes.len() as u64, 3).is_err());
    }

    #[test]
    fn shell_listing_stops_at_the_first_excess_entry_and_bounds_partial_lines() {
        let path = RemotePath::from(".");
        let mut lines = Lines::default();
        assert!(!lines.consume(b"81a4 0 0 0 0 0 a", 1, &path).unwrap());
        assert!(
            lines
                .consume(b"\n81a4 0 0 0 0 0 b\nunused", 1, &path)
                .unwrap()
        );
        assert_eq!(lines.entries.len(), 1);
        assert_eq!(lines.entries[0].name, b"a");
        assert!(
            Lines::default()
                .consume(&vec![b'x'; MAX_LINE + 1], 1, &path)
                .is_err()
        );
    }
}
