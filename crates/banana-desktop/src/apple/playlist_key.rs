//! The key that Banana saves the genre of an Apple Music library playlist under, on a Mac. Windows makes it in
//! `banana_win32::playlist_genre_key`: from Apple's ID of the playlist and a secret of this install, so the ID itself is not
//! in `prefs.json`.

use crate::mac_secret;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use zeroize::Zeroizing;

/// The file of the secret in Banana's data folder. Signing out leaves it, as on Windows.
const FILE: &str = "Banana.PlaylistGenre.v1";
/// SHA-256 takes this many bytes at a time.
const BLOCK: usize = 64;

/// `None` when the secret can't be read or kept. Then the playlist has no genre of the listener's.
pub(crate) fn playlist_genre_key(id: &str) -> Option<String> {
    static SECRET: Mutex<Option<Zeroizing<Vec<u8>>>> = Mutex::new(None);
    let mut secret = SECRET.lock().unwrap_or_else(PoisonError::into_inner);
    if secret.is_none() {
        *secret = saved_secret(&mac_secret::folder()?);
    }
    key(secret.as_ref()?, id)
}

fn saved_secret(folder: &Path) -> Option<Zeroizing<Vec<u8>>> {
    let file = folder.join(FILE);
    match mac_secret::read(&file).ok()? {
        Some(saved) => (saved.len() == 32).then_some(saved),
        None => {
            let new = mac_secret::random_from::<32>(mac_secret::RANDOM.as_ref())?;
            mac_secret::write(&file, &new[..]).ok()?;
            Some(Zeroizing::new(new.to_vec()))
        }
    }
}

fn key(secret: &[u8], id: &str) -> Option<String> {
    let mut key = String::with_capacity(64);
    for byte in hmac(secret, id.as_bytes())? {
        write!(key, "{byte:02x}").ok()?;
    }
    Some(key)
}

/// HMAC-SHA-256 (RFC 2104) with a secret of at most one block.
fn hmac(secret: &[u8], text: &[u8]) -> Option<[u8; 32]> {
    let mut block = Zeroizing::new([0_u8; BLOCK]);
    block.get_mut(..secret.len())?.copy_from_slice(secret);
    let padded = |pad: u8| Zeroizing::new(block.map(|byte| byte ^ pad));
    let inner = Sha256::new()
        .chain_update(&padded(0x36)[..])
        .chain_update(text)
        .finalize();
    let outer = Sha256::new()
        .chain_update(&padded(0x5c)[..])
        .chain_update(inner)
        .finalize();
    Some(outer.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    /// The same vector as the test on Windows.
    #[test]
    fn the_key_matches_the_rfc_4231_vector() {
        assert_eq!(
            key(&[0x0b; 20], "Hi There").as_deref(),
            Some("b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7")
        );
        assert_eq!(key(&[0; BLOCK + 1], "x"), None);
    }

    #[test]
    fn the_secret_is_made_once_and_only_its_user_can_read_it() {
        let folder = std::env::temp_dir().join(format!("banana-genre-key-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join(FILE);
        let first = saved_secret(&folder).expect("made");
        assert_eq!(first.len(), 32);
        assert_eq!(saved_secret(&folder), Some(first));
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        // Something else in its place is not a secret, and stays.
        fs::write(&file, "short").unwrap();
        assert_eq!(saved_secret(&folder), None);
        assert_eq!(fs::read(&file).unwrap(), b"short");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_unit_test_does_not_reach_the_listeners_folder() {
        // Asked first of the folder itself: on a Mac where Banana never ran, a key fails there too, only for want of the folder.
        assert_eq!(mac_secret::folder(), None);
        assert_eq!(playlist_genre_key("p.1"), None);
    }
}
