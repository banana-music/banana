use crate::store::{
    CredentialKey, CredentialKind, CredentialStore, MemoryCredentialStore, StoreKind,
};
use crate::token::{
    CLOCK_SKEW_S, DeveloperToken, MAX_DEV_TOKEN_LIFETIME_S, MusicUserToken,
    validate_byo_developer_token,
};
use crate::{AuthError, AuthSession, AuthStatus, AuthWarning};
use banana_core::account::{AccountEvidence, AccountMatch, AccountScoped, WipeReason};
use banana_core::ids::{AccountId, StorefrontId};
use banana_core::secret::Secret;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

const NOW: u64 = 1_800_000_000;
const ORIGIN: &str = "https://player.banana.example";

fn b64(value: serde_json::Value) -> String {
    URL_SAFE_NO_PAD.encode(serde_json::to_vec(&value).expect("json encodes"))
}

fn jwt(header: serde_json::Value, claims: serde_json::Value) -> String {
    format!(
        "{}.{}.{sig}",
        b64(header),
        b64(claims),
        sig = "c2lnbmF0dXJl"
    )
}

fn valid_claims() -> serde_json::Value {
    serde_json::json!({
        "iss": "TEAM123456",
        "iat": NOW - 100,
        "exp": NOW + 3_600,
        "origin": [ORIGIN],
    })
}

fn valid_token() -> DeveloperToken {
    DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "ES256", "kid": "KEY1234567"}),
        valid_claims(),
    )))
}

fn evidence(storefront: &str, fingerprint: Option<&str>) -> AccountEvidence {
    AccountEvidence {
        storefront: StorefrontId::new(storefront).expect("valid storefront"),
        library_fingerprint: fingerprint.map(str::to_owned),
    }
}

#[test]
fn user_token_rejects_empty_whitespace_and_oversize() {
    assert_eq!(
        MusicUserToken::new(Secret::new(String::new())).unwrap_err(),
        AuthError::BadUserToken
    );
    assert_eq!(
        MusicUserToken::new(Secret::new("abc def".to_owned())).unwrap_err(),
        AuthError::BadUserToken
    );
    assert_eq!(
        MusicUserToken::new(Secret::new("abc\ndef".to_owned())).unwrap_err(),
        AuthError::BadUserToken
    );
    assert_eq!(
        MusicUserToken::new(Secret::new("x".repeat(4097))).unwrap_err(),
        AuthError::BadUserToken
    );
    assert!(MusicUserToken::new(Secret::new("x".repeat(4096))).is_ok());
    assert!(MusicUserToken::new(Secret::new("token-value_123".to_owned())).is_ok());
}

#[test]
fn token_debug_output_is_redacted() {
    let user =
        MusicUserToken::new(Secret::new("super-secret-user-token".to_owned())).expect("valid");
    let shown = format!("{user:?}");
    assert!(!shown.contains("super-secret-user-token"));
    assert!(shown.contains("REDACTED"));

    let developer = valid_token();
    let shown = format!("{developer:?}");
    assert!(!shown.contains("TEAM123456"));
    assert!(shown.contains("REDACTED"));
}

#[test]
fn valid_developer_token_returns_claims() {
    let claims = validate_byo_developer_token(&valid_token(), ORIGIN, NOW).expect("token accepted");
    assert_eq!(claims.team_id, "TEAM123456");
    assert_eq!(claims.key_id, "KEY1234567");
    assert_eq!(claims.issued_at, NOW - 100);
    assert_eq!(claims.expires_at, NOW + 3_600);
    assert_eq!(claims.origins, vec![ORIGIN.to_owned()]);
}

