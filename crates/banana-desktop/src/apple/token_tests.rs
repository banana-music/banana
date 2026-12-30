//! Tests for the stored Apple Music developer token. Every token here is synthetic: a well-formed JWT with a fake
//! signature, never a real token.

#[cfg(any(windows, target_os = "macos"))]
use super::token::CredentialVault;
#[cfg(target_os = "macos")]
use super::token::TOKEN_FILE;
use super::token::{
    ImportError, MAX_INPUT_BYTES, MIN_REMAINING, StoredTokenSource, TOKEN_TARGET, TokenProblem,
    TokenVault, check_token, format_utc, import, read_bounded,
};
use banana_apple::supervisor::TokenSource;
use banana_auth::AuthError;
use banana_core::secret::Secret;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const NOW: u64 = 1_800_000_000;
const DAY: u64 = 86_400;

fn now() -> u64 {
    NOW
}

fn b64(value: &Value) -> String {
    URL_SAFE_NO_PAD.encode(serde_json::to_vec(value).expect("json encodes"))
}

fn jwt(header: &Value, claims: &Value) -> String {
    format!("{}.{}.c2lnbmF0dXJl", b64(header), b64(claims))
}

fn header() -> Value {
    json!({"alg": "ES256", "kid": "KEY1234567"})
}

fn claims_until(exp: u64) -> Value {
    json!({"iss": "TEAM123456", "iat": NOW - 100, "exp": exp})
}

fn valid(days: u64) -> String {
    jwt(&header(), &claims_until(NOW + days * DAY))
}

/// A vault in memory, shared with the test so it can swap the token between mints.
#[derive(Clone, Default)]
struct MemoryVault {
    slot: Arc<Mutex<Option<Secret>>>,
    fail: bool,
}

impl MemoryVault {
    fn holding(token: &str) -> Self {
        let vault = Self::default();
        vault.put(token);
        vault
    }

    fn put(&self, token: &str) {
        *self.slot.lock().expect("lock") = Some(Secret::new(token.to_owned()));
    }

    fn stored(&self) -> Option<String> {
        self.slot
            .lock()
            .expect("lock")
            .as_ref()
            .map(|s| s.expose_secret().to_owned())
    }
}

impl TokenVault for MemoryVault {
    fn read(&self) -> io::Result<Option<Secret>> {
        if self.fail {
            return Err(io::Error::other("store down"));
        }
        Ok(self.slot.lock().expect("lock").clone())
    }

    fn write(&self, token: &Secret) -> io::Result<()> {
        if self.fail {
            return Err(io::Error::other("store down"));
        }
        *self.slot.lock().expect("lock") = Some(token.clone());
        Ok(())
    }

    fn remove(&self) -> io::Result<bool> {
        Ok(self.slot.lock().expect("lock").take().is_some())
    }
}

#[test]
fn a_valid_stored_token_is_issued_with_its_remaining_lifetime() {
    let raw = valid(30);
    let mut source = StoredTokenSource::with_vault(MemoryVault::holding(&raw), now);
    let issued = source.mint().expect("minted");
    assert_eq!(issued.token.expose_secret(), raw);
    assert_eq!(issued.expires_in, Duration::from_secs(30 * DAY));
}

#[test]
fn an_absent_token_is_a_token_error() {
    let mut source = StoredTokenSource::with_vault(MemoryVault::default(), now);
    assert!(source.mint().is_err());
    assert_eq!(source.issue().map(|_| ()), Err(TokenProblem::Missing));
    let down = MemoryVault {
        fail: true,
        ..MemoryVault::default()
    };
    let source = StoredTokenSource::with_vault(down, now);
    assert_eq!(source.issue().map(|_| ()), Err(TokenProblem::Unreadable));
}

