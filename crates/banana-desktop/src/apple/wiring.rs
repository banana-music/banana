//! Starts the Apple side for the core thread: decides at startup what Apple Music can do this run, and when the helper may
//! start, wires the supervisor, the catalog and the worker together.
//!
//! The helper starts only when both gates are on ([`APPLE_ROUTE_READY`] and `APPLE_HOST_ENABLED`), the helper is found
//! next to Banana and a usable developer token is stored. Otherwise the route only shows a typed status. The decision is
//! [`plan`], a pure function, so the gate rule is tested without starting anything.

use super::catalog::{Catalog, HelperLink, LinkRecv};
use super::locate::{LocateError, locate};
use super::token::{CredentialVault, StoredTokenSource, TokenInfo, TokenProblem, probe, unix_now};
use super::worker::{ArtPipe, Worker, WorkerMsg, WorkerOut};
use crate::art::MemoryArt;
use crate::core_thread::{APPLE_ROUTE_READY, AppleSide, AppleStart, CoreMsg};
use banana_apple::art::HttpFetcher;
use banana_apple::machine::Policy;
use banana_apple::process::SpawnSpec;
use banana_apple::protocol::Command;
use banana_apple::supervisor::{
    CommandError, Handle, IssuedToken, SupervisorConfig, TokenError, TokenSource,
};
use banana_host::{AppleEvent, AppleRequest};
use banana_ipc::{AppleReason, AppleState};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// What Apple Music does this run.
#[derive(Debug)]
pub(crate) enum Plan {
    /// Start the helper with this spec.
    Start(SpawnSpec),
    /// Show only this status; the helper does not start.
    Status(AppleState, Option<AppleReason>),
}

/// The startup decision. `None` while either gate is off: then nothing about Apple Music exists this run.
pub(crate) fn plan(
    route_ready: bool,
    host_enabled: bool,
    token: Result<(), TokenProblem>,
    helper: Result<SpawnSpec, LocateError>,
) -> Option<Plan> {
    if !(route_ready && host_enabled) {
        return None;
    }
    Some(match (token, helper) {
        (Err(TokenProblem::Missing), _) => Plan::Status(AppleState::NotSetUp, None),
        (Err(TokenProblem::ExpiresSoon), _) => {
            Plan::Status(AppleState::Unavailable, Some(AppleReason::TokenExpired))
        }
        (Err(TokenProblem::Unreadable | TokenProblem::Invalid(_)), _) => {
            Plan::Status(AppleState::Unavailable, Some(AppleReason::TokenInvalid))
        }
        (Ok(()), Err(LocateError::HelperMissing)) => Plan::Status(AppleState::NotInstalled, None),
        (Ok(()), Err(LocateError::UnsafePath | LocateError::Io(_))) => {
            Plan::Status(AppleState::Unavailable, Some(AppleReason::DataDirUnusable))
        }
        (Ok(()), Ok(spec)) => Plan::Start(spec),
    })
}

/// The supervisor handle shared by the catalog (its notices) and the worker (its diagnostics).
struct SharedHandle(Arc<Mutex<Handle>>);

fn lock(handle: &Mutex<Handle>) -> MutexGuard<'_, Handle> {
    handle.lock().unwrap_or_else(PoisonError::into_inner)
}

impl HelperLink for SharedHandle {
    fn send(&self, command: &Command) -> Result<u32, CommandError> {
        lock(&self.0).send(command)
    }

    fn try_notice(&self) -> LinkRecv {
        match lock(&self.0).notices().try_recv() {
            Ok(notice) => LinkRecv::Notice(notice),
            Err(TryRecvError::Empty) => LinkRecv::Empty,
            Err(TryRecvError::Disconnected) => LinkRecv::Closed,
        }
    }
}

/// An Apple side that only shows a status.
struct StatusOnly;

impl AppleSide for StatusOnly {
    fn wants_local(&self) -> bool {
        false
    }

    fn send(&mut self, _: Vec<AppleRequest>) {}
}

/// The running worker.
struct Live {
    tx: Sender<WorkerMsg>,
}

impl AppleSide for Live {
    fn wants_local(&self) -> bool {
        true
    }

    fn send(&mut self, requests: Vec<AppleRequest>) {
        let _ = self.tx.send(WorkerMsg::Requests(requests));
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        // The worker ends, which drops the catalog and the last handle, which shuts the supervisor down.
        let _ = self.tx.send(WorkerMsg::Stop);
    }
}

fn status(core: &Sender<CoreMsg>, state: AppleState, reason: Option<AppleReason>) {
    let _ = core.send(CoreMsg::Apple(AppleEvent::Status { state, reason }));
}