#[test]
fn malformed_tokens_fail_with_malformed() {
    let two_parts = DeveloperToken::new(Secret::new("abc.def".to_owned()));
    assert_eq!(
        validate_byo_developer_token(&two_parts, ORIGIN, NOW),
        Err(AuthError::Malformed)
    );

    let four_parts = DeveloperToken::new(Secret::new("a.b.c.d".to_owned()));
    assert_eq!(
        validate_byo_developer_token(&four_parts, ORIGIN, NOW),
        Err(AuthError::Malformed)
    );

    let bad_base64 = DeveloperToken::new(Secret::new("!!!.@@@.sig".to_owned()));
    assert_eq!(
        validate_byo_developer_token(&bad_base64, ORIGIN, NOW),
        Err(AuthError::Malformed)
    );

    let missing_kid = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "ES256"}),
        valid_claims(),
    )));
    assert_eq!(
        validate_byo_developer_token(&missing_kid, ORIGIN, NOW),
        Err(AuthError::Malformed)
    );

    let empty_kid = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "ES256", "kid": ""}),
        valid_claims(),
    )));
    assert_eq!(
        validate_byo_developer_token(&empty_kid, ORIGIN, NOW),
        Err(AuthError::Malformed)
    );
}

#[test]
fn non_es256_algorithm_is_rejected() {
    let token = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "RS256", "kid": "KEY"}),
        valid_claims(),
    )));
    assert_eq!(
        validate_byo_developer_token(&token, ORIGIN, NOW),
        Err(AuthError::Algorithm)
    );

    let token = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"kid": "KEY"}),
        valid_claims(),
    )));
    assert_eq!(
        validate_byo_developer_token(&token, ORIGIN, NOW),
        Err(AuthError::Algorithm)
    );
}

#[test]
fn expiry_and_issue_time_boundaries_hold() {
    let at_limit = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "ES256", "kid": "K"}),
        serde_json::json!({"iss": "T", "iat": NOW - 10, "exp": NOW + 60, "origin": [ORIGIN]}),
    )));
    assert_eq!(
        validate_byo_developer_token(&at_limit, ORIGIN, NOW),
        Err(AuthError::Expired)
    );

    let just_valid = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "ES256", "kid": "K"}),
        serde_json::json!({"iss": "T", "iat": NOW - 10, "exp": NOW + 61, "origin": [ORIGIN]}),
    )));
    assert!(validate_byo_developer_token(&just_valid, ORIGIN, NOW).is_ok());

    let future_issue = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "ES256", "kid": "K"}),
        serde_json::json!({"iss": "T", "iat": NOW + CLOCK_SKEW_S + 1, "exp": NOW + 3_600, "origin": [ORIGIN]}),
    )));
    assert_eq!(
        validate_byo_developer_token(&future_issue, ORIGIN, NOW),
        Err(AuthError::NotYetValid)
    );

    let skew_limit = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "ES256", "kid": "K"}),
        serde_json::json!({"iss": "T", "iat": NOW + CLOCK_SKEW_S, "exp": NOW + 3_600, "origin": [ORIGIN]}),
    )));
    assert!(validate_byo_developer_token(&skew_limit, ORIGIN, NOW).is_ok());
}

#[test]
fn lifetime_over_apple_maximum_is_rejected() {
    let exact = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "ES256", "kid": "K"}),
        serde_json::json!({
            "iss": "T",
            "iat": NOW,
            "exp": NOW + MAX_DEV_TOKEN_LIFETIME_S,
            "origin": [ORIGIN],
        }),
    )));
    assert!(validate_byo_developer_token(&exact, ORIGIN, NOW).is_ok());

    let too_long = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "ES256", "kid": "K"}),
        serde_json::json!({
            "iss": "T",
            "iat": NOW,
            "exp": NOW + MAX_DEV_TOKEN_LIFETIME_S + 1,
            "origin": [ORIGIN],
        }),
    )));
    assert_eq!(
        validate_byo_developer_token(&too_long, ORIGIN, NOW),
        Err(AuthError::LifetimeTooLong)
    );
}

