//! Replacing a file whole and atomically (ADR-008, ADR-017), as `spelaion-files` does it for every
//! product. What this one adds: a file it creates is always the person's only (on Unix), a team
//! folder's too, which git gives the mode it has for everyone else.

use std::fs::File;
use std::io;
use std::path::Path;

use spelaion_files::atomic::{self, NewFileMode};

/// Replaces `path` with `bytes`: whole, or not at all. On Unix a new file is its owner's only.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    atomic::replace(path, bytes, NewFileMode::OwnerOnly)
}

/// Replaces `path` with what `write` puts in the temporary file. If `write` fails, the
/// temporary file is deleted and `path` is left as it was.
pub(crate) fn replace_with(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    atomic::replace_with(path, NewFileMode::OwnerOnly, write)
}
