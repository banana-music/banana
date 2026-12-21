//! SoundCloud account sign-in worker and Windows Credential Manager token persistence.
//!
//! OAuth tokens stay in Windows Credential Manager (`CRED_PERSIST_LOCAL_MACHINE`), never in plain
//! files. When the broker reports `available: false` (no SoundCloud client key configured), the
//! worker reports `SoundCloudAccountState::Unavailable` so the UI stays honest while paste-a-link
//! mode keeps working.

use std::sync::mpsc;
use std::thread;

use banana_api::{
    ApiError,
    soundcloud::{AccountSession, Authorization, Catalog, Tokens},
};
use banana_core::track::PlainText;
use banana_ipc::{Outbound, SoundCloudAccountReason, SoundCloudAccountState};

use crate::core_thread::CoreMsg;

/// Credential Manager target name for the signed-in SoundCloud account tokens.
pub const SOUNDCLOUD_CREDENTIAL_TARGET: &str = "Banana.SoundCloud.Account";
#[cfg(windows)]
const SOUNDCLOUD_CREDENTIAL_COMMENT: &str = "Banana SoundCloud account session";

/// Current SoundCloud account state sent to the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountStatus {
    pub state: SoundCloudAccountState,
    pub available: bool,
    pub account: Option<PlainText>,
    pub reason: Option<SoundCloudAccountReason>,
}

impl AccountStatus {
    pub const fn unavailable() -> Self {
        Self {
            state: SoundCloudAccountState::Unavailable,
            available: false,
            account: None,
            reason: Some(SoundCloudAccountReason::NotAvailable),
        }
    }

    pub const fn disconnected(reason: Option<SoundCloudAccountReason>) -> Self {
        Self {
            state: SoundCloudAccountState::Disconnected,
            available: true,
            account: None,
            reason,
        }
    }

    pub const fn signing_in() -> Self {
        Self {
            state: SoundCloudAccountState::SigningIn,
            available: true,
            account: None,
            reason: None,
        }
    }

    pub const fn connected(account: Option<PlainText>) -> Self {
        Self {
            state: SoundCloudAccountState::Connected,
            available: true,
            account,
            reason: None,
        }
    }

    pub fn to_outbound(&self) -> Outbound {
        Outbound::SoundCloudAccountStatus {
            state: self.state,
            available: self.available,
            account: self.account.clone(),
            reason: self.reason,
        }
    }
}

/// Commands sent from the core thread to the SoundCloud account worker.
#[derive(Debug)]
pub enum AccountCommand {
    BrokerAvailable(bool),
    StartSignIn,
    Callback(String),
    SignOut,
}

/// Storage boundary for SoundCloud OAuth tokens. Implementations must never write plain files or
/// log token bytes.
pub trait TokenStore: Send {
    fn load(&self) -> Option<Tokens>;
    fn save(&mut self, tokens: &Tokens);
    fn delete(&mut self);
}

/// Persists SoundCloud tokens in Windows Credential Manager (no-op on non-Windows targets).
#[derive(Debug, Default)]
pub struct Win32TokenStore;

#[cfg(windows)]
impl TokenStore for Win32TokenStore {
    fn load(&self) -> Option<Tokens> {
        let bytes = banana_win32::read_generic_credential(SOUNDCLOUD_CREDENTIAL_TARGET)
            .ok()
            .flatten()?;
        Tokens::from_json_bytes(&bytes).ok()
    }

    fn save(&mut self, tokens: &Tokens) {
        if let Ok(bytes) = tokens.to_json_bytes() {
            let _ = banana_win32::write_generic_credential(
                SOUNDCLOUD_CREDENTIAL_TARGET,
                SOUNDCLOUD_CREDENTIAL_COMMENT,
                &bytes,
            );
        }
    }

    fn delete(&mut self) {
        let _ = banana_win32::delete_generic_credential(SOUNDCLOUD_CREDENTIAL_TARGET);
    }
}

#[cfg(not(windows))]
impl TokenStore for Win32TokenStore {
    fn load(&self) -> Option<Tokens> {
        None
    }

    fn save(&mut self, _tokens: &Tokens) {}

    fn delete(&mut self) {}
}