#[test]
fn origin_claim_matches_exactly() {
    let missing = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "ES256", "kid": "K"}),
        serde_json::json!({"iss": "T", "iat": NOW - 10, "exp": NOW + 3_600}),
    )));
    assert_eq!(
        validate_byo_developer_token(&missing, ORIGIN, NOW),
        Err(AuthError::MissingOrigin)
    );

    let empty = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "ES256", "kid": "K"}),
        serde_json::json!({"iss": "T", "iat": NOW - 10, "exp": NOW + 3_600, "origin": []}),
    )));
    assert_eq!(
        validate_byo_developer_token(&empty, ORIGIN, NOW),
        Err(AuthError::MissingOrigin)
    );

    let wildcard = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "ES256", "kid": "K"}),
        serde_json::json!({"iss": "T", "iat": NOW - 10, "exp": NOW + 3_600, "origin": ["*"]}),
    )));
    assert_eq!(
        validate_byo_developer_token(&wildcard, ORIGIN, NOW),
        Err(AuthError::OriginMismatch)
    );

    let prefix = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "ES256", "kid": "K"}),
        serde_json::json!({
            "iss": "T",
            "iat": NOW - 10,
            "exp": NOW + 3_600,
            "origin": ["https://player.banana.example.evil.test"],
        }),
    )));
    assert_eq!(
        validate_byo_developer_token(&prefix, ORIGIN, NOW),
        Err(AuthError::OriginMismatch)
    );

    let scheme = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "ES256", "kid": "K"}),
        serde_json::json!({
            "iss": "T",
            "iat": NOW - 10,
            "exp": NOW + 3_600,
            "origin": ["http://player.banana.example"],
        }),
    )));
    assert_eq!(
        validate_byo_developer_token(&scheme, ORIGIN, NOW),
        Err(AuthError::OriginMismatch)
    );

    let second_of_many = DeveloperToken::new(Secret::new(jwt(
        serde_json::json!({"alg": "ES256", "kid": "K"}),
        serde_json::json!({
            "iss": "T",
            "iat": NOW - 10,
            "exp": NOW + 3_600,
            "origin": ["https://other.example", ORIGIN],
        }),
    )));
    assert!(validate_byo_developer_token(&second_of_many, ORIGIN, NOW).is_ok());
}

#[test]
fn memory_store_crud_and_account_delete() {
    let (mut store, warning) = MemoryCredentialStore::new();
    assert_eq!(warning, AuthWarning::CredentialsNotPersisted);
    assert_eq!(store.kind(), StoreKind::MemoryFallback);

    let a = AccountId::new("account-a").expect("valid id");
    let b = AccountId::new("account-b").expect("valid id");
    let user_key = CredentialKey {
        account: a.clone(),
        kind: CredentialKind::MusicUserToken,
    };
    let dev_key = CredentialKey {
        account: a.clone(),
        kind: CredentialKind::DeveloperToken,
    };
    let other_key = CredentialKey {
        account: b.clone(),
        kind: CredentialKind::MusicUserToken,
    };
    assert!(store.get(&user_key).expect("get works").is_none());
    store
        .put(&user_key, &Secret::new("u1".to_owned()))
        .expect("put works");
    store
        .put(&dev_key, &Secret::new("d1".to_owned()))
        .expect("put works");
    store
        .put(&other_key, &Secret::new("u2".to_owned()))
        .expect("put works");
    assert!(store.get(&user_key).expect("get works").is_some());
    store.delete(&dev_key).expect("delete works");
    assert!(store.get(&dev_key).expect("get works").is_none());
    store.delete_account(&a).expect("delete_account works");
    assert!(store.get(&user_key).expect("get works").is_none());
    assert!(store.get(&other_key).expect("get works").is_some());
}

#[test]
fn first_authorize_is_confirmed_and_active() {
    let (store, _) = MemoryCredentialStore::new();
    let mut session = AuthSession::new(store);
    assert_eq!(session.status(), AuthStatus::SignedOut);
    assert!(session.account().is_none());
    session.set_developer_token(valid_token());
    assert_eq!(session.status(), AuthStatus::SignedOut);

    let user = MusicUserToken::new(Secret::new("listener-token-1".to_owned())).expect("valid");
    let matched = session
        .authorize(user, evidence("us", Some("abc123")))
        .expect("authorize works");
    assert_eq!(matched, AccountMatch::Confirmed);
    assert_eq!(session.status(), AuthStatus::Active);
    assert!(session.account().is_some());
    let pair = session.credentials().expect("credentials exist");
    assert!(!pair.0.secret().expose_secret().is_empty());
    assert_eq!(pair.1.secret().expose_secret(), "listener-token-1");

    let shown = format!("{session:?}");
    assert!(!shown.contains("listener-token-1"));
    assert!(shown.contains("has_user_token: true"));
}

