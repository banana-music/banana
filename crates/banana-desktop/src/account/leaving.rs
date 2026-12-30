//! The keys the site still has to cancel after a sign-out.

use super::Vault;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use zeroize::Zeroizing;

/// The most keys that wait from sign-outs: one for each on this PC the site hasn't heard of. A key from a file that others
/// can open has a tenth place of its own.
const MOST: usize = 9;

/// Keys the site still has to cancel, the oldest first. They wait in the vault too, so a quit loses none, also when
/// their folder on a Mac can't be closed. The account's own thread shares them and takes a key out as soon as the site has
/// cancelled it. So that counts also while Banana ends, when nobody else hears the answer.
#[derive(Clone)]
pub struct Leaving {
    vault: Vault,
    pub target: String,
    keys: Arc<Mutex<Vec<Zeroizing<String>>>>,
    /// The keys the site has cancelled in this run.
    over: Arc<Mutex<Vec<Zeroizing<String>>>>,
    /// The keys that came from a file that others can open.
    from_open: Arc<Mutex<Vec<Zeroizing<String>>>>,
}

impl Leaving {
    pub fn new(target: String, vault: Vault) -> Self {
        Self {
            vault,
            target,
            keys: Arc::default(),
            over: Arc::default(),
            from_open: Arc::default(),
        }
    }

    /// Takes over what an earlier run left in the vault, also from a file that others can open. Those keys are only ever
    /// cancelled, so none of them is lost.
    pub fn read(&self) {
        let saved = self
            .vault
            .read_bytes(&self.target)
            .or_else(|| self.vault.read_open(&self.target));
        if let Some(saved) = saved {
            *self.lock() = keys_in(&saved);
        }
    }

    /// Gets the place for a new key ready, which can take seconds on a Mac.
    pub fn prepare_and_wait(&self) {
        self.vault.prepare_and_wait();
    }

    pub fn add(&self, key: Zeroizing<String>) {
        let mut keys = self.lock();
        // With the tenth place taken, the sign-outs still have their nine.
        let from_open = self
            .from_open
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let tenth = usize::from(keys.iter().any(|k| from_open.contains(k)));
        if keys.len() < MOST + tenth {
            keys.push(key);
            self.save(&keys);
        }
    }

    /// The key of a file that others can open. It takes none of the sign-outs' places while the tenth one is free, so nine
    /// waiting keys don't leave it out.
    pub fn add_open(&self, key: Zeroizing<String>) {
        let mut keys = self.lock();
        let mut from_open = self
            .from_open
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        from_open.push(key.clone());
        if !keys.contains(&key) && keys.len() <= MOST {
            keys.push(key);
            self.save(&keys);
        }
    }

    /// The site has cancelled `key`, or doesn't know it any more.
    pub fn cancelled(&self, key: &str) {
        let mut keys = self.lock();
        keys.retain(|k| k.as_str() != key);
        self.save(&keys);
        let mut over = self.over.lock().unwrap_or_else(PoisonError::into_inner);
        over.push(Zeroizing::new(key.to_owned()));
    }

    pub fn is_over(&self, key: &str) -> bool {
        let over = self.over.lock().unwrap_or_else(PoisonError::into_inner);
        over.iter().any(|k| k.as_str() == key)
    }

    pub fn waits(&self, key: &str) -> bool {
        self.lock().iter().any(|k| k.as_str() == key)
    }

    pub fn first(&self) -> Option<Zeroizing<String>> {
        self.lock().first().cloned()
    }

    pub fn all(&self) -> Vec<Zeroizing<String>> {
        self.lock().clone()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Zeroizing<String>>> {
        self.keys.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, keys: &[Zeroizing<String>]) {
        let _ = if keys.is_empty() {
            self.vault.delete(&self.target)
        } else {
            self.vault
                .write_for_sign_out(&self.target, "Banana account sign-out", &text_of(keys))
        };
    }
}

/// `keys` as they are saved: one on each line. Up to 0.2.4 there was only ever one.
pub fn text_of(keys: &[Zeroizing<String>]) -> Zeroizing<String> {
    let room = keys.iter().map(|k| k.len() + 1).sum();
    let mut text = Zeroizing::new(String::with_capacity(room));
    for key in keys {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(key);
    }
    text
}

/// The keys in a saved text. A line that can't be one is left out.
pub fn keys_in(saved: &[u8]) -> Vec<Zeroizing<String>> {
    saved
        .split(|b| *b == b'\n')
        .filter(|line| line.len() <= 512 && line.iter().all(u8::is_ascii_graphic))
        .filter_map(|line| std::str::from_utf8(line).ok())
        .filter(|key| !key.is_empty())
        .take(MOST + 1)
        .map(|key| Zeroizing::new(key.to_owned()))
        .collect()
}