/// The Apple side's builder, or `None` while either gate is off. `local_app_data` is `%LOCALAPPDATA%`; `art` is the
/// desktop's in-memory art store, served on the `/art/` route.
pub(crate) fn starter(local_app_data: PathBuf, art: Arc<MemoryArt>) -> Option<AppleStart> {
    starter_with(
        APPLE_ROUTE_READY,
        banana_apple::APPLE_HOST_ENABLED,
        || probe(&CredentialVault::new(), unix_now()),
        || locate(&local_app_data),
        art,
    )
}

/// [`starter`] with the gates and the two startup reads passed in, so a test can see which reads happen.
fn starter_with(
    route_ready: bool,
    host_enabled: bool,
    token: impl FnOnce() -> Result<TokenInfo, TokenProblem>,
    helper: impl FnOnce() -> Result<SpawnSpec, LocateError>,
    art: Arc<MemoryArt>,
) -> Option<AppleStart> {
    // The gates first: with either off, startup reads nothing about Apple Music.
    if !(route_ready && host_enabled) {
        return None;
    }
    let decided = plan(route_ready, host_enabled, token().map(|_| ()), helper())?;
    Some(Box::new(
        move |core: Sender<CoreMsg>| -> Box<dyn AppleSide> {
            match decided {
                Plan::Status(state, reason) => {
                    status(&core, state, reason);
                    Box::new(StatusOnly)
                }
                Plan::Start(spec) => match start(spec, art, core.clone()) {
                    Some(live) => Box::new(live),
                    None => {
                        status(
                            &core,
                            AppleState::Unavailable,
                            Some(AppleReason::HelperFailing),
                        );
                        Box::new(StatusOnly)
                    }
                },
            }
        },
    ))
}

/// A token source that tells the worker the lifetime of every token it mints, so the card's expiry warning follows the
/// token each helper is configured with, a rotated one too.
struct ReportingTokens<T: TokenSource> {
    inner: T,
    worker: Sender<WorkerMsg>,
}

impl<T: TokenSource> TokenSource for ReportingTokens<T> {
    fn mint(&mut self) -> Result<IssuedToken, TokenError> {
        let issued = self.inner.mint()?;
        let _ = self
            .worker
            .send(WorkerMsg::TokenLifetime(issued.expires_in));
        Ok(issued)
    }
}

