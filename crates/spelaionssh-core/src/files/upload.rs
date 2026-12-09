//! Private staging for uploads. SFTP v3 cannot open a path relative to a directory
//! handle or report an inode number. Keep a job's partial in a private directory under
//! a checked path and revalidate it before reopening. Shell backends hold the private
//! directory as their working directory while reading the upload and publish by rename.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::SeekFrom;

use russh_sftp::client::fs::File as SftpFile;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::{
    EntryKind, FileAttributes, Files, FilesError, Metadata, OpenFlags, RemotePath, Script,
    TransferSession, local_error,
};

const PRIVATE_DIRECTORY: u32 = 0o700;

fn temporary_name(remote: &RemotePath, prefix: &str) -> Result<String, FilesError> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|error| FilesError::Failed {
        path: remote.display(),
        message: error.to_string(),
    })?;
    let mut name = String::from(prefix);
    for byte in random {
        write!(&mut name, "{byte:02x}").expect("writing to a String cannot fail");
    }
    Ok(name)
}

fn parent(remote: &RemotePath) -> RemotePath {
    let bytes = remote.as_bytes();
    match bytes.iter().rposition(|byte| *byte == b'/') {
        None => RemotePath::from("."),
        Some(0) => RemotePath::from("/"),
        Some(slash) => RemotePath::new(bytes[..slash].to_vec()),
    }
}

#[derive(Clone)]
pub(crate) struct SftpUpload {
    target: RemotePath,
    folder: RemotePath,
    payload: RemotePath,
    owner: u32,
}

#[derive(Default)]
pub(crate) struct SftpDirectories(HashMap<RemotePath, (RemotePath, u32)>);

impl SftpUpload {
    pub(crate) async fn create(
        files: &Files,
        session: &TransferSession,
        target: &RemotePath,
        directories: &mut SftpDirectories,
    ) -> Result<(Self, SftpFile), FilesError> {
        let parent = parent(target);
        if let Some((directory, owner)) = directories.0.get(&parent)
            && let Some(stage) =
                Self::in_directory(files, session, target, directory, Some(*owner)).await?
        {
            return Ok(stage);
        }
        let destination = files.real_path(&parent).await?;
        if let Some(stage) = Self::in_directory(files, session, target, &destination, None).await? {
            directories.0.insert(parent, (destination, stage.0.owner));
            return Ok(stage);
        }
        // A group-writable or otherwise shared destination may not protect names next
        // to the target. Stage from the user's directory when it can protect them.
        // The server's rename still decides whether the two paths share a filesystem.
        let home = files.real_path(&RemotePath::from(".")).await?;
        if home != destination
            && let Some(stage) = Self::in_directory(files, session, target, &home, None).await?
        {
            directories.0.insert(parent, (home, stage.0.owner));
            return Ok(stage);
        }
        Err(unsafe_stage(target))
    }

    async fn in_directory(
        files: &Files,
        session: &TransferSession,
        target: &RemotePath,
        directory: &RemotePath,
        checked_owner: Option<u32>,
    ) -> Result<Option<(Self, SftpFile)>, FilesError> {
        let folder = directory.join(temporary_name(target, ".spelaion-upload-")?.as_bytes());
        let payload = folder.join(temporary_name(target, "part-")?.as_bytes());
        let attributes = FileAttributes {
            permissions: Some(PRIVATE_DIRECTORY),
            ..FileAttributes::empty()
        };
        if let Err(error) = files.raw()?.mkdir(folder.as_bytes(), attributes).await {
            return Err(files.failed(target, error).await);
        }
        let metadata = files.lstat(&folder).await?;
        let Some(owner) = metadata.uid else {
            let _ = files.remove_folder(&folder).await;
            return Ok(None);
        };
        let stage = Self {
            target: target.clone(),
            folder,
            payload,
            owner,
        };
        // A checked ancestor chain is stable against other accounts for this run.
        // Confirm that every new staging directory has the expected owner and mode.
        if !stage.owns_directory(&metadata)
            || match checked_owner {
                Some(known) => known != owner,
                None => !stage.protected(files).await?,
            }
        {
            let _ = files.remove_folder(&stage.folder).await;
            return Ok(None);
        }
        let output = match session
            .sftp
            .open_with_flags_and_attributes(
                stage.payload.as_bytes(),
                OpenFlags::READ | OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
                FileAttributes {
                    permissions: Some(0o644),
                    ..FileAttributes::empty()
                },
            )
            .await
        {
            Ok(output) => output,
            Err(error) => {
                let _ = files.remove_folder(&stage.folder).await;
                return Err(session.sftp_failed(target, error).await);
            }
        };
        if let Err(error) = stage.check_handle(session, &output).await {
            drop(output);
            stage.cleanup(files).await;
            return Err(error);
        }
        Ok(Some((stage, output)))
    }