#[test]
fn matching_evidence_keeps_account_and_mismatch_rotates() {
    let (store, _) = MemoryCredentialStore::new();
    let mut session = AuthSession::new(store);
    session.set_developer_token(valid_token());
    let token = |value: &str| MusicUserToken::new(Secret::new(value.to_owned())).expect("valid");

    session
        .authorize(token("first-token"), evidence("us", Some("hash-a")))
        .expect("authorize works");
    let first_account = session.account().cloned().expect("account exists");

    let same = session
        .authorize(token("second-token"), evidence("us", Some("hash-a")))
        .expect("reauth works");
    assert_eq!(same, AccountMatch::Confirmed);
    assert_eq!(session.account().cloned(), Some(first_account.clone()));
    assert_eq!(
        session
            .credentials()
            .expect("creds")
            .1
            .secret()
            .expose_secret(),
        "second-token"
    );

    let different = session
        .authorize(token("third-token"), evidence("us", Some("hash-b")))
        .expect("reauth works");
    assert_eq!(different, AccountMatch::Different);
    assert_eq!(session.account(), Some(&first_account));
    assert_eq!(session.status(), AuthStatus::Suspended);
    assert!(session.credentials().is_none());
    session.wipe_account_state(WipeReason::AccountChanged);
    assert_ne!(session.account().cloned(), Some(first_account.clone()));
    assert_eq!(session.status(), AuthStatus::Active);
    assert_eq!(
        session
            .credentials()
            .expect("creds")
            .1
            .secret()
            .expose_secret(),
        "third-token"
    );

    let unknown = session
        .authorize(token("fourth-token"), evidence("us", None))
        .expect("reauth works");
    assert_eq!(unknown, AccountMatch::Unknown);
    session.wipe_account_state(WipeReason::AccountUnmatched);
    assert_eq!(session.status(), AuthStatus::Active);
}

#[test]
fn storefront_travel_wipes_to_a_new_account() {
    let (store, _) = MemoryCredentialStore::new();
    let mut session = AuthSession::new(store);
    let token = |value: &str| MusicUserToken::new(Secret::new(value.to_owned())).expect("valid");
    session
        .authorize(token("t1"), evidence("us", Some("hash-a")))
        .expect("authorize works");
    let first = session.account().cloned().expect("account exists");
    let verdict = session
        .authorize(token("t2"), evidence("br", Some("hash-a")))
        .expect("reauth works");
    assert_eq!(verdict, AccountMatch::Different);
    session.wipe_account_state(WipeReason::AccountChanged);
    assert_ne!(session.account().cloned(), Some(first));
}

#[test]
fn suspend_hides_credentials_and_reauth_reactivates() {
    let (store, _) = MemoryCredentialStore::new();
    let mut session = AuthSession::new(store);
    session.set_developer_token(valid_token());
    let user = || MusicUserToken::new(Secret::new("listener-token".to_owned())).expect("valid");
    session
        .authorize(user(), evidence("us", Some("hash-a")))
        .expect("authorize works");

    session.suspend();
    assert_eq!(session.status(), AuthStatus::Suspended);
    assert!(session.credentials().is_none());

    let verdict = session
        .authorize(user(), evidence("us", Some("hash-a")))
        .expect("reauth works");
    assert_eq!(verdict, AccountMatch::Confirmed);
    assert_eq!(session.status(), AuthStatus::Active);
    assert!(session.credentials().is_some());
}

#[derive(Debug, Default)]
struct ProbeStore {
    inner: MemoryCredentialStore,
    deleted_accounts: std::rc::Rc<std::cell::RefCell<Vec<AccountId>>>,
}

impl CredentialStore for ProbeStore {
    fn kind(&self) -> StoreKind {
        self.inner.kind()
    }

    fn get(&self, key: &CredentialKey) -> Result<Option<Secret>, AuthError> {
        self.inner.get(key)
    }

    fn put(&mut self, key: &CredentialKey, value: &Secret) -> Result<(), AuthError> {
        self.inner.put(key, value)
    }

    fn delete(&mut self, key: &CredentialKey) -> Result<(), AuthError> {
        self.inner.delete(key)
    }

    fn delete_account(&mut self, account: &AccountId) -> Result<(), AuthError> {
        self.deleted_accounts.borrow_mut().push(account.clone());
        self.inner.delete_account(account)
    }
}

