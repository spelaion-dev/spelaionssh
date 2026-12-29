//! Private staging for uploads. SFTP v3 cannot open a path relative to a directory handle
//! or report an inode number, so an upload's file lives in a private folder of its own beside
//! its target, checked to be this account's and closed to others before anything is written
//! and again before it is reopened or renamed ([`SftpUpload`]). Shell backends hold the
//! private folder as their working directory, checked by inode, while reading the upload and
//! publish by rename.

use std::fmt::Write as _;
use std::io::SeekFrom;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use russh_sftp::client::fs::File as SftpFile;
use tokio::io::AsyncSeekExt;

use super::{
    EXISTS, Effect, EntryKind, FileAttributes, Files, FilesError, Metadata, OpenFlags, RemotePath,
    Script, TransferSession, local_error, shell_failure,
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

/// What a server says about who owns its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owners {
    /// A POSIX server, and this account's uid: the uid of the file this upload created.
    Posix(u32),
    /// A server that reports no owner it means: Windows' OpenSSH gives uid 0 and modes it
    /// makes up for every file (`/` is 0o377), its access being ACLs that SFTP does not show.
    /// Only what each entry is can be checked there.
    Unreported,
}

impl Owners {
    /// What a server says of owners, from the uid of a file this upload made in `destination`
    /// (a path the server resolved). Never from the modes of a path's ancestors, which
    /// Windows' OpenSSH makes up (`/` is 0o377, with uid 0).
    fn of(made: Option<u32>, destination: &RemotePath) -> Self {
        match made {
            Some(uid) if !windows_path(destination) => Owners::Posix(uid),
            Some(_) | None => Owners::Unreported,
        }
    }

    /// A staging folder this account made and no one else may enter or change.
    fn folder_is_ours(self, metadata: &Metadata) -> bool {
        metadata.kind == EntryKind::Folder
            && match self {
                Owners::Posix(uid) => {
                    metadata.uid == Some(uid)
                        && metadata
                            .permissions
                            .is_some_and(|mode| mode & 0o777 == PRIVATE_DIRECTORY)
                }
                Owners::Unreported => true,
            }
    }

    /// A file this account made. Its mode is whatever the server's umask gave it, as for an
    /// ordinary upload: inside a folder no one else may enter, no one else reaches it.
    fn file_is_ours(self, metadata: &Metadata) -> bool {
        metadata.kind == EntryKind::File
            && match self {
                Owners::Posix(uid) => metadata.uid == Some(uid),
                Owners::Unreported => true,
            }
    }
}

/// Whether `path`, a path the server resolved, is one of a Windows server's (`/C:/…`): its
/// OpenSSH writes a drive as the first component. A POSIX server answers so only for a folder
/// `/C:` at its root, which only its administrator can make.
pub(crate) fn windows_path(path: &RemotePath) -> bool {
    match path.as_bytes() {
        [b'/', drive, b':', rest @ ..] => {
            drive.is_ascii_alphabetic() && (rest.is_empty() || rest[0] == b'/')
        }
        _ => false,
    }
}

/// The local file of an upload, as it was when the upload started: a paused upload continues
/// from where the server has it only while the file is the same size and was not modified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    size: u64,
    modified: Option<std::time::SystemTime>,
}

