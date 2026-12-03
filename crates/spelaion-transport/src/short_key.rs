//! OpenSSH P-256 keys whose private scalar is shorter than 32 bytes (SSH-162).
//!
//! OpenSSH writes an ECDSA key's private scalar as an `mpint`, the shortest form of the number:
//! for about one P-256 key in 512 that is 31 bytes or fewer. `ssh-key` 0.7.0-rc.12 (under russh
//! 0.65) refuses any P-256 scalar shorter than 32 bytes (`SshKey: length invalid`), though
//! OpenSSH reads the same file. Until it accepts them, such a key is read here: its OpenSSH
//! container is parsed (decrypted first, with `ssh-key`'s own KDF and cipher, when it has a
//! passphrase), the scalar is padded to 32 bytes, and the key is built only if that scalar gives
//! the public point the file holds.

use data_encoding::BASE64;
use p256::elliptic_curve::sec1::ToSec1Point;
use russh::keys::PrivateKey;
use russh::keys::ssh_key::private::{EcdsaKeypair, EcdsaPrivateKey, KeypairData};
use russh::keys::ssh_key::{Cipher, Kdf, sec1};

const BEGIN: &str = "-----BEGIN OPENSSH PRIVATE KEY-----";
const END: &str = "-----END OPENSSH PRIVATE KEY-----";
const MAGIC: &[u8] = b"openssh-key-v1\0";

/// The key in `text`, when it is an OpenSSH P-256 key with a short scalar (and `passphrase`
/// decrypts it, if it has one); `None` for anything else, which the usual reader's error
/// describes.
pub(crate) fn short_p256(text: &str, passphrase: Option<&str>) -> Option<PrivateKey> {
    let start = text.find(BEGIN)? + BEGIN.len();
    let end = text[start..].find(END)? + start;
    let body: String = text[start..end]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let blob = BASE64.decode(body.as_bytes()).ok()?;
    let mut outer = Cursor(blob.strip_prefix(MAGIC)?);
    let cipher_name = outer.text()?;
    let kdf_name = outer.text()?;
    let kdf_options = outer.string()?;
    if outer.u32()? != 1 {
        return None;
    }
    let _public = outer.string()?;
    let section = outer.string()?;

    let mut plain = section.to_vec();
    if cipher_name != "none" {
        let cipher = Cipher::new(cipher_name).ok()?;
        // A cipher with an authentication tag (`aes256-gcm@openssh.com`) is not read here.
        if cipher.has_tag() || kdf_name != "bcrypt" {
            return None;
        }
        let mut options = Cursor(kdf_options);
        let kdf = Kdf::Bcrypt {
            salt: options.string()?.to_vec(),
            rounds: options.u32()?,
        };
        let (key, iv) = kdf.derive_key_and_iv(cipher, passphrase?).ok()?;
        cipher.decrypt(&key, &iv, &mut plain, None).ok()?;
    }

    let mut inner = Cursor(&plain);
    // Two equal check numbers: different ones mean the passphrase was wrong.
    if inner.u32()? != inner.u32()? {
        return None;
    }
    if inner.text()? != "ecdsa-sha2-nistp256" || inner.text()? != "nistp256" {
        return None;
    }
    let point = inner.string()?;
    let scalar = inner.string()?;
    let comment = inner.text()?.to_owned();

    let digits: Vec<u8> = scalar.iter().copied().skip_while(|b| *b == 0).collect();
    if digits.len() >= 32 {
        // Not short: the usual reader's refusal is about something else.
        return None;
    }
    let mut padded = [0u8; 32];
    padded[32 - digits.len()..].copy_from_slice(&digits);
    let secret = p256::SecretKey::from_slice(&padded).ok()?;
    if secret.public_key().to_sec1_point(false).as_bytes() != point {
        return None;
    }
    let keypair = EcdsaKeypair::NistP256 {
        public: sec1::EncodedPoint::from_bytes(point).ok()?,
        private: EcdsaPrivateKey::from(secret),
    };
    PrivateKey::new(KeypairData::Ecdsa(keypair), comment).ok()
}

/// Reads the SSH wire format: big-endian lengths, then bytes.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn u32(&mut self) -> Option<u32> {
        let (head, rest) = self.0.split_at_checked(4)?;
        self.0 = rest;
        Some(u32::from_be_bytes(head.try_into().ok()?))
    }

    fn string(&mut self) -> Option<&'a [u8]> {
        let len = usize::try_from(self.u32()?).ok()?;
        let (head, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(head)
    }

    fn text(&mut self) -> Option<&'a str> {
        std::str::from_utf8(self.string()?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_a_short_p256_key_is_left_to_the_usual_reader() {
        assert!(short_p256("not a key", None).is_none());
        let truncated = format!("{BEGIN}\nb3BlbnNzaC1rZXktdjEA\n{END}\n");
        assert!(short_p256(&truncated, None).is_none());
    }
}
