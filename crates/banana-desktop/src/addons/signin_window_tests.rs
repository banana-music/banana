//! The SoundCloud sign-in window flow: an add-on answers `signIn` with `signInWindow: true`, the shell opens Banana's
//! window, and the session it captures reaches the add-on in an `accountToken`. Fake add-ons and a fake session store;
//! no window, no Credential Manager.

use super::*;

const GOOD: &str = "good-session";
const ADDON: &str = SIGN_IN_WINDOW_ADDON;

/// What the fake session store saw.
#[derive(Default)]
struct Kept {
    saved: Option<String>,
    forgets: usize,
}

#[derive(Clone, Default)]
struct FakeSessions(Arc<Mutex<Kept>>);

impl FakeSessions {
    fn holding(token: &str) -> Self {
        let sessions = Self::default();
        sessions.0.lock().unwrap().saved = Some(token.to_owned());
        sessions
    }

    fn saved(&self) -> Option<String> {
        self.0.lock().unwrap().saved.clone()
    }

    fn forgets(&self) -> usize {
        self.0.lock().unwrap().forgets
    }
}

impl SessionStore for FakeSessions {
    fn save(&mut self, token: &AccountToken) -> io::Result<()> {
        self.0.lock().unwrap().saved = Some(token.expose().to_owned());
        Ok(())
    }

    fn read(&mut self) -> io::Result<Option<AccountToken>> {
        Ok(self.saved().map(AccountToken::new))
    }

    fn forget(&mut self) -> io::Result<()> {
        let mut kept = self.0.lock().unwrap();
        kept.saved = None;
        kept.forgets += 1;
        Ok(())
    }
}

/// Signed out, and able to take a session from the window: every account answer says so. A session is good only when
/// it is [`GOOD`].
fn window_flow(message: &Value) -> Vec<Value> {
    let id = message["id"].as_u64().unwrap_or_default();
    match message["type"].as_str() {
        Some("hello") => {
            vec![json!({"type": "hello", "protocol": 1, "capabilities": ["search", "account"]})]
        }
        Some("account") => {
            vec![json!({"type": "account", "id": id, "signedIn": false, "signInWindow": true})]
        }
        Some("accountToken") if message["token"] == GOOD => {
            vec![json!({"type": "account", "id": id, "signedIn": true, "display": "Nate"})]
        }
        Some("accountToken") => vec![json!({"type": "account", "id": id, "signedIn": false})],
        _ => Vec::new(),
    }
}

/// Like [`window_flow`], but the session check never answers.
fn token_never_answered(message: &Value) -> Vec<Value> {
    if message["type"] == "accountToken" {
        return Vec::new();
    }
    window_flow(message)
}

fn account_for<'a>(out: &'a [Outbound], id: &str) -> Option<&'a AccountView> {
    account_of(out, id)
}

/// The add-on `id` turned on with `sessions`, after its first account answer.
fn started(tag: &str, id: &str, behavior: Behavior, sessions: &FakeSessions) -> Harness {
    let source = if id == ADDON { "soundcloud" } else { "other" };
    let mut harness = Harness::new(tag, &[(id, source, behavior)]);
    harness.addons.sessions = Some(Box::new(sessions.clone()));
    harness.addons.start(harness.now);
    harness.switch(id, true);
    harness
}

fn sign_in(harness: &mut Harness, id: &str) -> Vec<Outbound> {
    harness.request(AddonRequest::Account {
        id: id.into(),
        sign_in: true,
    });
    harness.until(|out| {
        account_for(out, id).is_some_and(|account| {
            account.state == AccountState::SigningIn || account.problem.is_some()
        })
    })
}

/// Lets the answers still on their way arrive, such as the add-on's answer to a sign-out.
fn settle(harness: &mut Harness) {
    while let Ok(event) = harness.events.recv_timeout(Duration::from_millis(300)) {
        harness.addons.event(event, harness.now);
    }
}

