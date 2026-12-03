//! The sealed file of ADR-023: a header, then AES-256-GCM over the plaintext with a key from
//! Argon2id. Bytes in, bytes out: no file system, no keychain. Every byte of the header is the
//! cipher's associated data, so changing any byte of the file fails as a wrong passphrase does.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use spelaion_transport::Secret;
use zeroize::Zeroizing;

/// The file's first bytes.
pub const MAGIC: &[u8; 8] = b"SPSSHCON";
/// The format this build writes, and the only one it reads.
pub const FORMAT_VERSION: u8 = 1;
/// A file larger than this is refused before any work.
pub const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;
/// The shortest passphrase an export takes, in characters.
pub const MIN_PASSPHRASE_CHARS: usize = 12;

const SALT_BYTES: usize = 16;
const NONCE_BYTES: usize = 12;
const TAG_BYTES: usize = 16;
const HEADER_BYTES: usize = 8 + 1 + 4 + 4 + 4 + SALT_BYTES + NONCE_BYTES;

/// Argon2id's cost, as the header carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cost {
    pub memory_kib: u32,
    pub iterations: u32,
    pub lanes: u32,
}

impl Cost {
    /// What an export uses: RFC 9106's second recommended setting.
    pub const EXPORT: Cost = Cost {
        memory_kib: 64 * 1024,
        iterations: 3,
        lanes: 4,
    };

    /// Whether an import does the work this asks for: memory 19 MiB to 1 GiB, 1 to 10
    /// iterations, 1 to 16 lanes. Anything else is a file it cannot read.
    fn acceptable(self) -> bool {
        (19 * 1024..=1024 * 1024).contains(&self.memory_kib)
            && (1..=10).contains(&self.iterations)
            && (1..=16).contains(&self.lanes)
    }
}

/// Why a file was not opened, or not sealed. No message holds the passphrase or the text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SealError {
    /// GCM cannot tell them apart.
    #[error("the passphrase is wrong, or the file was changed after it was exported")]
    WrongPassphraseOrChanged,
    #[error("this is not a SpelaionSSH connections file, or a newer version made it")]
    NotOurs,
    #[error("the file is larger than a connections file can be")]
    TooLarge,
    #[error("the passphrase must be at least {MIN_PASSPHRASE_CHARS} characters")]
    PassphraseTooShort,
    /// The system's random source, or the key derivation, failed: nothing was written.
    #[error("the file could not be encrypted: {0}")]
    Crypto(String),
}

fn derive(passphrase: &Secret, salt: &[u8], cost: Cost) -> Result<Zeroizing<[u8; 32]>, SealError> {
    let params = Params::new(cost.memory_kib, cost.iterations, cost.lanes, Some(32))
        .map_err(|_| SealError::NotOurs)?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.expose().as_bytes(), salt, key.as_mut())
        .map_err(|_| SealError::NotOurs)?;
    Ok(key)
}

fn header(cost: Cost, salt: &[u8; SALT_BYTES], nonce: &[u8; NONCE_BYTES]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_BYTES);
    out.extend_from_slice(MAGIC);
    out.push(FORMAT_VERSION);
    out.extend_from_slice(&cost.memory_kib.to_le_bytes());
    out.extend_from_slice(&cost.iterations.to_le_bytes());
    out.extend_from_slice(&cost.lanes.to_le_bytes());
    out.extend_from_slice(salt);
    out.extend_from_slice(nonce);
    out
}

/// Seals `plaintext` with `passphrase`, at `cost` (`Cost::EXPORT` but in tests).
pub fn seal(plaintext: &[u8], passphrase: &Secret, cost: Cost) -> Result<Vec<u8>, SealError> {
    if passphrase.expose().chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(SealError::PassphraseTooShort);
    }
    let mut salt = [0u8; SALT_BYTES];
    let mut nonce = [0u8; NONCE_BYTES];
    getrandom::fill(&mut salt).map_err(|error| SealError::Crypto(error.to_string()))?;
    getrandom::fill(&mut nonce).map_err(|error| SealError::Crypto(error.to_string()))?;
    let key = derive(passphrase, &salt, cost)
        .map_err(|_| SealError::Crypto("the key could not be derived".into()))?;
    let cipher = Aes256Gcm::new_from_slice(key.as_ref())
        .map_err(|_| SealError::Crypto("the key could not be used".into()))?;
    let mut file = header(cost, &salt, &nonce);
    let sealed = cipher
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: plaintext,
                aad: &file,
            },
        )
        .map_err(|_| SealError::Crypto("the text could not be encrypted".into()))?;
    file.extend_from_slice(&sealed);
    if file.len() > MAX_FILE_BYTES {
        return Err(SealError::TooLarge);
    }
    Ok(file)
}