#[test]
fn synthetic_bad_tokens_are_refused() {
    let cases = [
        // expired
        (
            jwt(&header(), &claims_until(NOW - 1)),
            TokenProblem::Invalid(AuthError::Expired),
        ),
        // wrong algorithm
        (
            jwt(
                &json!({"alg": "HS256", "kid": "KEY1234567"}),
                &claims_until(NOW + 30 * DAY),
            ),
            TokenProblem::Invalid(AuthError::Algorithm),
        ),
        // missing kid
        (
            jwt(&json!({"alg": "ES256"}), &claims_until(NOW + 30 * DAY)),
            TokenProblem::Invalid(AuthError::Malformed),
        ),
        // over Apple's lifetime cap
        (
            jwt(
                &header(),
                &json!({"iss": "TEAM123456", "iat": NOW - 100, "exp": NOW - 100 + 15_777_001}),
            ),
            TokenProblem::Invalid(AuthError::LifetimeTooLong),
        ),
        // not a JWT at all
        (
            "not a token".to_owned(),
            TokenProblem::Invalid(AuthError::Malformed),
        ),
    ];
    for (raw, expected) in cases {
        let mut source = StoredTokenSource::with_vault(MemoryVault::holding(&raw), now);
        assert_eq!(source.issue().map(|_| ()), Err(expected));
        assert!(source.mint().is_err());
    }
}

#[test]
fn a_token_inside_the_last_two_hours_counts_as_expired() {
    let edge = NOW + MIN_REMAINING.as_secs();
    let ok = jwt(&header(), &claims_until(edge));
    assert!(check_token(&Secret::new(ok), NOW).is_ok());
    let soon = jwt(&header(), &claims_until(edge - 1));
    assert_eq!(
        check_token(&Secret::new(soon), NOW),
        Err(TokenProblem::ExpiresSoon)
    );
}

#[test]
fn every_mint_reads_the_store_again_so_rotation_needs_no_restart() {
    let vault = MemoryVault::holding(&valid(1));
    let mut source = StoredTokenSource::with_vault(vault.clone(), now);
    assert_eq!(
        source.mint().expect("first").expires_in,
        Duration::from_secs(DAY)
    );
    let newer = valid(30);
    vault.put(&newer);
    let issued = source.mint().expect("second");
    assert_eq!(issued.token.expose_secret(), newer);
    assert_eq!(issued.expires_in, Duration::from_secs(30 * DAY));
    vault.remove().expect("remove");
    assert!(
        source.mint().is_err(),
        "a removed token stops the next mint"
    );
}

#[test]
fn the_token_never_shows_in_debug_or_error_text() {
    let raw = valid(30);
    let vault = MemoryVault::holding(&raw);
    let source = StoredTokenSource::with_vault(vault.clone(), now);
    let issued = source.issue().expect("issued");
    let mut texts = vec![
        format!("{source:?}"),
        format!("{:?}", issued.token),
        format!("{:?}", source.issue().map(|i| i.expires_in)),
    ];
    let expired = jwt(&header(), &claims_until(NOW - 1));
    for problem in [
        check_token(&Secret::new(expired.clone()), NOW).expect_err("expired"),
        TokenProblem::Missing,
        TokenProblem::Unreadable,
        TokenProblem::ExpiresSoon,
    ] {
        texts.push(format!("{problem} {problem:?}"));
    }
    let failed = import(&MemoryVault::default(), expired.as_bytes(), NOW).expect_err("refused");
    texts.push(format!("{failed} {failed:?}"));
    for text in &texts {
        for token in [&raw, &expired] {
            for part in token.split('.') {
                assert!(!text.contains(part), "{text} carries token text");
            }
        }
    }
}

#[test]
fn a_check_reports_the_expiry_without_handing_out_the_token() {
    let info = check_token(&Secret::new(valid(30)), NOW).expect("usable");
    assert_eq!(info.expires_at, NOW + 30 * DAY);
}

#[test]
fn import_stores_a_valid_token_and_drops_the_line_ending() {
    let vault = MemoryVault::default();
    let raw = valid(30);
    let expires = import(&vault, format!("{raw}\r\n").as_bytes(), NOW).expect("stored");
    assert_eq!(expires, NOW + 30 * DAY);
    assert_eq!(vault.stored().as_deref(), Some(raw.as_str()));
}

