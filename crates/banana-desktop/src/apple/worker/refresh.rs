//! Keeps the remembered account evidence fresh while one sign-in runs.
//!
//! After a restart of the helper the router compares the evidence it remembers with a new read, and anything but an exact match
//! clears the queue. A song added to the library changes the evidence. So it is read again shortly before a planned restart, and
//! [`AFTER_CHANGE`] after a change Banana made itself, and the router remembers the newer one without comparing it. That must
//! never cover for a change of account, so it takes permission, and every doubt ends it (Security, 22 December 2026):
//!
//! * permission starts when both reads of a sign-in worked and went to the router, and only if the helper reports its sign-in
//!   windows and none was open since the sign-in was reported;
//! * if one was open, one more read after it closed has to give exactly the evidence just compared;
//! * any report about the account, any sign-in window, a sign-out, an expiry or a restart ends it until the next sign-in that is
//!   compared, and drops a read under way. Only the answer to the supervisor's question to a silent player is no report, as long
//!   as it repeats that the player is signed in;
//! * a read that fails, names another storefront or finds an empty library changes nothing.

use super::*;
use banana_apple::protocol::SignInWindow;

/// How long after the last change Banana made the library is read again. Apple needs a moment to show it.
const AFTER_CHANGE: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Permission {
    #[default]
    No,
    /// A window was open while the evidence was read: it has to be confirmed once that is closed.
    Unconfirmed,
    Given,
}

enum Read {
    Storefront(Pending<StorefrontId>),
    /// The storefront is the same. The library is asked for once the catalog has room.
    LibraryNext,
    Library(Pending<Option<String>>),
}

#[derive(Default)]
pub(super) struct Refresh {
    /// What the helper last said about its sign-in windows. `None` before it said anything: then there is no permission.
    window: Option<SignInWindow>,
    /// One was open, or could have been, since the sign-in was reported.
    window_seen: bool,
    permission: Permission,
    /// The evidence the router remembers.
    known: Option<AccountEvidence>,
    /// The one read under way.
    read: Option<Read>,
    /// When the library is read again because Banana changed it in this sign-in. It waits for the permission.
    changed_due: Option<Duration>,
}

impl Refresh {
    /// A new account generation: a sign-in, a sign-out, an expiry or a lost helper.
    pub(super) fn new_sign_in(&mut self) {
        self.end();
        self.changed_due = None;
        self.window_seen = self.window != Some(SignInWindow::Closed);
    }

    /// The helper is replaced or restarted. The next one has to report its windows itself.
    pub(super) fn helper_lost(&mut self) {
        self.window = None;
        self.new_sign_in();
    }

    fn end(&mut self) {
        self.permission = Permission::No;
        self.known = None;
        self.read = None;
    }

    /// The evidence of the sign-in goes to the router, which compares it.
    pub(super) fn compared(&mut self, evidence: &AccountEvidence) {
        self.end();
        if evidence.library_fingerprint.is_none() || self.window.is_none() {
            return;
        }
        self.known = Some(evidence.clone());
        self.permission = if self.window_seen {
            Permission::Unconfirmed
        } else {
            Permission::Given
        };
    }

    /// Banana changed the library, or Apple left open whether it did. Several changes in a row share one read.
    pub(super) fn library_changed(&mut self, now: Duration) {
        self.changed_due = Some(now + AFTER_CHANGE);
    }

    pub(super) fn window(&mut self, window: SignInWindow) {
        self.window = Some(window);
        if window == SignInWindow::Open {
            self.window_seen = true;
            self.read = None;
            if self.permission == Permission::Given {
                self.end();
            }
        }
    }

    /// The helper said something about the account. One sign-in is reported more than once, so that counts from the moment
    /// there is permission.
    pub(super) fn account_reported(&mut self) {
        // A read under way may answer for the account before the report. A confirming one starts again.
        self.read = None;
        if self.permission == Permission::Given {
            self.end();
        }
    }
}