#[test]
fn account_wipe_deletes_store_entries_and_tokens() {
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut session = AuthSession::new(ProbeStore {
        inner: MemoryCredentialStore::default(),
        deleted_accounts: log.clone(),
    });
    session.set_developer_token(valid_token());
    let user = MusicUserToken::new(Secret::new("listener-token".to_owned())).expect("valid");
    session
        .authorize(user, evidence("us", Some("hash-a")))
        .expect("authorize works");
    let account = session.account().cloned().expect("account exists");

    session.wipe_account_state(WipeReason::SignOut);
    assert_eq!(session.status(), AuthStatus::SignedOut);
    assert!(session.account().is_none());
    assert!(session.credentials().is_none());
    assert_eq!(log.borrow().as_slice(), &[account]);
}

#[test]
fn mismatched_reauth_deletes_the_previous_account_from_the_store() {
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut session = AuthSession::new(ProbeStore {
        inner: MemoryCredentialStore::default(),
        deleted_accounts: log.clone(),
    });
    let token = |value: &str| MusicUserToken::new(Secret::new(value.to_owned())).expect("valid");
    session
        .authorize(token("t1"), evidence("us", Some("hash-a")))
        .expect("authorize works");
    let first = session.account().cloned().expect("account exists");
    let verdict = session
        .authorize(token("t2"), evidence("us", Some("hash-b")))
        .expect("reauth works");
    assert_eq!(verdict, AccountMatch::Different);
    assert!(log.borrow().is_empty());
    session.wipe_account_state(WipeReason::AccountChanged);
    assert_eq!(log.borrow().as_slice(), &[first]);
}

#[derive(Debug, Default)]
struct ScriptState {
    inner: MemoryCredentialStore,
    put_calls: usize,
    delete_account_calls: usize,
    fail_put_on_call: Option<usize>,
    fail_delete_account_on_call: Option<usize>,
    deleted_accounts: Vec<AccountId>,
}

#[derive(Debug, Clone, Default)]
struct ScriptStore {
    state: std::rc::Rc<std::cell::RefCell<ScriptState>>,
}

impl ScriptStore {
    fn fail_put_on_call(&self, call_index: usize) {
        self.state.borrow_mut().fail_put_on_call = Some(call_index);
    }

    fn fail_delete_account_on_call(&self, call_index: usize) {
        self.state.borrow_mut().fail_delete_account_on_call = Some(call_index);
    }
}

impl CredentialStore for ScriptStore {
    fn kind(&self) -> StoreKind {
        StoreKind::MemoryFallback
    }

    fn get(&self, key: &CredentialKey) -> Result<Option<Secret>, AuthError> {
        self.state.borrow().inner.get(key)
    }

    fn put(&mut self, key: &CredentialKey, value: &Secret) -> Result<(), AuthError> {
        let mut state = self.state.borrow_mut();
        let call = state.put_calls;
        state.put_calls += 1;
        if state.fail_put_on_call == Some(call) {
            return Err(AuthError::Store);
        }
        state.inner.put(key, value)
    }

    fn delete(&mut self, key: &CredentialKey) -> Result<(), AuthError> {
        self.state.borrow_mut().inner.delete(key)
    }

    fn delete_account(&mut self, account: &AccountId) -> Result<(), AuthError> {
        let mut state = self.state.borrow_mut();
        let call = state.delete_account_calls;
        state.delete_account_calls += 1;
        if state.fail_delete_account_on_call == Some(call) {
            return Err(AuthError::Store);
        }
        state.deleted_accounts.push(account.clone());
        state.inner.delete_account(account)
    }
}

fn fresh_account(number: u64) -> AccountId {
    AccountId::new(format!("banana-account-{number:016x}")).expect("valid account id")
}

fn user_key(account: &AccountId) -> CredentialKey {
    CredentialKey {
        account: account.clone(),
        kind: CredentialKind::MusicUserToken,
    }
}

fn developer_key(account: &AccountId) -> CredentialKey {
    CredentialKey {
        account: account.clone(),
        kind: CredentialKind::DeveloperToken,
    }
}

fn user_token(value: &str) -> MusicUserToken {
    MusicUserToken::new(Secret::new(value.to_owned())).expect("valid token")
}