#[test]
fn import_refuses_bad_input_and_stores_nothing() {
    let raw = valid(30);
    let expired = jwt(&header(), &claims_until(NOW - 1));
    let soon = jwt(&header(), &claims_until(NOW + 60 * 60));
    let inner_space = raw.replacen('.', ". ", 1);
    let cases: Vec<(Vec<u8>, ImportError)> = vec![
        (Vec::new(), ImportError::Empty),
        (b" \r\n\t".to_vec(), ImportError::Empty),
        (vec![b'a'; MAX_INPUT_BYTES + 1], ImportError::TooLong),
        (vec![0xff, 0xfe, b'a'], ImportError::NotText),
        (
            expired.into_bytes(),
            ImportError::Token(TokenProblem::Invalid(AuthError::Expired)),
        ),
        (
            soon.into_bytes(),
            ImportError::Token(TokenProblem::ExpiresSoon),
        ),
        (
            inner_space.into_bytes(),
            ImportError::Token(TokenProblem::Invalid(AuthError::Malformed)),
        ),
    ];
    for (input, expected) in cases {
        let vault = MemoryVault::default();
        assert_eq!(import(&vault, &input, NOW), Err(expected));
        assert!(vault.stored().is_none(), "nothing stored for {expected:?}");
    }
    let down = MemoryVault {
        fail: true,
        ..MemoryVault::default()
    };
    assert_eq!(import(&down, raw.as_bytes(), NOW), Err(ImportError::Store));
}

#[test]
fn a_new_import_replaces_the_old_token() {
    let vault = MemoryVault::holding(&valid(1));
    let newer = valid(60);
    import(&vault, newer.as_bytes(), NOW).expect("stored");
    assert_eq!(vault.stored().as_deref(), Some(newer.as_str()));
}

#[test]
fn stdin_is_read_with_a_bound() {
    let input = vec![b'x'; MAX_INPUT_BYTES * 4];
    let read = read_bounded(input.as_slice()).expect("read");
    assert_eq!(read.len(), MAX_INPUT_BYTES + 1);
    let read = read_bounded(&b"short"[..]).expect("read");
    assert_eq!(read.as_slice(), b"short");
}

#[test]
fn expiry_dates_print_in_utc() {
    assert_eq!(format_utc(0), "1970-01-01 00:00 UTC");
    assert_eq!(format_utc(951_782_400), "2000-02-29 00:00 UTC");
    assert_eq!(format_utc(1_800_000_000), "2027-01-15 08:00 UTC");
    assert_eq!(format_utc(4_102_444_799), "2099-12-31 23:59 UTC");
}

#[test]
fn the_real_entry_name_is_fixed() {
    assert_eq!(TOKEN_TARGET, "Banana/AppleMusic/DeveloperToken");
}

/// The Credential Manager vault under a test-only name, removed again even when the test fails.
#[cfg(windows)]
#[test]
fn credential_vault_round_trip_on_a_test_entry() {
    struct Cleanup(CredentialVault);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = self.0.remove();
        }
    }
    let target = format!(
        "Banana/Test/AppleToken/{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    );
    assert_ne!(target, TOKEN_TARGET);
    let vault = Cleanup(CredentialVault::with_target(target));
    assert!(vault.0.read().expect("read").is_none());

    let raw = valid(30);
    let expires = import(&vault.0, raw.as_bytes(), NOW).expect("stored");
    assert_eq!(expires, NOW + 30 * DAY);

    let mut source = StoredTokenSource::with_vault(vault.0.clone(), now);
    assert_eq!(source.mint().expect("minted").token.expose_secret(), raw);

    assert!(vault.0.remove().expect("remove"));
    assert!(vault.0.read().expect("read").is_none());
    assert!(source.mint().is_err());
}