/// Spawns the background SoundCloud account worker for `origin`.
pub fn spawn(origin: &str, tx: mpsc::Sender<CoreMsg>) -> Option<mpsc::Sender<AccountCommand>> {
    let catalog = Catalog::new(origin).ok()?;
    spawn_with_store(catalog, Box::new(Win32TokenStore), tx)
}

pub(crate) fn spawn_with_store(
    catalog: Catalog,
    store: Box<dyn TokenStore>,
    tx: mpsc::Sender<CoreMsg>,
) -> Option<mpsc::Sender<AccountCommand>> {
    let (cmd_tx, cmd_rx) = mpsc::channel();
    thread::Builder::new()
        .name("banana-soundcloud-account".into())
        .spawn(move || {
            let mut state = AccountWorker {
                catalog,
                store,
                pending: None,
                session: None,
                available: false,
                tx,
            };
            while let Ok(command) = cmd_rx.recv() {
                if !state.handle(command) {
                    break;
                }
            }
        })
        .ok()?;
    Some(cmd_tx)
}

struct AccountWorker {
    catalog: Catalog,
    store: Box<dyn TokenStore>,
    pending: Option<Authorization>,
    session: Option<AccountSession>,
    available: bool,
    tx: mpsc::Sender<CoreMsg>,
}

impl AccountWorker {
    fn emit(&self, status: AccountStatus) -> bool {
        self.tx
            .send(CoreMsg::SoundCloudAccountStatus(status))
            .is_ok()
    }

    fn handle(&mut self, command: AccountCommand) -> bool {
        match command {
            AccountCommand::BrokerAvailable(available) => self.on_availability(available),
            AccountCommand::StartSignIn => self.start_sign_in(),
            AccountCommand::Callback(callback) => self.finish_sign_in(&callback),
            AccountCommand::SignOut => self.sign_out(),
        }
    }

    fn on_availability(&mut self, available: bool) -> bool {
        self.available = available;
        if !available {
            self.pending = None;
            if self.session.is_none() {
                return self.emit(AccountStatus::unavailable());
            }
            return true;
        }
        if self.session.is_some() || self.pending.is_some() {
            return true;
        }
        let Some(tokens) = self.store.load() else {
            return self.emit(AccountStatus::disconnected(None));
        };
        let mut session = AccountSession::new(tokens);
        match session.name(&self.catalog) {
            Ok(name) => {
                self.store.save(session.tokens());
                self.session = Some(session);
                self.emit(AccountStatus::connected(Some(name)))
            }
            Err(ApiError::Unauthorized) => {
                self.store.delete();
                self.emit(AccountStatus::disconnected(Some(
                    SoundCloudAccountReason::Expired,
                )))
            }
            Err(_) => self.emit(AccountStatus::disconnected(None)),
        }
    }

    fn start_sign_in(&mut self) -> bool {
        if !self.available {
            return self.emit(AccountStatus::unavailable());
        }
        match self.catalog.begin_sign_in() {
            Ok(authorization) => {
                let url = authorization.url.to_string();
                self.pending = Some(authorization);
                if self.tx.send(CoreMsg::SoundCloudAuthUrl(url)).is_err() {
                    return false;
                }
                self.emit(AccountStatus::signing_in())
            }
            Err(ApiError::Offline) => {
                self.available = false;
                self.emit(AccountStatus::unavailable())
            }
            Err(_) => self.emit(AccountStatus::disconnected(Some(
                SoundCloudAccountReason::Failed,
            ))),
        }
    }

    fn finish_sign_in(&mut self, callback: &str) -> bool {
        if self.pending.is_none() {
            return true;
        }
        match self.catalog.finish_sign_in(&mut self.pending, callback) {
            Ok(tokens) => {
                self.store.save(&tokens);
                let mut session = AccountSession::new(tokens);
                match session.name(&self.catalog) {
                    Ok(name) => {
                        self.store.save(session.tokens());
                        self.session = Some(session);
                        self.emit(AccountStatus::connected(Some(name)))
                    }
                    Err(ApiError::Unauthorized) => {
                        self.store.delete();
                        self.emit(AccountStatus::disconnected(Some(
                            SoundCloudAccountReason::Failed,
                        )))
                    }
                    Err(_) => {
                        self.session = Some(session);
                        self.emit(AccountStatus::connected(None))
                    }
                }
            }
            Err(ApiError::Cancelled) => self.emit(AccountStatus::disconnected(Some(
                SoundCloudAccountReason::Cancelled,
            ))),
            Err(_) => {
                if self.pending.is_some() {
                    // Invalid or forged callback: keep sign-in pending until the real callback arrives.
                    return true;
                }
                self.emit(AccountStatus::disconnected(Some(
                    SoundCloudAccountReason::Failed,
                )))
            }
        }
    }