#[test]
fn rotated_account_survives_account_changed_and_unmatched_wipes() {
    for (reason, newer_evidence) in [
        (WipeReason::AccountChanged, evidence("us", Some("hash-b"))),
        (WipeReason::AccountUnmatched, evidence("us", None)),
    ] {
        let store = ScriptStore::default();
        let mut session = AuthSession::new(store.clone());
        session.set_developer_token(valid_token());
        session
            .authorize(user_token("old-token"), evidence("us", Some("hash-a")))
            .expect("first authorize works");
        let old_account = session.account().cloned().expect("old account");
        let verdict = session
            .authorize(user_token("new-token"), newer_evidence)
            .expect("rotation works");
        assert!(matches!(
            verdict,
            AccountMatch::Different | AccountMatch::Unknown
        ));
        assert_eq!(session.account(), Some(&old_account));
        assert_eq!(session.status(), AuthStatus::Suspended);
        assert!(session.credentials().is_none());
        assert!(store.state.borrow().deleted_accounts.is_empty());

        session.wipe_account_state(reason);

        let new_account = session.account().cloned().expect("new account");
        assert_ne!(new_account, old_account);
        assert_eq!(session.status(), AuthStatus::Active);
        assert_eq!(session.account(), Some(&new_account));
        let credentials = session.credentials().expect("new credentials work");
        assert_eq!(credentials.1.secret().expose_secret(), "new-token");
        let state = store.state.borrow();
        assert_eq!(state.deleted_accounts, vec![old_account.clone()]);
        assert!(
            state
                .inner
                .get(&user_key(&old_account))
                .expect("store readable")
                .is_none()
        );
        assert!(
            state
                .inner
                .get(&user_key(&new_account))
                .expect("store readable")
                .is_some()
        );
        assert!(
            state
                .inner
                .get(&developer_key(&new_account))
                .expect("store readable")
                .is_some()
        );
    }
}

#[test]
fn sign_out_during_rotation_wipes_both_accounts() {
    let store = ScriptStore::default();
    let mut session = AuthSession::new(store.clone());
    session.set_developer_token(valid_token());
    session
        .authorize(user_token("old-token"), evidence("us", Some("hash-a")))
        .expect("first authorize works");
    let old_account = session.account().cloned().expect("old account");
    session
        .authorize(user_token("new-token"), evidence("us", Some("hash-b")))
        .expect("rotation works");
    let new_account = fresh_account(2);

    session.wipe_account_state(WipeReason::SignOut);

    assert_eq!(session.status(), AuthStatus::SignedOut);
    assert!(session.account().is_none());
    assert!(session.credentials().is_none());
    let state = store.state.borrow();
    assert_eq!(
        state.deleted_accounts,
        vec![old_account, new_account.clone()]
    );
    assert!(
        state
            .inner
            .get(&user_key(&new_account))
            .expect("store readable")
            .is_none()
    );
    assert!(
        state
            .inner
            .get(&developer_key(&new_account))
            .expect("store readable")
            .is_none()
    );
}

#[test]
fn failed_second_put_rolls_back_without_mutating_the_session() {
    let store = ScriptStore::default();
    let mut session = AuthSession::new(store.clone());
    session.set_developer_token(valid_token());
    store.fail_put_on_call(1);
    assert_eq!(
        session
            .authorize(user_token("first-token"), evidence("us", Some("hash-a")))
            .unwrap_err(),
        AuthError::Store
    );
    assert_eq!(session.status(), AuthStatus::SignedOut);
    assert!(session.account().is_none());
    assert!(session.credentials().is_none());
    {
        let state = store.state.borrow();
        let first = fresh_account(1);
        assert!(
            state
                .inner
                .get(&user_key(&first))
                .expect("store readable")
                .is_none()
        );
        assert!(
            state
                .inner
                .get(&developer_key(&first))
                .expect("store readable")
                .is_none()
        );
    }

    let store = ScriptStore::default();
    let mut session = AuthSession::new(store.clone());
    session.set_developer_token(valid_token());
    session
        .authorize(user_token("old-token"), evidence("us", Some("hash-a")))
        .expect("initial authorize works");
    let old_account = session.account().cloned().expect("old account");
    assert_eq!(old_account, fresh_account(1));
    assert_eq!(store.state.borrow().put_calls, 2);
    store.fail_put_on_call(3);
    assert_eq!(
        session
            .authorize(user_token("new-token"), evidence("us", Some("hash-b")))
            .unwrap_err(),
        AuthError::Store
    );
    assert_eq!(session.status(), AuthStatus::Active);
    assert_eq!(session.account(), Some(&old_account));
    assert_eq!(
        session
            .credentials()
            .expect("old credentials remain")
            .1
            .secret()
            .expose_secret(),
        "old-token"
    );
    let state = store.state.borrow();
    let new_account = fresh_account(2);
    assert!(state.deleted_accounts.contains(&new_account));
    assert!(!state.deleted_accounts.contains(&old_account));
    assert!(
        state
            .inner
            .get(&user_key(&new_account))
            .expect("store readable")
            .is_none()
    );
    assert!(
        state
            .inner
            .get(&developer_key(&new_account))
            .expect("store readable")
            .is_none()
    );
    assert_eq!(
        state
            .inner
            .get(&user_key(&old_account))
            .expect("store readable")
            .expect("old user key remains")
            .expose_secret(),
        "old-token"
    );
}