impl<P: HelperPort> Worker<P> {
    /// The helper is restarted soon: reads the evidence again, when that is allowed.
    pub(super) fn refresh_evidence(&mut self, out: &mut Vec<WorkerOut>) {
        if self.signed_in
            && self.refresh.permission == Permission::Given
            && self.refresh.read.is_none()
        {
            self.start_refresh(out);
        }
    }

    /// Reads the evidence again some time after a change Banana made. A full catalog only delays it.
    fn refresh_after_change(&mut self, out: &mut Vec<WorkerOut>) {
        if self.refresh.permission != Permission::Given
            || self.refresh.changed_due.is_none_or(|at| self.now() < at)
        {
            return;
        }
        match self.catalog.storefront() {
            Err(CatalogError::TooManyInFlight) => return,
            Ok(pending) => self.refresh.read = Some(Read::Storefront(pending)),
            Err(error) => self.refresh_failed(error_name(&error), out),
        }
        self.refresh.changed_due = None;
    }

    fn start_refresh(&mut self, out: &mut Vec<WorkerOut>) {
        match self.catalog.storefront() {
            Ok(pending) => self.refresh.read = Some(Read::Storefront(pending)),
            Err(error) => self.refresh_failed(error_name(&error), out),
        }
    }

    /// Takes the answers of the read, and starts the one that confirms a sign-in once its window is closed, or the one after a
    /// change.
    pub(super) fn drive_refresh(&mut self, out: &mut Vec<WorkerOut>) {
        let Some(known) = self.refresh.known.clone() else {
            return;
        };
        match self.refresh.read.take() {
            None => {
                if self.refresh.permission == Permission::Unconfirmed
                    && self.refresh.window == Some(SignInWindow::Closed)
                {
                    self.start_refresh(out);
                } else {
                    self.refresh_after_change(out);
                }
            }
            Some(Read::Storefront(pending)) => match pending.try_result() {
                None => self.refresh.read = Some(Read::Storefront(pending)),
                Some(Ok(storefront)) if storefront == known.storefront => {
                    self.read_library(out);
                }
                Some(Ok(_)) => self.refresh_failed("another storefront", out),
                Some(Err(error)) => self.refresh_failed(error_name(&error), out),
            },
            Some(Read::LibraryNext) => self.read_library(out),
            Some(Read::Library(pending)) => match pending.try_result() {
                None => self.refresh.read = Some(Read::Library(pending)),
                Some(Ok(Some(fingerprint))) => self.refreshed(known, fingerprint, out),
                Some(Ok(None)) => self.refresh_failed("empty library", out),
                Some(Err(error)) => self.refresh_failed(error_name(&error), out),
            },
        }
    }

    fn read_library(&mut self, out: &mut Vec<WorkerOut>) {
        match self.catalog.library_fingerprint() {
            Ok(pending) => self.refresh.read = Some(Read::Library(pending)),
            Err(CatalogError::TooManyInFlight) => self.refresh.read = Some(Read::LibraryNext),
            Err(error) => self.refresh_failed(error_name(&error), out),
        }
    }

    fn refreshed(&mut self, known: AccountEvidence, fingerprint: String, out: &mut Vec<WorkerOut>) {
        let same = known.library_fingerprint.as_ref() == Some(&fingerprint);
        match self.refresh.permission {
            Permission::Unconfirmed if same => self.refresh.permission = Permission::Given,
            Permission::Given if !same => {
                let newer = AccountEvidence {
                    library_fingerprint: Some(fingerprint),
                    ..known
                };
                self.refresh.known = Some(newer.clone());
                out.push(WorkerOut::Event(AppleEvent::AccountRefreshed(newer)));
            }
            Permission::Given => {}
            Permission::Unconfirmed | Permission::No => {
                self.refresh_failed("the library changed during the sign-in", out);
            }
        }
    }

    /// The remembered evidence stays. A sign-in that could not be confirmed gets no permission.
    fn refresh_failed(&mut self, why: &str, out: &mut Vec<WorkerOut>) {
        out.push(WorkerOut::Log(format!(
            "apple account refresh skipped: {why}"
        )));
        if self.refresh.permission != Permission::Given {
            self.refresh.end();
        }
    }
}