/// The file a Mac keeps it in, in a folder of the test's own.
#[cfg(target_os = "macos")]
#[test]
fn the_token_of_a_mac_is_in_a_file_only_its_user_can_read() {
    use std::os::unix::fs::PermissionsExt;
    let folder = std::env::temp_dir()
        .join(format!("banana-apple-token-{}", std::process::id()))
        .join("Banana");
    let vault = CredentialVault::in_folder(&folder);
    assert!(vault.read().expect("read").is_none());
    assert!(!vault.remove().expect("nothing there"));

    // The importer makes the folder when Banana never ran.
    let raw = valid(30);
    let expires = import(&vault, raw.as_bytes(), NOW).expect("stored");
    assert_eq!(expires, NOW + 30 * DAY);
    let file = folder.join(TOKEN_FILE);
    let mode = std::fs::metadata(&file).expect("file").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let mut source = StoredTokenSource::with_vault(vault.clone(), now);
    assert_eq!(source.mint().expect("minted").token.expose_secret(), raw);

    // One that others could have written is not used.
    std::fs::set_permissions(&file, PermissionsExt::from_mode(0o644)).expect("mode");
    assert_eq!(source.issue().err(), Some(TokenProblem::Unreadable));

    assert!(vault.remove().expect("remove"));
    assert!(vault.read().expect("read").is_none());
    assert!(source.mint().is_err());
    std::fs::remove_dir_all(folder.parent().expect("parent")).expect("clean");

    // A unit test never reaches the listener's own.
    assert!(CredentialVault::new().read().is_err());
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            walk(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// The Apple private key must never reach Banana: no Rust crate names a key file, parses PEM or PKCS #8 (directly or
/// through ureq's TLS re-exports), or depends on a crate that signs ES256 tokens. This file holds the needles, so it is the
/// one file skipped, by its full path. Every other file must be readable.
#[test]
fn no_rust_crate_reads_a_p8_key_or_parses_pem() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let crates = manifest.parent().expect("crates dir");
    let root = crates.parent().expect("repo root");
    let own = manifest.join("src").join("apple").join("token_tests.rs");
    assert!(own.is_file(), "the scan must know its own path");
    let mut files = vec![root.join("Cargo.toml")];
    walk(crates, &mut files);

    let text_needles = [
        ".p8",
        "authkey_",
        "begin private key",
        "begin ec private key",
        "private key-----",
        "pkcs8",
        "pkcs #8",
        "from_pkcs8",
        "pem::",
        // ureq re-exports PEM parsing and key types from its TLS layer.
        "parse_pem",
        "pemitem",
        "privatekey",
    ];
    let dependency_names = [
        "p256",
        "ecdsa",
        "jsonwebtoken",
        "jwt-simple",
        "pem",
        "pkcs8",
        "sec1",
        "elliptic-curve",
        "ring",
        "openssl",
    ];
    let mut checked = 0;
    let mut skipped_self = false;
    for file in &files {
        let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !matches!(ext, "rs" | "toml") {
            continue;
        }
        if file == &own {
            skipped_self = true;
            continue;
        }
        let text = std::fs::read_to_string(file)
            .unwrap_or_else(|e| panic!("read {} for the key scan: {e}", file.display()));
        checked += 1;
        let mut lower = text.to_lowercase();
        // The Mash invite seal uses aws-lc-rs's X25519 agreement types, whose names hold "privatekey"; it reads no key
        // file. Only these exact uses in that one file are let through, and every needle still applies to the rest of it.
        if file.ends_with(Path::new("banana-listen/src/invite.rs")) {
            for allowed in [
                "agreement::{self, ephemeralprivatekey, privatekey,",
                "private: privatekey,",
                "ephemeralprivatekey::generate(&x25519,",
                "privatekey::generate(&x25519)",
            ] {
                assert!(lower.contains(allowed), "invite.rs no longer has {allowed}");
                lower = lower.replace(allowed, "");
            }
        }
        for needle in text_needles {
            assert!(
                !lower.contains(needle),
                "{} mentions {needle}",
                file.display()
            );
        }
        if ext == "toml" {
            for line in lower.lines() {
                let key = line.split('=').next().unwrap_or("").trim();
                let key = key.trim_end_matches(".workspace");
                assert!(
                    !dependency_names.contains(&key),
                    "{} depends on {key}",
                    file.display()
                );
            }
        }
    }
    assert!(skipped_self, "the scan skipped no file by path");
    assert!(checked > 50, "the scan found only {checked} files");
}

/// A token inside its last [`MIN_REMAINING`] is refused, and that window must be wider than the supervisor's renewal
/// margin. Otherwise a token that passed `mint` could already be inside the margin, and the supervisor would restart the
/// helper again and again while idle, minting the same token each time.
#[test]
fn the_minimum_remaining_lifetime_is_wider_than_the_renewal_margin() {
    let policy = banana_apple::machine::Policy::default();
    assert!(MIN_REMAINING > policy.token_refresh_margin);
    assert!(MIN_REMAINING > policy.token_hard_margin);
}