#[test]
fn a_window_sign_in_opens_the_window_hands_over_the_session_and_keeps_it_once_the_add_on_signs_in()
{
    let sessions = FakeSessions::default();
    let mut harness = started("window-sign-in", ADDON, window_flow, &sessions);
    harness.until(has_account(AccountState::SignedOut));
    assert_eq!(harness.addons.take_sign_in_window(), None);

    let out = sign_in(&mut harness, ADDON);
    let account = account_for(&out, ADDON).unwrap();
    // No link or code to show, and the page is told the window has it.
    assert_eq!(
        (account.url.as_ref(), account.code.as_ref(), account.window),
        (None, None, true)
    );
    assert_eq!(
        harness.addons.take_sign_in_window(),
        Some(SignInWindowCommand::Open(ADDON.into()))
    );
    assert_eq!(harness.addons.take_sign_in_window(), None);
    // Settings' Open asks for the window again instead of a browser link.
    harness.request(AddonRequest::OpenSignIn { id: ADDON.into() });
    assert_eq!(harness.addons.take_sign_in_link(), None);
    assert_eq!(
        harness.addons.take_sign_in_window(),
        Some(SignInWindowCommand::Open(ADDON.into()))
    );
    // The window sign-in does not ask the add-on anything while the user signs in.
    assert!(
        harness
            .addons
            .tick(harness.now + SIGN_IN_POLL * 3)
            .is_empty()
    );

    let out = harness
        .addons
        .sign_in_token(ADDON, AccountToken::new(GOOD), harness.now);
    let account = account_for(&out, ADDON).unwrap();
    assert_eq!(
        (account.state, account.window),
        (AccountState::SigningIn, false)
    );
    let out = harness.until(has_account(AccountState::SignedIn));
    assert_eq!(
        account_for(&out, ADDON)
            .unwrap()
            .display
            .as_ref()
            .map(PlainText::as_str),
        Some("Nate")
    );
    assert_eq!(sessions.saved().as_deref(), Some(GOOD));
    // The shell closed the window itself when it took the session.
    assert_eq!(harness.addons.take_sign_in_window(), None);

    // Disconnect deletes the kept session and the window's browsing data.
    ask(&mut harness, false);
    assert_eq!((sessions.saved(), sessions.forgets()), (None, 1));
}

#[test]
fn closing_the_window_cancels_and_a_refused_or_unanswered_session_fails_without_being_kept() {
    let sessions = FakeSessions::default();
    let mut harness = started("window-cancel", ADDON, window_flow, &sessions);
    harness.until(has_account(AccountState::SignedOut));

    // Closed by hand: signed out, no problem shown, and nothing to close.
    sign_in(&mut harness, ADDON);
    harness.addons.take_sign_in_window();
    let out = harness.addons.sign_in_window_closed(ADDON, false);
    let account = account_for(&out, ADDON).unwrap();
    assert_eq!(
        (account.state, account.problem, account.window),
        (AccountState::SignedOut, None, false)
    );
    assert_eq!(harness.addons.take_sign_in_window(), None);
    // A window that could not open says the sign-in failed.
    sign_in(&mut harness, ADDON);
    harness.addons.take_sign_in_window();
    let out = harness.addons.sign_in_window_closed(ADDON, true);
    assert_eq!(
        account_for(&out, ADDON).unwrap().problem,
        Some("signInFailed")
    );

    // A session the add-on refuses fails the sign-in and is never kept.
    sign_in(&mut harness, ADDON);
    harness.addons.take_sign_in_window();
    harness
        .addons
        .sign_in_token(ADDON, AccountToken::new("stale-session"), harness.now);
    let out = harness.until(|out| {
        account_for(out, ADDON).is_some_and(|account| account.problem == Some("signInFailed"))
    });
    assert_eq!(
        account_for(&out, ADDON).unwrap().state,
        AccountState::SignedOut
    );
    assert_eq!(sessions.saved(), None);
    // So is a value that could never be a session, without asking the add-on.
    sign_in(&mut harness, ADDON);
    harness.addons.take_sign_in_window();
    let out = harness
        .addons
        .sign_in_token(ADDON, AccountToken::new("has space"), harness.now);
    assert_eq!(
        account_for(&out, ADDON).unwrap().problem,
        Some("signInFailed")
    );

    // Cancel in Settings and the time limit both close the window.
    sign_in(&mut harness, ADDON);
    assert!(matches!(
        harness.addons.take_sign_in_window(),
        Some(SignInWindowCommand::Open(_))
    ));
    ask(&mut harness, false);
    assert_eq!(
        harness.addons.take_sign_in_window(),
        Some(SignInWindowCommand::Close)
    );
    settle(&mut harness);
    sign_in(&mut harness, ADDON);
    harness.addons.take_sign_in_window();
    let out = harness.addons.tick(harness.now + SIGN_IN_TIMEOUT);
    assert_eq!(
        account_for(&out, ADDON).unwrap().problem,
        Some("signInFailed")
    );
    assert_eq!(
        harness.addons.take_sign_in_window(),
        Some(SignInWindowCommand::Close)
    );
    // No session was ever kept, and cancelling an open window leaves the store alone.
    assert_eq!((sessions.saved(), sessions.forgets()), (None, 0));
}

