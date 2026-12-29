//! The system's random source, for one-time secrets and ids.

#[cfg(target_os = "macos")]
pub(super) use crate::mac_secret::random_from as from;
use zeroize::Zeroizing;

#[cfg(test)]
thread_local! {
    /// Set in a test for a system that gives no random bytes to this thread.
    pub static MISSING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `N` random bytes, or `None` when the system gives none. The caller then has to give up: nothing else will do instead.
pub fn random_bytes<const N: usize>() -> Option<Zeroizing<[u8; N]>> {
    #[cfg(test)]
    if MISSING.get() {
        return None;
    }
    #[cfg(target_os = "macos")]
    return from(crate::mac_secret::RANDOM.as_ref());
    #[cfg(not(target_os = "macos"))]
    banana_win32::random_bytes()
}