    pub(crate) async fn resume(
        &self,
        files: &Files,
        session: &TransferSession,
        input: &mut tokio::fs::File,
        local: &std::path::Path,
        size: u64,
    ) -> Result<Option<(SftpFile, u64)>, FilesError> {
        if !self.protected(files).await? {
            return Ok(None);
        }
        let expected = match files.lstat(&self.payload).await {
            Ok(metadata) if self.owns_file(&metadata) => metadata.size,
            Ok(_) | Err(FilesError::NoSuchFile { .. }) => None,
            Err(error) => return Err(error),
        };
        let Some(offset) = expected.filter(|offset| *offset <= size) else {
            return Ok(None);
        };
        let mut output = match session
            .sftp
            .open_with_flags(self.payload.as_bytes(), OpenFlags::READ | OpenFlags::WRITE)
            .await
        {
            Ok(output) => output,
            Err(error) => return Err(session.sftp_failed(&self.target, error).await),
        };
        if self.check_handle(session, &output).await?.size != Some(offset) {
            return Ok(None);
        }
        // The source may have changed since pause, and a lost channel may have left
        // writes in flight. Compare the prefix using the very handle that will write.
        let mut local_bytes = vec![0; 256 * 1024];
        let mut remote_bytes = vec![0; local_bytes.len()];
        let mut remaining = offset;
        while remaining != 0 {
            let count = remaining.min(local_bytes.len() as u64) as usize;
            input
                .read_exact(&mut local_bytes[..count])
                .await
                .map_err(|error| local_error(local, &error))?;
            if let Err(error) = output.read_exact(&mut remote_bytes[..count]).await {
                return Err(session.io_failed(&self.target, &error).await);
            }
            if local_bytes[..count] != remote_bytes[..count] {
                input
                    .seek(SeekFrom::Start(0))
                    .await
                    .map_err(|error| local_error(local, &error))?;
                return Ok(None);
            }
            remaining -= count as u64;
        }
        // In-flight read-ahead may have left File's read buffer beyond this position.
        if let Err(error) = output.seek(SeekFrom::Start(offset)).await {
            return Err(session.io_failed(&self.target, &error).await);
        }
        Ok(Some((output, offset)))
    }

    pub(crate) async fn publish(&self, files: &Files, replace: bool) -> Result<(), FilesError> {
        if !self.owns_directory(&files.lstat(&self.folder).await?)
            || !self.owns_file(&files.lstat(&self.payload).await?)
        {
            return Err(unsafe_stage(&self.target));
        }
        files.rename(&self.payload, &self.target, replace).await?;
        let _ = files.remove_folder(&self.folder).await;
        Ok(())
    }

    pub(crate) async fn cleanup(&self, files: &Files) {
        if matches!(self.protected(files).await, Ok(true)) {
            let _ = files.remove_file(&self.payload).await;
            let _ = files.remove_folder(&self.folder).await;
        }
    }

    async fn check_handle(
        &self,
        session: &TransferSession,
        file: &SftpFile,
    ) -> Result<Metadata, FilesError> {
        match file.metadata().await {
            Ok(attributes) => {
                let metadata = Metadata::of(&attributes);
                if self.owns_file(&metadata) {
                    Ok(metadata)
                } else {
                    Err(unsafe_stage(&self.target))
                }
            }
            Err(error) => Err(session.sftp_failed(&self.target, error).await),
        }
    }

    fn owns_file(&self, metadata: &Metadata) -> bool {
        metadata.kind == EntryKind::File
            && metadata.uid == Some(self.owner)
            && metadata.permissions.is_some_and(|mode| mode & 0o022 == 0)
    }

    fn owns_directory(&self, metadata: &Metadata) -> bool {
        metadata.kind == EntryKind::Folder
            && metadata.uid == Some(self.owner)
            && metadata
                .permissions
                .is_some_and(|mode| mode & 0o777 == PRIVATE_DIRECTORY)
    }

    async fn protected(&self, files: &Files) -> Result<bool, FilesError> {
        let mut directory = RemotePath::from("/");
        let path = self.folder.as_bytes();
        if !path.starts_with(b"/") {
            return Ok(false);
        }
        for component in path
            .split(|byte| *byte == b'/')
            .filter(|part| !part.is_empty())
        {
            if matches!(component, b"." | b"..")
                || !protected_ancestor(&files.lstat(&directory).await?, self.owner)
            {
                return Ok(false);
            }
            directory = directory.join(component);
        }
        let metadata = match files.lstat(&self.folder).await {
            Ok(metadata) => metadata,
            Err(FilesError::NoSuchFile { .. }) => return Ok(false),
            Err(error) => return Err(error),
        };
        Ok(self.owns_directory(&metadata))
    }
}

