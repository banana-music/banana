//! The stored Apple Music developer token: kept in Windows Credential Manager, or on a Mac in a file of its own, as the key of
//! a Banana account is (`mac_secret.rs`), and handed to the helper supervisor. The helper prefers the token of Apple's web
//! player, so this one is its fallback (docs/apple-music.md).
//!
//! The Apple private key file that signs the token never reaches Banana. The owner mints a token on their own PC with
//! `apps/apple-player/scripts/mint-token.mjs`, which pipes it into the `banana-musickit-token` importer. Banana only reads the
//! stored token, checks its shape and lifetime, and gives it to the supervisor when the helper is configured. Rotation needs
//! no restart of Banana: the supervisor's planned restart before expiry calls [`StoredTokenSource::mint`] again, which picks
//! up a newer token if the owner stored one.
//!
//! The token is a [`Secret`] from the moment it is read. It never appears in `Debug` output, an error or a log line.

use std::fmt;
use std::io;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(target_os = "macos")]
use crate::mac_secret;
use banana_apple::supervisor::{IssuedToken, TokenError, TokenSource};
use banana_auth::{
    AuthError, DeveloperToken, MAX_HELPER_TOKEN_BYTES, validate_helper_developer_token,
};
use banana_core::secret::Secret;
use zeroize::Zeroizing;

/// The Credential Manager entry that holds the token.
pub const TOKEN_TARGET: &str = "Banana/AppleMusic/DeveloperToken";
/// The file that holds it on a Mac, in Banana's data folder.
#[cfg(target_os = "macos")]
pub const TOKEN_FILE: &str = "Banana.AppleMusic.DeveloperToken";
/// What keeps the token, for the importer's messages.
pub const TOKEN_KEEPER: &str = if cfg!(target_os = "macos") {
    "macOS"
} else {
    "Windows Credential Manager"
};
/// Shown next to the entry in Windows' Credential Manager.
pub const TOKEN_COMMENT: &str = "Banana: Apple Music developer token";
/// A token with less time left than this is treated as expired. The supervisor renews an hour before expiry
/// (`Policy::token_refresh_margin`); a token inside that hour would make it restart the helper again and again while idle.
pub const MIN_REMAINING: Duration = Duration::from_secs(2 * 3600);
/// A token with less time left than this shows `tokenExpiring` on the Apple card: a week before it falls under
/// [`MIN_REMAINING`] and Banana stops using it, so there is time to import a new one.
pub const EXPIRY_WARNING: Duration = Duration::from_secs(MIN_REMAINING.as_secs() + 7 * 24 * 3600);
/// The most the importer reads from stdin before giving up: a token plus a little room for a line ending.
pub const MAX_INPUT_BYTES: usize = MAX_HELPER_TOKEN_BYTES + 16;

/// Where the token is kept. The real one is [`CredentialVault`]; tests use memory.
pub trait TokenVault: Send + 'static {
    fn read(&self) -> io::Result<Option<Secret>>;
    fn write(&self, token: &Secret) -> io::Result<()>;
    /// `false` when there was nothing to remove.
    fn remove(&self) -> io::Result<bool>;
}

/// The token in Windows Credential Manager under [`TOKEN_TARGET`], for this Windows user on this PC.
#[cfg(not(target_os = "macos"))]
#[derive(Debug, Clone)]
pub struct CredentialVault {
    target: String,
}

/// The token in [`TOKEN_FILE`], for this user of this Mac.
#[cfg(target_os = "macos")]
#[derive(Debug, Clone)]
pub struct CredentialVault {
    /// `None` when macOS names no home folder.
    file: Option<std::path::PathBuf>,
}

#[cfg(target_os = "macos")]
impl CredentialVault {
    pub fn new() -> Self {
        Self {
            file: mac_secret::folder().map(|folder| folder.join(TOKEN_FILE)),
        }
    }

    /// A folder of the test's own.
    #[cfg(test)]
    pub(crate) fn in_folder(folder: &std::path::Path) -> Self {
        Self {
            file: Some(folder.join(TOKEN_FILE)),
        }
    }

