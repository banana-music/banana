//! banana-auth: developer and user token separation, BYO validation, credential store. Lane: Orca.

#[cfg(test)]
mod helper_tests;
mod session;
mod store;
#[cfg(test)]
mod tests;
mod token;

pub use session::{AuthSession, AuthStatus};
pub use store::{CredentialKey, CredentialKind, CredentialStore, MemoryCredentialStore, StoreKind};
pub use token::{
    CLOCK_SKEW_S, DeveloperToken, DeveloperTokenClaims, MAX_DEV_TOKEN_LIFETIME_S,
    MAX_HELPER_TOKEN_BYTES, MusicUserToken, validate_byo_developer_token,
    validate_helper_developer_token,
};

/// Failures from token handling and the credential store. Display strings never
/// include token values, account ids or other payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    #[error("token is not a well-formed JWT")]
    Malformed,
    #[error("token algorithm is not ES256")]
    Algorithm,
    #[error("token is expired or expires within a minute")]
    Expired,
    #[error("token is issued in the future")]
    NotYetValid,
    #[error("token lifetime exceeds the Apple maximum")]
    LifetimeTooLong,
    #[error("token has no origin claim")]
    MissingOrigin,
    #[error("token origin does not match this app")]
    OriginMismatch,
    #[error("user token is invalid")]
    BadUserToken,
    #[error("credential store failure")]
    Store,
    #[error("account switch is awaiting cleanup")]
    AccountSwitchPending,
}

/// Warning shown when credentials live only in memory for this session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthWarning {
    CredentialsNotPersisted,
}
