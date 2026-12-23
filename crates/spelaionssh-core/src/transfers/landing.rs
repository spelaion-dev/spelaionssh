//! The name a transferred file takes once it is whole, both ways: over what is there, only
//! where nothing is, or numbered beside it.

use std::ffi::{OsStr, OsString};
use std::path::Path;

use super::WhenExists;
use crate::files::{Files, FilesError, RemotePath, SftpUpload, ShellUpload};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Landing {
    /// Its own, over the file that is there.
    Replace,
    /// Its own, only while nothing has it.
    New,
    /// Its own while nothing has it, else the first free of `name (2)`, `name (3)`…
    Numbered,
}

impl Landing {
    /// What the person's choice means for a file that was `found` or not where it goes: one
    /// that appears afterwards is not replaced by a choice that would have looked at it.
    pub(super) fn of(exists: WhenExists, found: bool) -> Self {
        match (exists, found) {
            (WhenExists::Replace | WhenExists::Resume, _) | (WhenExists::NewerOnly, true) => {
                Landing::Replace
            }
            (WhenExists::Skip, _) | (WhenExists::NewerOnly, false) => Landing::New,
            (WhenExists::Rename, _) => Landing::Numbered,
        }
    }
}

/// `name` for its `number`th file: itself for the first, then `report (2).pdf`.
pub(super) fn numbered(name: &OsStr, number: u32) -> OsString {
    if number <= 1 {
        return name.to_owned();
    }
    let path = Path::new(name);
    let mut out = path.file_stem().unwrap_or(name).to_owned();
    out.push(format!(" ({number})"));
    if let Some(extension) = path.extension() {
        out.push(".");
        out.push(extension);
    }
    out
}

/// [`numbered`] for the last name of a server's path, whose bytes may not be text.
fn numbered_remote(target: &RemotePath, number: u32) -> RemotePath {
    if number <= 1 {
        return target.clone();
    }
    let bytes = target.as_bytes();
    let start = bytes
        .iter()
        .rposition(|byte| *byte == b'/')
        .map_or(0, |slash| slash + 1);
    let end = bytes[start..]
        .iter()
        .rposition(|byte| *byte == b'.')
        .filter(|dot| *dot > 0)
        .map_or(bytes.len(), |dot| start + dot);
    RemotePath::new(
        [
            &bytes[..end],
            format!(" ({number})").as_bytes(),
            &bytes[end..],
        ]
        .concat(),
    )
}

/// An upload whose bytes are on the server, not yet under its name.
pub(super) enum Stage {
    Sftp(SftpUpload),
    /// Without SFTP.
    Shell(ShellUpload),
}

impl Stage {
    /// Gives the file of `size` bytes its name, as `landing` says, and the time `modified`:
    /// where it is, or `None` when something is at `target` and stays. Unless it landed, the
    /// staging is left for the caller to discard.
    pub(super) async fn land(
        &self,
        files: &Files,
        target: &RemotePath,
        landing: Landing,
        modified: Option<u32>,
        size: u64,
    ) -> Result<Option<RemotePath>, FilesError> {
        let mut number = 1;
        loop {
            let name = numbered_remote(target, number);
            let replace = landing == Landing::Replace;
            let landed = match self {
                Stage::Sftp(stage) => stage.publish(files, &name, replace, modified, size).await?,
                Stage::Shell(stage) => stage.publish(files, &name, replace, modified).await?,
            };
            match (landed, landing) {
                (true, _) => return Ok(Some(name)),
                (false, Landing::Numbered) => number += 1,
                (false, Landing::New | Landing::Replace) => return Ok(None),
            }
        }
    }

    pub(super) async fn discard(&self, files: &Files) {
        match self {
            Stage::Sftp(stage) => stage.cleanup(files).await,
            Stage::Shell(stage) => stage.discard(files).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_numbered_name_keeps_its_extension_on_both_sides() {
        for (name, second) in [
            ("report.pdf", "report (2).pdf"),
            ("a.tar.gz", "a.tar (2).gz"),
            ("Makefile", "Makefile (2)"),
            (".bashrc", ".bashrc (2)"),
        ] {
            assert_eq!(numbered(name.as_ref(), 1), name);
            assert_eq!(numbered(name.as_ref(), 2), second);
            let remote = |name: &str| RemotePath::from(format!("/srv/a.b/{name}").as_str());
            assert_eq!(numbered_remote(&remote(name), 1), remote(name));
            assert_eq!(numbered_remote(&remote(name), 2), remote(second));
        }
    }

    #[test]
    fn a_choice_that_looks_at_what_exists_never_replaces_what_appears_later() {
        assert_eq!(Landing::of(WhenExists::Skip, false), Landing::New);
        assert_eq!(Landing::of(WhenExists::NewerOnly, false), Landing::New);
        assert_eq!(Landing::of(WhenExists::NewerOnly, true), Landing::Replace);
        assert_eq!(Landing::of(WhenExists::Rename, true), Landing::Numbered);
    }
}
