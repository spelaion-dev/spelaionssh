//! An entry of the keychain that the configuration named, under its name or an older one
//! (ADR-042): the one place each of reading, asking and deleting is done, for the app, the
//! command line and the MCP server alike.
//!
//! A team folder's entries had other names before. Which of them may be looked at is the
//! configuration's to say ([`old_entries`]): a name that another folder may have written is not
//! read, moved or deleted here, as if it were not there. Only new names are ever written. How a
//! value is moved is `spelaion-files`' (ADR-043).
//!
//! `personal` is the person's own folder, where the lists that decide it are.

use std::path::Path;

use spelaion_files::keychain;
use spelaion_transport::Secret;
use spelaionssh_config::old_entries;

use crate::secrets::{Keychain, KeychainError};

/// Reads `entry`. A value under an older name is moved: written under the new one and read back,
/// and only then deleted. One that cannot be written stays where it was, and is used all the same.
pub(crate) fn read(
    keychain: &dyn Keychain,
    personal: &Path,
    entry: &str,
) -> Result<Option<Secret>, KeychainError> {
    keychain::read_or_move(keychain, entry, &old_entries(personal, entry))
}

/// What [`read`] would give, with nothing moved.
pub(crate) fn look(
    keychain: &dyn Keychain,
    personal: &Path,
    entry: &str,
) -> Result<Option<Secret>, KeychainError> {
    keychain::look(keychain, entry, &old_entries(personal, entry))
}

/// Whether [`read`] would find a value. Nothing is moved.
pub(crate) fn is_saved(
    keychain: &dyn Keychain,
    personal: &Path,
    entry: &str,
) -> Result<bool, KeychainError> {
    Ok(look(keychain, personal, entry)?.is_some())
}

/// Deletes `entry`, under its name and every older one [`read`] would look at. An error when any
/// of them may still be there: with no keychain now, a password saved before is one.
pub(crate) fn forget(
    keychain: &dyn Keychain,
    personal: &Path,
    entry: &str,
) -> Result<(), KeychainError> {
    if !keychain.available() {
        return Err(KeychainError::Unavailable);
    }
    keychain::forget(keychain, entry, &old_entries(personal, entry))
}

/// [`forget`], leaving what is under the new name.
pub(crate) fn forget_old(
    keychain: &dyn Keychain,
    personal: &Path,
    entry: &str,
) -> Result<(), KeychainError> {
    old_entries(personal, entry)
        .iter()
        .map(|old| keychain.delete(old))
        .fold(Ok(()), Result::and)
}