impl Source {
    pub(crate) async fn of(
        input: &tokio::fs::File,
        local: &std::path::Path,
    ) -> Result<Self, FilesError> {
        let metadata = input
            .metadata()
            .await
            .map_err(|error| local_error(local, &error))?;
        Ok(Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

/// An upload's private staging on an SFTP server: a folder of its own beside the target, made
/// by this upload and no one else's to enter, holding the file it writes. The file is renamed
/// over the target only once whole.
///
/// SFTP v3 opens files only by path and reports no inode, so what keeps the path honest is the
/// folder. Its name is random and made with `mkdir`, which never follows a link; the file in
/// it is made with `O_EXCL`, which does not either. Once the file is made, the folder is checked
/// to be a folder of this account's, mode 0700, holding a file of this account's: no other
/// account can then remove, rename or change what it holds (it is not empty, and no one else
/// may write in it), so the path reaches the file written until the rename. Another account
/// that swapped the folder for a link or for a folder of its own before the file was made is
/// caught by that check: it cannot make a folder this account owns. Nothing is written before
/// the check passes.
///
/// The folder is in the target's own folder, so the rename stays in one filesystem, and the
/// file gets the group (a setgid folder's) and the mode (the server's umask) an ordinary upload
/// there would get. No ancestor has to be safe from other accounts: one that moves a folder of
/// the path moves the upload's destination with it, as for any upload into it.
#[derive(Clone)]
pub(crate) struct SftpUpload {
    target: RemotePath,
    folder: RemotePath,
    payload: RemotePath,
    owners: Owners,
    source: Source,
    /// How much of the file the server is known to hold: every write below it was answered.
    /// Writes are pipelined, so after a lost channel the file's size says less than this.
    confirmed: Arc<AtomicU64>,
}

impl SftpUpload {
    pub(crate) async fn create(
        files: &Files,
        session: &TransferSession,
        target: &RemotePath,
        source: Source,
    ) -> Result<(Self, SftpFile), FilesError> {
        let name = target
            .as_bytes()
            .rsplit(|byte| *byte == b'/')
            .next()
            .unwrap_or_default();
        if name.is_empty() || matches!(name, b"." | b"..") {
            return Err(not_protected(target));
        }
        let destination = files.real_path(&parent(target)).await?;
        let folder = destination.join(temporary_name(target, ".spelaion-upload-")?.as_bytes());
        let payload = folder.join(temporary_name(target, "part-")?.as_bytes());
        let attributes = FileAttributes {
            permissions: Some(PRIVATE_DIRECTORY),
            ..FileAttributes::empty()
        };
        if let Err(error) = files.raw()?.mkdir(folder.as_bytes(), attributes).await {
            return Err(files.failed(target, error).await);
        }
        // No mode is asked for the file: the server's umask decides it, as for any upload.
        let output = match session
            .sftp
            .open_with_flags_and_attributes(
                payload.as_bytes(),
                OpenFlags::READ | OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
                FileAttributes::empty(),
            )
            .await
        {
            Ok(output) => output,
            Err(error) => {
                let _ = files.remove_folder(&folder).await;
                return Err(session.sftp_failed(target, error).await);
            }
        };
        let made = match output.metadata().await {
            Ok(attributes) => Metadata::of(&attributes),
            Err(error) => {
                drop(output);
                let _ = files.remove_file(&payload).await;
                let _ = files.remove_folder(&folder).await;
                return Err(session.sftp_failed(target, error).await);
            }
        };
        // The file was made by this upload, so its owner is this account.
        let owners = Owners::of(made.uid, &destination);
        let stage = Self {
            target: target.clone(),
            folder,
            payload,
            owners,
            source,
            confirmed: Arc::new(AtomicU64::new(0)),
        };
        if !owners.file_is_ours(&made) || stage.in_place(files).await?.is_none() {
            drop(output);
            // Nothing is removed through a path that no longer leads to the upload's own
            // folder: what is there now may be someone else's.
            return Err(not_protected(target));
        }
        Ok((stage, output))
    }

    /// Records that the server holds the file's first `offset` bytes: every write before it
    /// was answered (the file was flushed or shut down).
    pub(crate) fn confirm(&self, offset: u64) {
        self.confirmed.store(offset, Ordering::SeqCst);
    }

    /// The file reopened where a paused or failed upload left it, without reading any of it
    /// back. `None` when the upload has to start again:
    /// - the local file changed since the upload started (its size or its modification time);
    /// - nothing of it was confirmed;
    /// - the server reports no owners (Windows): nothing shows that no one else wrote to it;
    /// - the staging folder or its file is no longer the one this upload made;
    /// - the file is shorter than what was confirmed.
    ///
    /// Only this account, or the server's administrator, can write in the staging folder. What
    /// lies past the confirmed bytes (writes in flight when a channel was lost) is cut off.
    pub(crate) async fn resume(
        &self,
        files: &Files,
        session: &TransferSession,
        source: Source,
    ) -> Result<Option<(SftpFile, u64)>, FilesError> {
        let confirmed = self.confirmed.load(Ordering::SeqCst);
        if source != self.source
            || confirmed == 0
            || self.owners == Owners::Unreported
            || self.in_place(files).await?.is_none()
        {
            return Ok(None);
        }
        let mut output = match session
            .sftp
            .open_with_flags(self.payload.as_bytes(), OpenFlags::WRITE)
            .await
        {
            Ok(output) => output,
            Err(error) => return Err(session.sftp_failed(&self.target, error).await),
        };
        let held = match output.metadata().await {
            Ok(attributes) => Metadata::of(&attributes),
            Err(error) => return Err(session.sftp_failed(&self.target, error).await),
        };
        if !self.owners.file_is_ours(&held) || held.size.is_none_or(|size| size < confirmed) {
            return Ok(None);
        }
        if held.size != Some(confirmed) {
            let cut = FileAttributes {
                size: Some(confirmed),
                ..FileAttributes::empty()
            };
            if let Err(error) = output.set_metadata(cut).await {
                return Err(session.sftp_failed(&self.target, error).await);
            }
        }
        if let Err(error) = output.seek(SeekFrom::Start(confirmed)).await {
            return Err(session.io_failed(&self.target, &error).await);
        }
        Ok(Some((output, confirmed)))
    }

    /// Renames the whole file to `target`, in the folder it was staged for, once the staging
    /// is checked to be the one this upload made and to hold exactly the `size` bytes written.
    /// Without `replace`, whether nothing was at `target`: what is there stays, and so does the
    /// staging. With `modified`, the file first gets that time; a server that refuses it leaves
    /// the upload's own.
    pub(crate) async fn publish(
        &self,
        files: &Files,
        target: &RemotePath,
        replace: bool,
        modified: Option<u32>,
        size: u64,
    ) -> Result<bool, FilesError> {
        match self.in_place(files).await? {
            Some(file) if file.size == Some(size) => {}
            Some(_) | None => return Err(not_protected(&self.target)),
        }
        if let Some(modified) = modified {
            let _ = files.set_times(&self.payload, modified, modified).await;
        }
        // SFTP has no code for "it exists", so it is asked before and after.
        if !replace && files.lstat(target).await.is_ok() {
            return Ok(false);
        }
        if let Err(error) = files.rename(&self.payload, target, replace).await {
            if !replace && files.lstat(target).await.is_ok() {
                return Ok(false);
            }
            return Err(error);
        }
        let _ = files.remove_folder(&self.folder).await;
        Ok(true)
    }

    /// Removes the staging, if it is still the one this upload made.
    pub(crate) async fn cleanup(&self, files: &Files) {
        if matches!(self.in_place(files).await, Ok(Some(_))) {
            let _ = files.remove_file(&self.payload).await;
            let _ = files.remove_folder(&self.folder).await;
        }
    }

    /// The staged file's metadata, while the folder is a folder of this account's that no one
    /// else may enter and the file in it is this account's; `None` once either is not.
    async fn in_place(&self, files: &Files) -> Result<Option<Metadata>, FilesError> {
        let folder = match files.lstat(&self.folder).await {
            Ok(metadata) => metadata,
            Err(FilesError::NoSuchFile { .. }) => return Ok(None),
            Err(error) => return Err(error),
        };
        if !self.owners.folder_is_ours(&folder) {
            return Ok(None);
        }
        match files.lstat(&self.payload).await {
            Ok(file) if self.owners.file_is_ours(&file) => Ok(Some(file)),
            Ok(_) | Err(FilesError::NoSuchFile { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

fn not_protected(target: &RemotePath) -> FilesError {
    FilesError::UploadNotProtected {
        path: target.display(),
    }
}

pub(super) const MAKE_PRIVATE: &str = "umask 077; mkdir -- \"$1\" && stat -c %a:%d:%i -- \"$1\"";
pub(super) const SCP_IN_PRIVATE: &str =
    "cd -- \"$1\" && [ -O . ] && [ \"$(stat -c %a:%d:%i -- .)\" = \"$2\" ] && exec scp -t -- .";
// Keep the shell's output open until cat ends (containerd can stop reading at output EOF),
// and drain unread input if it fails (the kubectl WebSocket waits for the input to end).
pub(super) const CAT_IN_PRIVATE: &str = "cd -- \"$1\" && [ -O . ] && [ \"$(stat -c %a:%d:%i -- .)\" = \"$2\" ] && set -C && cat > \"$3\"; \
     s=$?; [ $s -eq 0 ] || cat > /dev/null; exit $s";
/// Renames the payload `$3` over `$4`, first giving it the time `$5` (seconds since 1970, 0 for
/// none), which a `touch` that cannot leaves as it is.
pub(super) const PUBLISH_PRIVATE: &str = "cd -- \"$1\" && [ -O . ] && [ \"$(stat -c %a:%d:%i -- .)\" = \"$2\" ] && { \
     [ \"$5\" = 0 ] || touch -d \"@$5\" -- \"$3\" 2> /dev/null; mv -fT -- \"$3\" \"$4\"; }";
/// [`PUBLISH_PRIVATE`] only while nothing is at `$4`: exits with [`super::EXISTS`] otherwise.
pub(super) const PUBLISH_KEEPING: &str = "cd -- \"$1\" && [ -O . ] && [ \"$(stat -c %a:%d:%i -- .)\" = \"$2\" ] && { \
     if [ -e \"$4\" ] || [ -L \"$4\" ]; then exit 17; fi; \
     [ \"$5\" = 0 ] || touch -d \"@$5\" -- \"$3\" 2> /dev/null; mv -nT -- \"$3\" \"$4\"; \
     if [ -e \"$3\" ]; then if [ -e \"$4\" ]; then exit 17; fi; exit 1; fi; }";
pub(super) const REMOVE_PAYLOAD: &str =
    "cd -- \"$1\" && [ -O . ] && [ \"$(stat -c %a:%d:%i -- .)\" = \"$2\" ] && rm -f -- \"$3\"";

pub(crate) struct ShellUpload {
    folder: RemotePath,
    pub(super) name: String,
    identity: RemotePath,
    /// The folder the file goes into, as the server resolves it.
    directory: RemotePath,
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
            return Err(not_protected(remote));
        }
        let directory = files.real_path(&parent(remote)).await?;
        let folder = directory.join(temporary_name(remote, ".spelaion-upload-")?.as_bytes());
        let name = temporary_name(remote, "part-")?;
        let metadata = files
            .run_checked(
                remote,
                &Script::new(MAKE_PRIVATE).path(&folder)?,
                Effect::Changes(remote),
            )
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
            return Err(not_protected(remote));
        }
        Ok(Self {
            folder,
            name,
            identity: RemotePath::new(identity),
            directory,
        })
    }

    pub(super) fn command(&self, script: &'static str) -> Result<Script, FilesError> {
        Script::new(script).path(&self.folder)?.path(&self.identity)
    }

    /// Renames the uploaded file to `target`'s name in the folder it was staged for, as
    /// [`SftpUpload::publish`] does.
    pub(crate) async fn publish(
        &self,
        files: &Files,
        target: &RemotePath,
        replace: bool,
        modified: Option<u32>,
    ) -> Result<bool, FilesError> {
        let name = target
            .as_bytes()
            .rsplit(|byte| *byte == b'/')
            .next()
            .unwrap_or_default();
        let body = if replace {
            PUBLISH_PRIVATE
        } else {
            PUBLISH_KEEPING
        };
        let script = self
            .command(body)?
            .path(&RemotePath::from(self.name.as_str()))?
            .path(&self.directory.join(name))?
            .seconds(modified.unwrap_or(0));
        match files.run(&script, Effect::Changes(target)).await? {
            (0, _, _, _) => {
                let _ = files.remove_folder(&self.folder).await;
                Ok(true)
            }
            (EXISTS, _, _, _) if !replace => Ok(false),
            (_, _, err, _) => Err(shell_failure(target, &err)),
        }
    }

    /// The staging once its bytes were sent, as `sent` says how that went (the bytes, and
    /// whether it was stopped): nothing of it is left unless the file is whole.
    pub(super) async fn sent(
        self,
        files: &Files,
        sent: Result<(u64, bool), FilesError>,
    ) -> Result<Option<(Self, u64)>, FilesError> {
        match sent {
            Ok((bytes, false)) => Ok(Some((self, bytes))),
            Ok((_, true)) => {
                self.discard(files).await;
                Ok(None)
            }
            Err(error) => {
                self.discard(files).await;
                Err(error)
            }
        }
    }

    /// Removes the staging and what it holds.
    pub(crate) async fn discard(&self, files: &Files) {
        if let Ok(script) = self
            .command(REMOVE_PAYLOAD)
            .and_then(|script| script.path(&RemotePath::from(self.name.as_str())))
        {
            let _ = files.change(&self.folder, &script).await;
        }
        let _ = files.remove_folder(&self.folder).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata(kind: EntryKind, uid: u32, permissions: u32) -> Metadata {
        Metadata {
            kind,
            size: Some(0),
            permissions: Some(permissions),
            uid: Some(uid),
            gid: Some(0),
            modified: None,
            accessed: None,
        }
    }

    #[test]
    fn a_windows_path_starts_with_a_drive() {
        for path in ["/C:/Users/ana", "/c:/", "/D:"] {
            assert!(windows_path(&RemotePath::from(path)), "{path}");
        }
        for path in ["/srv/C:/x", "/CC:/x", "C:/x", "/C:x", "/", "/1:/x"] {
            assert!(!windows_path(&RemotePath::from(path)), "{path}");
        }
    }

    /// What Windows' OpenSSH answers: uid 0 for everything, `/` as 0o377, folders 0o777 and
    /// files 0o666. Its staging is judged only by what each entry is.
    #[test]
    fn windows_openssh_s_made_up_owners_and_modes_do_not_refuse_its_staging() {
        let owners = Owners::of(Some(0), &RemotePath::from("/C:/Users/ana/Documents"));
        assert_eq!(owners, Owners::Unreported);
        assert!(owners.folder_is_ours(&metadata(EntryKind::Folder, 0, 0o777)));
        assert!(owners.file_is_ours(&metadata(EntryKind::File, 0, 0o666)));
        // Still never a link, nor a file where the folder should be.
        assert!(!owners.folder_is_ours(&metadata(EntryKind::Link, 0, 0o777)));
        assert!(!owners.folder_is_ours(&metadata(EntryKind::File, 0, 0o666)));
        assert!(!owners.file_is_ours(&metadata(EntryKind::Link, 0, 0o777)));
        // uid 0 on a POSIX server is root, and judged as such.
        assert_eq!(
            Owners::of(Some(0), &RemotePath::from("/root/uploads")),
            Owners::Posix(0)
        );
        assert_eq!(
            Owners::of(None, &RemotePath::from("/srv")),
            Owners::Unreported
        );
    }

    #[test]
    fn a_posix_staging_folder_is_this_account_s_and_closed_to_others() {
        let owners = Owners::Posix(1000);
        assert!(owners.folder_is_ours(&metadata(EntryKind::Folder, 1000, 0o700)));
        // A setgid team folder's folders are setgid too.
        assert!(owners.folder_is_ours(&metadata(EntryKind::Folder, 1000, 0o2700)));
        for (kind, uid, mode) in [
            (EntryKind::Folder, 1001, 0o700),
            (EntryKind::Folder, 0, 0o700),
            (EntryKind::Folder, 1000, 0o750),
            (EntryKind::Folder, 1000, 0o701),
            (EntryKind::Folder, 1000, 0o1777),
            (EntryKind::Link, 1000, 0o777),
            (EntryKind::File, 1000, 0o700),
        ] {
            assert!(
                !owners.folder_is_ours(&metadata(kind, uid, mode)),
                "{kind:?} {uid} {mode:o}"
            );
        }
        let no_mode = Metadata {
            permissions: None,
            ..metadata(EntryKind::Folder, 1000, 0)
        };
        assert!(
            !owners.folder_is_ours(&no_mode),
            "a mode not said is not 0700"
        );
    }

    /// The file keeps the mode the server's umask gave it (0664 in a team's folder): inside a
    /// folder no one else may enter, that mode reaches no one.
    #[test]
    fn a_posix_staging_file_is_this_account_s_whatever_its_mode() {
        let owners = Owners::Posix(1000);
        for mode in [0o600, 0o644, 0o664, 0o666] {
            assert!(owners.file_is_ours(&metadata(EntryKind::File, 1000, mode)));
        }
        assert!(!owners.file_is_ours(&metadata(EntryKind::File, 1001, 0o600)));
        assert!(!owners.file_is_ours(&metadata(EntryKind::Link, 1000, 0o777)));
        assert!(!owners.file_is_ours(&metadata(EntryKind::Fifo, 1000, 0o600)));
    }

    /// ShellUpload's scripts, run by the target's shell: a staging folder swapped for another
    /// of this account's (same owner, same mode, another inode) or for a link to one is
    /// refused by every script, which then writes, renames and removes nothing. Against
    /// testing/docker; without its variables it is skipped, and that is not tested.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_swapped_shell_staging_folder_is_refused_by_its_inode() {
        use spelaion_transport::{AuthMethod, ChannelEvent, HopSpec, RouteSpec};
        use spelaionssh_testing as env;
        let Some(target) = env::address(env::SSH_TARGET) else {
            return;
        };
        let Some(keys) = env::keys() else {
            return;
        };
        let (host, port) = target.rsplit_once(':').unwrap();
        let route = RouteSpec {
            hops: vec![HopSpec {
                host: host.into(),
                port: port.parse().unwrap(),
                user: env::SSH_USER.into(),
                auth: vec![AuthMethod::Key],
                identity_file: Some(keys.join("id_ed25519")),
                password: None,
                command: None,
                certificate: None,
            }],
            ..Default::default()
        };
        let dir = spelaionssh_testing::folder();
        let known = spelaion_transport::KnownHosts {
            team_files: Vec::new(),
            user_file: Some(keys.join("known_hosts")),
            app_file: dir.path().join("app_known_hosts"),
        };
        let connection =
            spelaion_transport::connect(&route, &known, Arc::new(crate::NonInteractive), |_| {})
                .await
                .expect("the target");
        let run = async |command: &str, input: &[u8]| -> (u32, Vec<u8>) {
            let mut channel = connection.open_session().await.expect("a channel");
            channel.exec(command).await.expect("the command");
            if !input.is_empty() {
                channel.write(input).await.expect("its input");
            }
            channel.eof().await.expect("the end of its input");
            let (mut status, mut out) = (255, Vec::new());
            while let Some(event) = channel.next().await {
                match event {
                    ChannelEvent::Data(bytes) => out.extend(bytes),
                    ChannelEvent::ExitStatus(code) => status = code,
                    ChannelEvent::Stderr(_)
                    | ChannelEvent::Eof
                    | ChannelEvent::ExitSignal { .. } => {}
                }
            }
            (status, out)
        };
        let script = |body: &'static str, args: &[&str]| -> String {
            let mut script = Script::new(body);
            for arg in args {
                script = script.path(&RemotePath::from(*arg)).unwrap();
            }
            super::super::command_line(None, &script, true)
        };
        let base = format!("/tmp/spelaion-shell-stage-{}", std::process::id());
        let folder = format!("{base}/.spelaion-upload-test");
        let target = format!("{base}/target.txt");
        assert_eq!(
            run(
                &format!("rm -rf {base} && mkdir -p {base} && echo old > {target}"),
                b""
            )
            .await
            .0,
            0
        );
        let (status, made) = run(&script(MAKE_PRIVATE, &[&folder]), b"").await;
        assert_eq!(status, 0);
        let identity = String::from_utf8(made).unwrap().trim_end().to_owned();
        assert!(identity.starts_with("700:"), "{identity}");

        // The folder it made: written, and published.
        let (status, _) = run(
            &script(CAT_IN_PRIVATE, &[&folder, &identity, "part"]),
            b"new\n",
        )
        .await;
        assert_eq!(status, 0, "its own folder");

        // Swapped for another of this account's, mode 0700, then for a link to one.
        let moved = format!("{base}/moved");
        let mine = format!("{base}/mine");
        for swap in [
            format!("mv {folder} {moved} && mkdir -m 700 {folder}"),
            format!("rm -rf {folder} && mkdir -m 700 {mine} && ln -s {mine} {folder}"),
        ] {
            assert_eq!(run(&swap, b"").await.0, 0, "{swap}");
            let (status, _) = run(
                &script(CAT_IN_PRIVATE, &[&folder, &identity, "other"]),
                b"theirs",
            )
            .await;
            assert_ne!(status, 0, "{swap}: written");
            let (status, _) = run(
                &script(PUBLISH_PRIVATE, &[&folder, &identity, "part", &target, "0"]),
                b"",
            )
            .await;
            assert_ne!(status, 0, "{swap}: published");
            assert_eq!(run(&format!("touch {folder}/kept"), b"").await.0, 0);
            let (status, _) =
                run(&script(REMOVE_PAYLOAD, &[&folder, &identity, "kept"]), b"").await;
            assert_ne!(status, 0, "{swap}: removed");
            let (_, listed) = run(&format!("cat {target}; ls -A {folder}/ {base}/"), b"").await;
            let listed = String::from_utf8_lossy(&listed).into_owned();
            assert!(
                listed.starts_with("old\n"),
                "{swap}: the target was replaced: {listed}"
            );
            assert!(!listed.contains("other"), "{swap}: {listed}");
            assert!(listed.contains("kept"), "{swap}: {listed}");
        }
        let _ = run(&format!("rm -rf {base}"), b"").await;
        connection.close().await;
    }
}