    fn file(&self) -> io::Result<&std::path::Path> {
        self.file
            .as_deref()
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }
}

#[cfg(not(target_os = "macos"))]
impl CredentialVault {
    pub fn new() -> Self {
        Self {
            target: TOKEN_TARGET.to_owned(),
        }
    }

    /// Another entry name, for tests that must not touch the real one.
    #[cfg(test)]
    pub(crate) fn with_target(target: impl Into<String>) -> Self {
        Self {
            target: target.into(),
        }
    }
}

impl Default for CredentialVault {
    fn default() -> Self {
        Self::new()
    }
}

/// A value that is not UTF-8 was not written by the importer: report it as unreadable, never decode it lossily.
#[cfg(any(windows, target_os = "macos"))]
fn text(bytes: &[u8]) -> io::Result<Secret> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "stored token is not text"))?;
    Ok(Secret::new(text.to_owned()))
}

#[cfg(windows)]
impl TokenVault for CredentialVault {
    fn read(&self) -> io::Result<Option<Secret>> {
        let Some(bytes) = banana_win32::read_generic_credential(&self.target)? else {
            return Ok(None);
        };
        text(&bytes).map(Some)
    }

    fn write(&self, token: &Secret) -> io::Result<()> {
        banana_win32::write_generic_credential(
            &self.target,
            TOKEN_COMMENT,
            token.expose_secret().as_bytes(),
        )
    }

    fn remove(&self) -> io::Result<bool> {
        banana_win32::delete_generic_credential(&self.target)
    }
}

#[cfg(target_os = "macos")]
impl TokenVault for CredentialVault {
    fn read(&self) -> io::Result<Option<Secret>> {
        mac_secret::read(self.file()?)?
            .map(|bytes| text(&bytes))
            .transpose()
    }

    fn write(&self, token: &Secret) -> io::Result<()> {
        let file = self.file()?;
        // The importer can run before Banana ever did.
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        mac_secret::write(file, token.expose_secret().as_bytes())
    }

    fn remove(&self) -> io::Result<bool> {
        let file = self.file()?;
        let was_there = file.symlink_metadata().is_ok();
        mac_secret::delete(file)?;
        Ok(was_there)
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
impl TokenVault for CredentialVault {
    fn read(&self) -> io::Result<Option<Secret>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn write(&self, _token: &Secret) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn remove(&self) -> io::Result<bool> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Why a stored or offered token cannot be used. The text never contains token material.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenProblem {
    /// Nothing is stored.
    Missing,
    /// The store could not be read, or holds something that is not text.
    Unreadable,
    /// The token's shape or times fail the helper check.
    Invalid(AuthError),
    /// Valid, but less than [`MIN_REMAINING`] is left.
    ExpiresSoon,
}

impl fmt::Display for TokenProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("no Apple Music developer token is stored"),
            Self::Unreadable => {
                f.write_str("the stored Apple Music developer token could not be read")
            }
            Self::Invalid(error) => {
                write!(f, "the Apple Music developer token is not usable: {error}")
            }
            Self::ExpiresSoon => {
                f.write_str("the Apple Music developer token expires within two hours")
            }
        }
    }
}

/// What a token check found, without the token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenInfo {
    /// Seconds since the Unix epoch.
    pub expires_at: u64,
}

/// The helper check plus the minimum remaining lifetime.
pub fn check_token(token: &Secret, now_s: u64) -> Result<TokenInfo, TokenProblem> {
    let developer = DeveloperToken::new(token.clone());
    let claims =
        validate_helper_developer_token(&developer, now_s).map_err(TokenProblem::Invalid)?;
    if claims.expires_at < now_s.saturating_add(MIN_REMAINING.as_secs()) {
        return Err(TokenProblem::ExpiresSoon);
    }
    Ok(TokenInfo {
        expires_at: claims.expires_at,
    })
}