#[test]
fn confirmed_reauth_restores_previous_token_when_developer_write_fails() {
    let store = ScriptStore::default();
    let mut session = AuthSession::new(store.clone());
    session.set_developer_token(valid_token());
    session
        .authorize(user_token("old-token"), evidence("us", Some("hash-a")))
        .expect("initial authorize works");
    let account = session.account().cloned().expect("account exists");
    store.fail_put_on_call(3);
    assert_eq!(
        session
            .authorize(user_token("new-token"), evidence("us", Some("hash-a")))
            .unwrap_err(),
        AuthError::Store
    );
    assert_eq!(session.status(), AuthStatus::Active);
    assert_eq!(session.account(), Some(&account));
    assert_eq!(
        session
            .credentials()
            .expect("old credentials remain")
            .1
            .secret()
            .expose_secret(),
        "old-token"
    );
    assert_eq!(
        store
            .state
            .borrow()
            .inner
            .get(&user_key(&account))
            .expect("store readable")
            .expect("old user key restored")
            .expose_secret(),
        "old-token"
    );
}

#[test]
fn failed_switch_delete_stays_locked_until_retry_deletes_the_old_account() {
    let store = ScriptStore::default();
    let mut session = AuthSession::new(store.clone());
    session.set_developer_token(valid_token());
    session
        .authorize(user_token("old-token"), evidence("us", Some("hash-a")))
        .expect("initial authorize works");
    let old_account = session.account().cloned().expect("old account");
    store.fail_delete_account_on_call(0);
    assert_eq!(
        session
            .authorize(user_token("new-token"), evidence("us", Some("hash-b")))
            .unwrap(),
        AccountMatch::Different
    );
    assert!(!session.store_cleanup_pending());
    assert!(store.state.borrow().deleted_accounts.is_empty());
    session.wipe_account_state(WipeReason::AccountChanged);
    assert_eq!(session.status(), AuthStatus::Suspended);
    assert_eq!(session.account(), Some(&old_account));
    assert!(session.credentials().is_none());
    assert!(session.store_cleanup_pending());
    assert_eq!(
        session.authorize(user_token("another-token"), evidence("us", Some("hash-c"))),
        Err(AuthError::AccountSwitchPending)
    );
    assert!(session.store_cleanup_pending());
    assert!(store.get(&user_key(&old_account)).unwrap().is_some());

    session.wipe_account_state(WipeReason::AccountChanged);
    let new_account = fresh_account(2);
    assert_eq!(session.account(), Some(&new_account));
    assert_eq!(session.status(), AuthStatus::Active);
    assert!(!session.store_cleanup_pending());
    assert_eq!(
        session.credentials().unwrap().1.secret().expose_secret(),
        "new-token"
    );
    assert_eq!(
        store.state.borrow().deleted_accounts.as_slice(),
        std::slice::from_ref(&old_account)
    );
    assert!(store.get(&user_key(&old_account)).unwrap().is_none());
    assert!(store.get(&developer_key(&old_account)).unwrap().is_none());
    assert!(store.get(&user_key(&new_account)).unwrap().is_some());
    assert!(store.get(&developer_key(&new_account)).unwrap().is_some());

    session.wipe_account_state(WipeReason::SignOut);
    assert_eq!(session.status(), AuthStatus::SignedOut);
    assert!(store.get(&user_key(&new_account)).unwrap().is_none());
    assert!(store.get(&developer_key(&new_account)).unwrap().is_none());
}

