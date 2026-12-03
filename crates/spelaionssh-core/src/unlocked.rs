//! Keys unlocked until the app closes (AUTH-8, SSH-134): a key's passphrase typed once serves
//! every later connection that names that key file, with no new question, until the person
//! locks the keys, the app closes, or the key goes unused for longer than the limit.
//!
//! What is kept is the passphrase, as a [`Secret`], in this process's memory alone: never in a
//! file, a log, an event or the page. `spelaionssh mcp` is another process and never sees it.
//! Nothing brings a locked key back but the person's answer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use spelaion_transport::Secret;

/// The unlocked keys, by canonical key file. Cloning it shares them.
#[derive(Clone, Default)]
pub struct UnlockedKeys {
    shared: Arc<Mutex<Keys>>,
}

#[derive(Default)]
struct Keys {
    by_file: HashMap<PathBuf, Unlocked>,
    /// Forget a key unused for this long; `None` keeps it until locked or the app closes.
    idle_limit: Option<Duration>,
}

struct Unlocked {
    passphrase: Secret,
    last_used: Instant,
}

impl UnlockedKeys {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Keys> {
        self.shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The passphrase kept for `key`, if it is unlocked and was used within the limit; using it
    /// counts as a use. A key past the limit is forgotten here.
    pub fn passphrase(&self, key: &Path) -> Option<Secret> {
        let mut keys = self.lock();
        let limit = keys.idle_limit;
        let expired = keys.by_file.get(key).is_some_and(|unlocked| {
            limit.is_some_and(|limit| unlocked.last_used.elapsed() > limit)
        });
        if expired {
            keys.by_file.remove(key);
            return None;
        }
        let unlocked = keys.by_file.get_mut(key)?;
        unlocked.last_used = Instant::now();
        Some(unlocked.passphrase.clone())
    }

    /// Whether `key` is unlocked now (within the limit), for the keys page: asking is not a
    /// use, and nothing of the passphrase leaves.
    pub fn is_unlocked(&self, key: &Path) -> bool {
        let keys = self.lock();
        let limit = keys.idle_limit;
        keys.by_file
            .get(key)
            .is_some_and(|unlocked| limit.is_none_or(|limit| unlocked.last_used.elapsed() <= limit))
    }

    /// Keeps `passphrase` for `key`, once it unlocked the key.
    pub fn keep(&self, key: &Path, passphrase: &Secret) {
        self.lock().by_file.insert(
            key.to_path_buf(),
            Unlocked {
                passphrase: passphrase.clone(),
                last_used: Instant::now(),
            },
        );
    }

    /// Forgets `key` (its kept passphrase no longer unlocks it).
    pub fn forget(&self, key: &Path) {
        self.lock().by_file.remove(key);
    }

    /// "Lock keys": forgets every one at once. Returns how many were unlocked.
    pub fn lock_all(&self) -> usize {
        let mut keys = self.lock();
        let count = keys.by_file.len();
        keys.by_file.clear();
        count
    }

    /// How many keys are unlocked now (those past the limit are not counted, and are forgotten).
    pub fn count(&self) -> usize {
        let mut keys = self.lock();
        if let Some(limit) = keys.idle_limit {
            keys.by_file
                .retain(|_, unlocked| unlocked.last_used.elapsed() <= limit);
        }
        keys.by_file.len()
    }

    /// Forget each key after `limit` without use; `None` keeps them until locked or the app
    /// closes.
    pub fn set_idle_limit(&self, limit: Option<Duration>) {
        self.lock().idle_limit = limit;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_key_serves_until_locked_forgotten_or_idle() {
        let keys = UnlockedKeys::new();
        let file = Path::new("/home/me/.ssh/id_ed25519");
        assert!(keys.passphrase(file).is_none());
        keys.keep(file, &Secret::new("unlock-me"));
        assert_eq!(keys.passphrase(file).unwrap().expose(), "unlock-me");
        assert!(
            keys.passphrase(Path::new("/other")).is_none(),
            "by key file only"
        );
        assert_eq!(keys.count(), 1);
        assert_eq!(keys.lock_all(), 1);
        assert!(keys.passphrase(file).is_none(), "locked");

        keys.keep(file, &Secret::new("unlock-me"));
        keys.forget(file);
        assert!(keys.passphrase(file).is_none(), "forgotten");

        keys.set_idle_limit(Some(Duration::ZERO));
        keys.keep(file, &Secret::new("unlock-me"));
        std::thread::sleep(Duration::from_millis(5));
        assert!(keys.passphrase(file).is_none(), "past the idle limit");
        assert_eq!(keys.count(), 0);
    }
}