/// Seconds since the Unix epoch, from the system clock.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The [`TokenSource`] the Apple helper supervisor uses: every `mint` reads the stored token again and checks it.
pub struct StoredTokenSource<V: TokenVault = CredentialVault> {
    vault: V,
    clock: fn() -> u64,
}

impl StoredTokenSource<CredentialVault> {
    pub fn new() -> Self {
        Self::with_vault(CredentialVault::new(), unix_now)
    }
}

impl Default for StoredTokenSource<CredentialVault> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V: TokenVault> StoredTokenSource<V> {
    pub fn with_vault(vault: V, clock: fn() -> u64) -> Self {
        Self { vault, clock }
    }

    /// The token and its remaining lifetime, or why there is none.
    pub fn issue(&self) -> Result<IssuedToken, TokenProblem> {
        let now = (self.clock)();
        let token = self
            .vault
            .read()
            .map_err(|_| TokenProblem::Unreadable)?
            .ok_or(TokenProblem::Missing)?;
        let info = check_token(&token, now)?;
        Ok(IssuedToken {
            token,
            expires_in: Duration::from_secs(info.expires_at.saturating_sub(now)),
        })
    }
}

impl<V: TokenVault> fmt::Debug for StoredTokenSource<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredTokenSource").finish_non_exhaustive()
    }
}

impl<V: TokenVault> TokenSource for StoredTokenSource<V> {
    fn mint(&mut self) -> Result<IssuedToken, TokenError> {
        self.issue().map_err(|_| TokenError)
    }
}

/// Why the importer did not store a token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportError {
    /// Nothing, or only whitespace, came in.
    Empty,
    /// More than [`MAX_INPUT_BYTES`] came in.
    TooLong,
    /// The input is not text.
    NotText,
    Token(TokenProblem),
    /// [`TOKEN_KEEPER`] refused the write.
    Store,
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("no token came in on standard input"),
            Self::TooLong => f.write_str("the input is longer than any developer token"),
            Self::NotText => f.write_str("the input is not text"),
            Self::Token(problem) => problem.fmt(f),
            Self::Store => write!(f, "{TOKEN_KEEPER} refused to store the token"),
        }
    }
}

/// Checks a token that came in on stdin and stores it. Surrounding whitespace (a line ending from the pipe) is dropped;
/// whitespace inside fails the check. Returns the token's expiry, in seconds since the Unix epoch.
pub fn import(vault: &dyn TokenVault, input: &[u8], now_s: u64) -> Result<u64, ImportError> {
    if input.len() > MAX_INPUT_BYTES {
        return Err(ImportError::TooLong);
    }
    let text = std::str::from_utf8(input).map_err(|_| ImportError::NotText)?;
    let trimmed = text.trim_matches(|c: char| c.is_ascii_whitespace());
    if trimmed.is_empty() {
        return Err(ImportError::Empty);
    }
    let token = Secret::new(trimmed.to_owned());
    let info = check_token(&token, now_s).map_err(ImportError::Token)?;
    vault.write(&token).map_err(|_| ImportError::Store)?;
    Ok(info.expires_at)
}

/// Reads at most [`MAX_INPUT_BYTES`] + 1 bytes, so an endless pipe cannot fill memory, into a buffer that is wiped on drop.
pub fn read_bounded(mut reader: impl io::Read) -> io::Result<Zeroizing<Vec<u8>>> {
    let mut buffer = Zeroizing::new(vec![0u8; MAX_INPUT_BYTES + 1]);
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    let mut out = Zeroizing::new(Vec::with_capacity(filled));
    out.extend_from_slice(&buffer[..filled]);
    Ok(out)
}

/// A Unix time as `YYYY-MM-DD HH:MM UTC`, for the importer's one line of output.
pub fn format_utc(unix_s: u64) -> String {
    let days = unix_s / 86_400;
    let rest = unix_s % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rest / 3600,
        (rest % 3600) / 60
    )
}

/// Days since 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's `civil_from_days`, for non-negative days).
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}
