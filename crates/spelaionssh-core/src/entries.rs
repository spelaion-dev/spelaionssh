//! An entry of the keychain that the configuration named, under its name or an older one
//! (ADR-042): the one place each of reading, asking and deleting is done, for the app, the
//! command line and the MCP server alike.
//!
//! A team folder's entries had other names before. Which of them may be looked at is the
//! configuration's to say ([`old_entries`]): a name that another folder may have written is not
//! read, moved or deleted here, as if it were not there. Only new names are ever written.
//!
//! `personal` is the person's own folder, where the lists that decide it are.

use std::path::Path;

use spelaion_transport::Secret;
use spelaionssh_config::old_entries;

use crate::secrets::{Keychain, KeychainError, remember};

/// A saved value, and the older name it was under, if it was.
struct Found {
    secret: Secret,
    old: Option<String>,
}

fn find(
    keychain: &dyn Keychain,
    personal: &Path,
    entry: &str,
) -> Result<Option<Found>, KeychainError> {
    let now = || {
        Ok(keychain
            .get(entry)?
            .map(|secret| Found { secret, old: None }))
    };
    if let Some(found) = now()? {
        return Ok(Some(found));
    }
    let older = old_entries(personal, entry);
    if older.is_empty() {
        return Ok(None);
    }
    for old in older {
        if let Some(secret) = keychain.get(&old)? {
            return Ok(Some(Found {
                secret,
                old: Some(old),
            }));
        }
    }
    // SpelaionDB, or another window, may have moved it meanwhile.
    now()
}

/// Reads `entry`. A value under an older name is moved: written under the new one and read back,
/// and only then deleted. One that cannot be written stays where it was, and is used all the same.
pub(crate) fn read(
    keychain: &dyn Keychain,
    personal: &Path,
    entry: &str,
) -> Result<Option<Secret>, KeychainError> {
    let Some(Found { secret, old }) = find(keychain, personal, entry)? else {
        return Ok(None);
    };
    if let Some(old) = old {
        match remember(keychain, entry, &secret) {
            // One that is not deleted is not read again: the new name comes first.
            Ok(()) => {
                let _ = keychain.delete(&old);
            }
            // What was kept instead would be read before the good one the next time.
            Err(KeychainError::NotKept { .. }) => {
                let _ = keychain.delete(entry);
            }
            Err(KeychainError::Unavailable | KeychainError::Failed { .. }) => {}
        }
    }
    Ok(Some(secret))
}

/// What [`read`] would give, with nothing moved.
pub(crate) fn look(
    keychain: &dyn Keychain,
    personal: &Path,
    entry: &str,
) -> Result<Option<Secret>, KeychainError> {
    Ok(find(keychain, personal, entry)?.map(|found| found.secret))
}

/// Whether [`read`] would find a value. Nothing is moved.
pub(crate) fn is_saved(
    keychain: &dyn Keychain,
    personal: &Path,
    entry: &str,
) -> Result<bool, KeychainError> {
    Ok(find(keychain, personal, entry)?.is_some())
}

/// Deletes `entry`, under its name and every older one [`read`] would look at. An error when any
/// of them may still be there.
pub(crate) fn forget(
    keychain: &dyn Keychain,
    personal: &Path,
    entry: &str,
) -> Result<(), KeychainError> {
    let now = keychain.delete(entry);
    now.and(forget_old(keychain, personal, entry))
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