    fn sign_out(&mut self) -> bool {
        self.pending = None;
        self.store.delete();
        if let Some(session) = self.session.take() {
            let _ = session.disconnect(&self.catalog);
        }
        if self.available {
            self.emit(AccountStatus::disconnected(None))
        } else {
            self.emit(AccountStatus::unavailable())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    #[derive(Clone, Default)]
    struct MemoryStore(Arc<Mutex<Option<Vec<u8>>>>);

    impl TokenStore for MemoryStore {
        fn load(&self) -> Option<Tokens> {
            let guard = self.0.lock().ok()?;
            let bytes = guard.as_ref()?;
            Tokens::from_json_bytes(bytes).ok()
        }

        fn save(&mut self, tokens: &Tokens) {
            if let Ok(bytes) = tokens.to_json_bytes()
                && let Ok(mut guard) = self.0.lock()
            {
                *guard = Some(bytes.to_vec());
            }
        }

        fn delete(&mut self) {
            if let Ok(mut guard) = self.0.lock() {
                *guard = None;
            }
        }
    }

    #[test]
    fn unavailable_broker_reports_not_available_honestly() {
        let catalog = Catalog::new("https://banana-soundcloud.example.test").unwrap();
        let (tx, rx) = mpsc::channel();
        let worker = spawn_with_store(catalog, Box::new(MemoryStore::default()), tx).unwrap();

        worker.send(AccountCommand::BrokerAvailable(false)).unwrap();
        let msg = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(
            msg,
            CoreMsg::SoundCloudAccountStatus(AccountStatus {
                state: SoundCloudAccountState::Unavailable,
                available: false,
                account: None,
                reason: Some(SoundCloudAccountReason::NotAvailable),
            })
        ));

        worker.send(AccountCommand::StartSignIn).unwrap();
        let msg = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(
            msg,
            CoreMsg::SoundCloudAccountStatus(AccountStatus {
                state: SoundCloudAccountState::Unavailable,
                available: false,
                ..
            })
        ));
    }

    #[test]
    fn sign_out_clears_stored_tokens_even_when_broker_is_unavailable() {
        let catalog = Catalog::new("https://banana-soundcloud.example.test").unwrap();
        let store = MemoryStore::default();
        let saved = Tokens::from_json_bytes(
            br#"{"access_token":"tok-1","refresh_token":"ref-1","expires_in":3600}"#,
        )
        .unwrap();
        store.clone().save(&saved);
        assert!(store.load().is_some());

        let (tx, rx) = mpsc::channel();
        let worker = spawn_with_store(catalog, Box::new(store.clone()), tx).unwrap();
        worker.send(AccountCommand::SignOut).unwrap();
        let msg = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(
            msg,
            CoreMsg::SoundCloudAccountStatus(AccountStatus {
                state: SoundCloudAccountState::Unavailable,
                account: None,
                ..
            })
        ));
        assert!(store.load().is_none());
    }

    #[test]
    fn soundcloud_auth_url_accepts_only_secure_soundcloud_authorize() {
        assert!(
            crate::config::soundcloud_auth_url(
                "https://secure.soundcloud.com/authorize?client_id=abc&state=xyz"
            )
            .is_some()
        );
        for bad in [
            "http://secure.soundcloud.com/authorize?client_id=abc",
            "https://evil.example/authorize?client_id=abc",
            "https://secure.soundcloud.com/other?client_id=abc",
            "https://secure.soundcloud.com/authorize?client_id=abc#frag",
            "https://secure.soundcloud.com/authorize?client_id=abc&x=bad space",
        ] {
            assert!(crate::config::soundcloud_auth_url(bad).is_none(), "{bad}");
        }
    }
}