/// Opens a sealed file: its plaintext, or why not. The cost is checked before any work, so a
/// file cannot make the import use unbounded memory or time.
pub fn open(file: &[u8], passphrase: &Secret) -> Result<Zeroizing<Vec<u8>>, SealError> {
    if file.len() > MAX_FILE_BYTES {
        return Err(SealError::TooLarge);
    }
    if file.len() < HEADER_BYTES + TAG_BYTES {
        return Err(SealError::NotOurs);
    }
    let (head, sealed) = file.split_at(HEADER_BYTES);
    if &head[..8] != MAGIC || head[8] != FORMAT_VERSION {
        return Err(SealError::NotOurs);
    }
    let word = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let cost = Cost {
        memory_kib: word(9),
        iterations: word(13),
        lanes: word(17),
    };
    if !cost.acceptable() {
        return Err(SealError::NotOurs);
    }
    let salt = &head[21..21 + SALT_BYTES];
    let mut nonce = [0u8; NONCE_BYTES];
    nonce.copy_from_slice(&head[21 + SALT_BYTES..HEADER_BYTES]);
    let key = derive(passphrase, salt, cost)?;
    let cipher = Aes256Gcm::new_from_slice(key.as_ref()).map_err(|_| SealError::NotOurs)?;
    cipher
        .decrypt(
            &Nonce::from(nonce),
            Payload {
                msg: sealed,
                aad: head,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| SealError::WrongPassphraseOrChanged)
}

#[cfg(test)]
pub(crate) const TEST_COST: Cost = Cost {
    memory_kib: 19 * 1024,
    iterations: 1,
    lanes: 1,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn passphrase() -> Secret {
        Secret::new("correct horse battery staple")
    }

    #[test]
    fn a_sealed_text_opens_with_its_passphrase_only() {
        let file = seal(b"{\"version\":1}", &passphrase(), TEST_COST).unwrap();
        assert_eq!(&file[..8], MAGIC);
        assert_eq!(
            open(&file, &passphrase()).unwrap().as_slice(),
            b"{\"version\":1}"
        );
        assert_eq!(
            open(&file, &Secret::new("correct horse battery stapler")).unwrap_err(),
            SealError::WrongPassphraseOrChanged
        );
        // Two exports of the same text differ: a new salt and nonce each time.
        assert_ne!(
            file,
            seal(b"{\"version\":1}", &passphrase(), TEST_COST).unwrap()
        );
    }

    #[test]
    fn every_changed_byte_is_refused() {
        let file = seal(b"the servers and their secrets", &passphrase(), TEST_COST).unwrap();
        for at in 0..file.len() {
            let mut changed = file.clone();
            changed[at] ^= 0x01;
            let error = open(&changed, &passphrase()).unwrap_err();
            // The magic, the version and the cost are read as such; every other byte fails
            // authentication.
            let expected = if at < 21 {
                matches!(
                    error,
                    SealError::NotOurs | SealError::WrongPassphraseOrChanged
                )
            } else {
                error == SealError::WrongPassphraseOrChanged
            };
            assert!(expected, "byte {at}: {error:?}");
        }
    }

    #[test]
    fn a_truncated_or_foreign_file_is_not_ours() {
        let file = seal(b"x", &passphrase(), TEST_COST).unwrap();
        for cut in [0, 8, HEADER_BYTES, HEADER_BYTES + TAG_BYTES - 1] {
            assert_eq!(
                open(&file[..cut], &passphrase()).unwrap_err(),
                SealError::NotOurs,
                "{cut}"
            );
        }
        let mut truncated = file.clone();
        truncated.pop();
        assert_eq!(
            open(&truncated, &passphrase()).unwrap_err(),
            SealError::WrongPassphraseOrChanged
        );
        let mut spelaiondb = file.clone();
        spelaiondb[..8].copy_from_slice(b"SPDBCONN");
        assert_eq!(
            open(&spelaiondb, &passphrase()).unwrap_err(),
            SealError::NotOurs
        );
        let mut newer = file;
        newer[8] = 2;
        assert_eq!(open(&newer, &passphrase()).unwrap_err(), SealError::NotOurs);
    }

    #[test]
    fn a_cost_out_of_bounds_is_refused_before_any_work() {
        let file = seal(b"x", &passphrase(), TEST_COST).unwrap();
        let with = |at: usize, value: u32| {
            let mut changed = file.clone();
            changed[at..at + 4].copy_from_slice(&value.to_le_bytes());
            open(&changed, &passphrase()).unwrap_err()
        };
        // 4 GiB of memory, a million iterations, 255 lanes: refused, never tried.
        for (at, value) in [
            (9, u32::MAX),
            (9, 1024),
            (13, 1_000_000),
            (13, 0),
            (17, 255),
            (17, 0),
        ] {
            assert_eq!(with(at, value), SealError::NotOurs, "{at} {value}");
        }
    }

    #[test]
    fn a_short_passphrase_is_refused_and_a_large_file_too() {
        assert_eq!(
            seal(b"x", &Secret::new("short"), TEST_COST).unwrap_err(),
            SealError::PassphraseTooShort
        );
        assert_eq!(
            open(&vec![0u8; MAX_FILE_BYTES + 1], &passphrase()).unwrap_err(),
            SealError::TooLarge
        );
        // No message names the passphrase.
        for error in [
            SealError::WrongPassphraseOrChanged,
            SealError::NotOurs,
            SealError::PassphraseTooShort,
        ] {
            assert!(!error.to_string().contains("horse"));
        }
    }
}