#[test]
fn failed_wipe_delete_is_reported_as_pending_cleanup() {
    let store = ScriptStore::default();
    let mut session = AuthSession::new(store.clone());
    session
        .authorize(user_token("token"), evidence("us", Some("hash-a")))
        .expect("initial authorize works");
    store.fail_delete_account_on_call(0);
    session.wipe_account_state(WipeReason::SignOut);
    assert_eq!(session.status(), AuthStatus::SignedOut);
    assert!(session.account().is_none());
    assert!(session.store_cleanup_pending());

    store.fail_delete_account_on_call(99);
    session
        .authorize(user_token("token-2"), evidence("us", Some("hash-a")))
        .expect("later sign-in works");
    assert!(!session.store_cleanup_pending());
    assert!(store.get(&user_key(&fresh_account(1))).unwrap().is_none());
    session.wipe_account_state(WipeReason::SignOut);
    assert!(!session.store_cleanup_pending());
}

#[test]
fn failed_rollback_tracks_the_partial_account_until_deletion_succeeds() {
    let store = ScriptStore::default();
    let mut session = AuthSession::new(store.clone());
    session.set_developer_token(valid_token());
    store.fail_put_on_call(1);
    store.fail_delete_account_on_call(0);
    let partial = user_key(&fresh_account(1));
    assert_eq!(
        session.authorize(user_token("initial-token"), evidence("us", Some("hash-a"))),
        Err(AuthError::Store)
    );
    assert_eq!(session.status(), AuthStatus::SignedOut);
    assert!(session.store_cleanup_pending());
    assert!(store.get(&partial).unwrap().is_some());

    store.fail_delete_account_on_call(1);
    assert_eq!(
        session.authorize(user_token("retry-token"), evidence("us", Some("hash-a"))),
        Err(AuthError::Store)
    );
    assert!(session.store_cleanup_pending());
    assert_eq!(store.state.borrow().put_calls, 2);

    session
        .authorize(user_token("retry-token"), evidence("us", Some("hash-a")))
        .unwrap();
    assert!(!session.store_cleanup_pending());
    assert!(store.get(&partial).unwrap().is_none());
    assert_eq!(session.status(), AuthStatus::Active);
}

#[test]
fn unscheduled_account_change_or_unmatched_wipe_clears_active_session_and_store() {
    for (reason, delete_fails) in [
        (WipeReason::AccountChanged, false),
        (WipeReason::AccountUnmatched, false),
        (WipeReason::AccountUnmatched, true),
    ] {
        let store = ScriptStore::default();
        let mut session = AuthSession::new(store.clone());
        session.set_developer_token(valid_token());
        session
            .authorize(user_token("listener-token"), evidence("us", Some("hash-a")))
            .unwrap();
        assert_eq!(session.status(), AuthStatus::Active);
        assert!(session.credentials().is_some());
        let account = session.account().cloned().unwrap();
        let user = user_key(&account);
        let developer = developer_key(&account);
        assert!(store.get(&user).unwrap().is_some());
        assert!(store.get(&developer).unwrap().is_some());
        if delete_fails {
            store.fail_delete_account_on_call(0);
        }

        session.wipe_account_state(reason);

        assert_eq!(session.status(), AuthStatus::SignedOut);
        assert!(session.account().is_none());
        assert!(session.credentials().is_none());
        assert_eq!(session.store_cleanup_pending(), delete_fails);
        if delete_fails {
            assert!(store.get(&user).unwrap().is_some());
            assert!(store.get(&developer).unwrap().is_some());
            session.wipe_account_state(reason);
            assert!(!session.store_cleanup_pending());
        }
        assert!(store.get(&user).unwrap().is_none());
        assert!(store.get(&developer).unwrap().is_none());
        assert_eq!(
            store.state.borrow().deleted_accounts.as_slice(),
            std::slice::from_ref(&account)
        );
    }
}