#[test]
fn a_session_check_that_never_answers_fails_the_sign_in() {
    let sessions = FakeSessions::default();
    let mut harness = started("window-silent", ADDON, token_never_answered, &sessions);
    harness.until(has_account(AccountState::SignedOut));
    sign_in(&mut harness, ADDON);
    harness.addons.take_sign_in_window();
    harness
        .addons
        .sign_in_token(ADDON, AccountToken::new(GOOD), harness.now);
    let out = harness.addons.tick(harness.now + REQUEST_TIMEOUT);
    let account = account_for(&out, ADDON).unwrap();
    assert_eq!(
        (account.state, account.problem),
        (AccountState::SignedOut, Some("signInFailed"))
    );
    assert_eq!(sessions.saved(), None);
}

#[test]
fn only_the_official_soundcloud_add_on_gets_the_window() {
    let sessions = FakeSessions::holding(GOOD);
    let mut harness = started("window-other", "other-web", window_flow, &sessions);
    harness.until(|out| {
        account_for(out, "other-web")
            .is_some_and(|account| account.state == AccountState::SignedOut)
    });
    // Its signInWindow answer is a sign-in that ended without an account, as before; no window, and the kept
    // SoundCloud session is never offered to it.
    let out = sign_in(&mut harness, "other-web");
    let account = account_for(&out, "other-web").unwrap();
    assert_eq!(
        (account.state, account.problem, account.window),
        (AccountState::SignedOut, Some("signInFailed"), false)
    );
    assert_eq!(harness.addons.take_sign_in_window(), None);
    // A session for it is ignored.
    assert!(
        harness
            .addons
            .sign_in_token("other-web", AccountToken::new(GOOD), harness.now)
            .is_empty()
    );
    assert_eq!(
        (sessions.saved().as_deref(), sessions.forgets()),
        (Some(GOOD), 0)
    );
}

#[test]
fn a_kept_session_is_offered_once_after_start_and_a_refused_one_is_deleted() {
    let sessions = FakeSessions::holding(GOOD);
    let mut harness = started("window-restore", ADDON, window_flow, &sessions);
    harness.until(has_account(AccountState::SignedIn));
    assert_eq!(harness.addons.take_sign_in_window(), None);
    assert_eq!(sessions.forgets(), 0);

    let sessions = FakeSessions::holding("stale-session");
    let mut harness = started("window-restore-stale", ADDON, window_flow, &sessions);
    harness.until(|out| {
        account_for(out, ADDON).is_some_and(|account| account.state == AccountState::Checking)
    });
    let out = harness.until(has_account(AccountState::SignedOut));
    assert_eq!(account_for(&out, ADDON).unwrap().problem, None);
    assert_eq!((sessions.saved(), sessions.forgets()), (None, 1));
}

#[test]
fn uninstalling_the_soundcloud_add_on_deletes_its_kept_session() {
    let sessions = FakeSessions::holding(GOOD);
    let mut harness = started("window-uninstall", ADDON, window_flow, &sessions);
    harness.until(has_account(AccountState::SignedIn));
    harness.request(AddonRequest::Uninstall { id: ADDON.into() });
    assert_eq!((sessions.saved(), sessions.forgets()), (None, 1));
}