fn protected_ancestor(metadata: &Metadata, owner: u32) -> bool {
    metadata.kind == EntryKind::Folder
        && metadata.uid.is_some_and(|uid| uid == 0 || uid == owner)
        // In a sticky directory, others may create entries but cannot replace the
        // root- or account-owned child we verify before traversing it.
        && metadata.permissions.is_some_and(|mode| mode & 0o022 == 0 || mode & 0o1000 != 0)
}

fn unsafe_stage(target: &RemotePath) -> FilesError {
    FilesError::Failed {
        path: target.display(),
        message: "the server could not protect an upload's temporary file".into(),
    }
}

pub(super) const MAKE_PRIVATE: &str = "umask 077; mkdir -- \"$1\" && stat -c %a:%d:%i -- \"$1\"";
pub(super) const SCP_IN_PRIVATE: &str =
    "cd -- \"$1\" && [ -O . ] && [ \"$(stat -c %a:%d:%i -- .)\" = \"$2\" ] && exec scp -t -- .";
// Keep the shell's output open until cat ends (containerd can stop reading at output EOF),
// and drain unread input if it fails (the kubectl WebSocket waits for the input to end).
pub(super) const CAT_IN_PRIVATE: &str = "cd -- \"$1\" && [ -O . ] && [ \"$(stat -c %a:%d:%i -- .)\" = \"$2\" ] && set -C && cat > \"$3\"; \
     s=$?; [ $s -eq 0 ] || cat > /dev/null; exit $s";
pub(super) const PUBLISH_PRIVATE: &str = "cd -- \"$1\" && [ -O . ] && [ \"$(stat -c %a:%d:%i -- .)\" = \"$2\" ] && mv -fT -- \"$3\" \"$4\"";
pub(super) const REMOVE_PAYLOAD: &str =
    "cd -- \"$1\" && [ -O . ] && [ \"$(stat -c %a:%d:%i -- .)\" = \"$2\" ] && rm -f -- \"$3\"";

pub(super) struct ShellUpload {
    folder: RemotePath,
    pub(super) name: String,
    identity: RemotePath,
    target: RemotePath,
}

impl ShellUpload {
    pub(super) async fn create(files: &Files, remote: &RemotePath) -> Result<Self, FilesError> {
        for program in ["mv", "mkdir", "rmdir", "rm"] {
            files.needs(program)?;
        }
        let name = remote
            .as_bytes()
            .rsplit(|byte| *byte == b'/')
            .next()
            .unwrap_or_default();
        if name.is_empty() || matches!(name, b"." | b"..") {
            return Err(unsafe_stage(remote));
        }
        let directory = files.real_path(&parent(remote)).await?;
        let target = directory.join(name);
        let folder = directory.join(temporary_name(remote, ".spelaion-upload-")?.as_bytes());
        let name = temporary_name(remote, "part-")?;
        let metadata = files
            .run_checked(&folder, &Script::new(MAKE_PRIVATE).path(&folder)?)
            .await?;
        let identity = metadata.strip_suffix(b"\n").unwrap_or(&metadata);
        let numeric = |part: &[u8]| !part.is_empty() && part.iter().all(u8::is_ascii_digit);
        let mut fields = identity.split(|byte| *byte == b':');
        if !matches!(fields.next(), Some(b"700" | b"2700"))
            || !fields.next().is_some_and(numeric)
            || !fields.next().is_some_and(numeric)
            || fields.next().is_some()
        {
            let _ = files.remove_folder(&folder).await;
            return Err(unsafe_stage(remote));
        }
        Ok(Self {
            folder,
            name,
            identity: RemotePath::new(identity),
            target,
        })
    }

    pub(super) fn command(&self, script: &'static str) -> Result<Script, FilesError> {
        Script::new(script).path(&self.folder)?.path(&self.identity)
    }

    pub(super) async fn finish(
        self,
        files: &Files,
        result: Result<(u64, bool), FilesError>,
    ) -> Result<(u64, bool), FilesError> {
        let payload = RemotePath::from(self.name.as_str());
        let result = match result {
            Ok((sent, false)) => {
                let script = self
                    .command(PUBLISH_PRIVATE)?
                    .path(&payload)?
                    .path(&self.target)?;
                files
                    .run_checked(&self.target, &script)
                    .await
                    .map(|_| (sent, false))
            }
            other => other,
        };
        if !matches!(result, Ok((_, false)))
            && let Ok(script) = self
                .command(REMOVE_PAYLOAD)
                .and_then(|script| script.path(&payload))
        {
            let _ = files.run_checked(&self.folder, &script).await;
        }
        let _ = files.remove_folder(&self.folder).await;
        result
    }
}