/// Starts the supervisor, the catalog and the worker thread.
fn start(spec: SpawnSpec, art: Arc<MemoryArt>, core: Sender<CoreMsg>) -> Option<Live> {
    let config = SupervisorConfig {
        spec,
        policy: Policy::default(),
        app_name: "Banana".into(),
        app_build: env!("CARGO_PKG_VERSION").into(),
    };
    // The worker's channel first, so the lifetime of the first token waits there until the worker runs.
    let (tx, rx) = mpsc::channel();
    let tokens = ReportingTokens {
        inner: StoredTokenSource::new(),
        worker: tx.clone(),
    };
    let handle = banana_apple::supervisor::start(config, tokens).ok()?;
    let commander = handle.sender();
    let handle = Arc::new(Mutex::new(handle));
    let notices = tx.clone();
    let catalog = Catalog::new(SharedHandle(Arc::clone(&handle)), move |notice| {
        let _ = notices.send(WorkerMsg::Notice(notice));
    })
    .ok()?;
    let diagnostics = Box::new(move || lock(&handle).diagnostics());
    let worker = Worker::new(
        commander,
        catalog,
        diagnostics,
        ArtPipe {
            fetcher: Arc::new(HttpFetcher::new()),
            store: art,
        },
        tx.clone(),
    );
    std::thread::Builder::new()
        .name("apple-worker".into())
        .spawn(move || {
            worker.run(rx, |out| {
                core.send(match out {
                    WorkerOut::Event(event) => CoreMsg::Apple(event),
                    WorkerOut::Log(line) => CoreMsg::AppleLog(line),
                })
                .is_ok()
            });
        })
        .ok()?;
    Some(Live { tx })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Sol (98ec8ea) finding 4: every token the supervisor mints, a rotated one too, reports its lifetime to the worker.
    #[test]
    fn every_minted_token_reports_its_lifetime_to_the_worker() {
        struct Rotating(Vec<Duration>);
        impl TokenSource for Rotating {
            fn mint(&mut self) -> Result<IssuedToken, TokenError> {
                let expires_in = self.0.pop().ok_or(TokenError)?;
                Ok(IssuedToken {
                    token: banana_core::secret::Secret::new("t".to_owned()),
                    expires_in,
                })
            }
        }
        let (tx, rx) = mpsc::channel();
        let day = Duration::from_secs(86_400);
        let mut tokens = ReportingTokens {
            inner: Rotating(vec![day * 60, day]),
            worker: tx,
        };
        assert!(tokens.mint().is_ok());
        assert!(tokens.mint().is_ok());
        assert!(tokens.mint().is_err(), "a failed mint reports nothing");
        let lifetimes: Vec<Duration> = rx
            .try_iter()
            .map(|message| match message {
                WorkerMsg::TokenLifetime(left) => left,
                _ => panic!("only lifetimes"),
            })
            .collect();
        assert_eq!(lifetimes, [day, day * 60]);
    }

    fn spec() -> SpawnSpec {
        SpawnSpec {
            electron_exe: PathBuf::from("C:/Banana/apple-player/electron.exe"),
            app_dir: PathBuf::from("C:/Banana/apple-player/app"),
            data_dir: PathBuf::from("C:/Users/x/AppData/Local/Banana/apple-player"),
        }
    }

    /// The two gates flip together, in one commit, with the UI that shows Apple Music.
    #[test]
    fn the_route_gate_and_the_helper_gate_are_one_switch() {
        let route = std::hint::black_box(APPLE_ROUTE_READY);
        let host = std::hint::black_box(banana_apple::APPLE_HOST_ENABLED);
        assert_eq!(
            route, host,
            "APPLE_ROUTE_READY and APPLE_HOST_ENABLED flip together"
        );
        if route {
            let ui = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/js");
            let mut found = false;
            for entry in std::fs::read_dir(ui).expect("ui/js").flatten() {
                let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
                found |= text.contains("appleStatus") && text.contains("appleSearch");
            }
            assert!(
                found,
                "the route is on, so the UI must show the Apple card and search"
            );
        }
    }

    #[test]
    #[cfg(not(feature = "apple-dev"))]
    fn with_default_features_nothing_about_apple_starts() {
        assert!(!std::hint::black_box(APPLE_ROUTE_READY));
        assert!(!std::hint::black_box(banana_apple::APPLE_HOST_ENABLED));
        assert!(starter(std::env::temp_dir(), Arc::new(MemoryArt::default())).is_none());
        // Even with a token and a helper, a gate that is off means no plan, so `supervisor::start` is never reached.
        for (route, host) in [(false, false), (true, false), (false, true)] {
            assert!(
                plan(route, host, Ok(()), Ok(spec())).is_none(),
                "{route} {host}"
            );
        }
    }

    /// Security (16597d4): a gate that is off means startup does not even read the Credential Manager or look for the
    /// helper.
    #[test]
    fn with_a_gate_off_startup_reads_nothing() {
        for (route, host) in [(false, false), (true, false), (false, true)] {
            let started = starter_with(
                route,
                host,
                || panic!("the token was read with a gate off"),
                || panic!("the helper was looked for with a gate off"),
                Arc::new(MemoryArt::default()),
            );
            assert!(started.is_none(), "{route} {host}");
        }
    }

    /// The status a plan shows, or `None` when it starts the helper.
    fn shown(
        token: Result<(), TokenProblem>,
        helper: Result<SpawnSpec, LocateError>,
    ) -> Option<(AppleState, Option<AppleReason>)> {
        match plan(true, true, token, helper).expect("both gates on") {
            Plan::Start(_) => None,
            Plan::Status(state, reason) => Some((state, reason)),
        }
    }

    #[test]
    fn the_helper_starts_only_with_a_token_and_a_found_helper() {
        use AppleReason as R;
        use AppleState as S;
        assert!(matches!(
            plan(true, true, Ok(()), Ok(spec())),
            Some(Plan::Start(started)) if started.electron_exe == spec().electron_exe
        ));
        assert_eq!(
            shown(Err(TokenProblem::Missing), Ok(spec())),
            Some((S::NotSetUp, None))
        );
        assert_eq!(
            shown(Err(TokenProblem::ExpiresSoon), Ok(spec())),
            Some((S::Unavailable, Some(R::TokenExpired)))
        );
        assert_eq!(
            shown(Err(TokenProblem::Unreadable), Ok(spec())),
            Some((S::Unavailable, Some(R::TokenInvalid)))
        );
        assert_eq!(
            shown(Ok(()), Err(LocateError::HelperMissing)),
            Some((S::NotInstalled, None))
        );
        assert_eq!(
            shown(Ok(()), Err(LocateError::UnsafePath)),
            Some((S::Unavailable, Some(R::DataDirUnusable)))
        );
        // A missing token wins over a missing helper: the first step to show is the token.
        assert_eq!(
            shown(Err(TokenProblem::Missing), Err(LocateError::HelperMissing)),
            Some((S::NotSetUp, None))
        );
    }
}
