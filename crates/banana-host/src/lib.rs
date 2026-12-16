//! Core-thread router: owns the session and turns decoded messages into
//! outbound messages, without touching any I/O.

use banana_api::{ApiError, AppleCatalog, MockAppleCatalog};
use banana_core::account::{AccountMatch, WipeReason};
use banana_core::ids::StorefrontId;
use banana_core::player::{PlayerCommand, PlayerReport};
use banana_core::queue::Origin;
use banana_core::session::{AccountEvent, Command, Effect, Input, QueueSnapshot, Session};
use banana_core::track::{SourceKind, SourceRef, TrackMeta};
use banana_ipc::{
    Inbound, IpcError, LOCKED_SETTINGS, LibMode, LibrarySnapshot, MAX_QUERY_BYTES, Outbound,
    ScanStatus, Sender, SettingKey, SettingsSnapshot, Skipped, TrayActionWire,
};
use banana_playback::{FakePlaybackEngine, FakeScript, PlaybackEngine};
use banana_store::Preferences;

use std::collections::HashSet;

mod demo_library;

/// Maximum number of results for a Demo search.
pub const DEMO_SEARCH_LIMIT: u8 = 25;
/// Collections stop filling at this many tracks.
pub const DEMO_COLLECTION_CAP: usize = 5_000;
/// Engine feedback rounds per call before the pump gives up.
pub const DEMO_PUMP_ROUNDS: usize = 16;
/// Longest stretch of virtual time one `tick` hands to the fake engine.
pub const DEMO_TICK_CAP_MS: u64 = 5_000;

/// `Demo` opens the session at startup and plays through a fake engine and
/// the mock catalog. `HeadlessTest` opens the session the same way but sends
/// player commands out as `Outbound::Player`. `Live` stays locked until sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostMode {
    Demo,
    HeadlessTest,
    Live,
}

#[derive(Debug)]
struct Demo {
    engine: FakePlaybackEngine,
    catalog: MockAppleCatalog,
    library: LibrarySnapshot,
    storefront: StorefrontId,
    last_tick_ms: u64,
}

#[derive(Debug)]
pub struct Router {
    session: Session,
    mode: HostMode,
    demo: Option<Demo>,
    wiped: Vec<WipeReason>,
    quit: bool,
    log: Vec<String>,
    /// Device preferences. The router does no I/O: the app hands in what it
    /// loaded and takes the changes back to save.
    prefs: Preferences,
    prefs_dirty: bool,
}

impl Router {
    pub fn new(mode: HostMode) -> Self {
        match mode {
            HostMode::Demo => {
                Self::with_demo_fixtures(MockAppleCatalog::demo(), FakeScript::default())
            }
            HostMode::HeadlessTest | HostMode::Live => Self::build(mode, None),
        }
    }

    /// A `Demo` router over the given fixtures, for tests that script the
    /// catalog or the engine.
    pub fn with_demo_fixtures(catalog: MockAppleCatalog, script: FakeScript) -> Self {
        // Asking the mock for its storefront would use up a failure a test
        // queued for the first search or collection, so name it directly.
        let storefront = StorefrontId::new("us").expect("static storefront id is valid");
        let demo = Demo {
            engine: FakePlaybackEngine::new(script),
            catalog,
            library: demo_library::snapshot(),
            storefront,
            last_tick_ms: 0,
        };
        Self::build(HostMode::Demo, Some(demo))
    }

    fn build(mode: HostMode, demo: Option<Demo>) -> Self {
        let mut router = Self {
            session: Session::default(),
            mode,
            demo,
            wiped: Vec::new(),
            quit: false,
            log: Vec::new(),
            prefs: Preferences::default(),
            prefs_dirty: false,
        };
        if mode != HostMode::Live {
            // The setup effects are not part of any client conversation, but
            // Demo still lets its engine see them so the two agree.
            let _ = router.apply(Input::Account(AccountEvent::Reauthorized {
                result: AccountMatch::Confirmed,
            }));
        }
        router
    }

    pub fn mode(&self) -> HostMode {
        self.mode
    }

    pub fn snapshot(&self) -> QueueSnapshot {
        self.session.snapshot()
    }

    /// True once a tray Quit or a Shell `quit` arrived. The core loop exits on it.
    pub fn quit_requested(&self) -> bool {
        self.quit
    }

    /// Hands in the preferences the app loaded at startup. Not a change: they
    /// are not saved back.
    pub fn set_preferences(&mut self, prefs: Preferences) {
        self.prefs = prefs;
        self.prefs_dirty = false;
    }

    pub fn preferences(&self) -> &Preferences {
        &self.prefs
    }

    /// The preferences to write to disk, once per change. `None` when nothing
    /// changed since the last call.
    pub fn take_prefs_to_save(&mut self) -> Option<Preferences> {
        std::mem::take(&mut self.prefs_dirty).then(|| self.prefs.clone())
    }

    /// The authoritative settings the page renders. Both modes persist the two
    /// shell settings. `mode` is always `Demo` until local folders exist.
    pub fn settings_snapshot(&self) -> SettingsSnapshot {
        SettingsSnapshot {
            mode: LibMode::Demo,
            keep_in_tray: self.prefs.close_to_tray,
            media_keys: self.prefs.media_keys,
            locked: LOCKED_SETTINGS.to_vec(),
            folders: Vec::new(),
            scan: ScanStatus::Idle {
                songs: 0,
                skipped: Skipped::default(),
            },
        }
    }

    fn set_setting(&mut self, key: SettingKey, value: bool) -> Vec<Outbound> {
        let slot = match key {
            SettingKey::KeepInTray => &mut self.prefs.close_to_tray,
            SettingKey::MediaKeys => &mut self.prefs.media_keys,
        };
        if *slot != value {
            *slot = value;
            self.prefs_dirty = true;
        }
        vec![Outbound::Settings(self.settings_snapshot())]
    }

    /// Log lines since the last call: names only, never payloads.
    pub fn drain_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// Decodes one frame (length prefix plus JSON body) from `sender`'s channel.
    pub fn handle(&mut self, sender: Sender, frame: &[u8]) -> Vec<Outbound> {
        match banana_ipc::decode(frame, sender) {
            Ok((id, message)) => self.relay_with_id(id, message),
            Err(code) => vec![Outbound::Error { code }],
        }
    }

    /// Relays a decoded message that has no envelope id. Search results carry
    /// `query_id` 0; use `relay_with_id` when the id is known.
    pub fn relay(&mut self, message: Inbound) -> Vec<Outbound> {
        self.relay_with_id(0, message)
    }

    pub fn relay_with_id(&mut self, id: u32, message: Inbound) -> Vec<Outbound> {
        let demo = self.demo.is_some();
        let (input, needs_snapshot) = match message {
            Inbound::Command(command) => match self.prepare(command) {
                Ok(command) => (Input::Command(command), true),
                Err(code) => return vec![Outbound::Error { code }],
            },
            Inbound::PlayerReport(report) => (Input::Player(report), false),
            Inbound::SignOut => (Input::Account(AccountEvent::SignedOut), true),
            Inbound::Activate => return vec![Outbound::Snapshot(self.session.snapshot())],
            Inbound::Quit => {
                self.quit = true;
                return Vec::new();
            }
            Inbound::WindowClosed => return Vec::new(),
            Inbound::RequestLibrary => {
                return vec![match &self.demo {
                    Some(demo) => Outbound::Library(demo.library.clone()),
                    None => Outbound::Error {
                        code: IpcError::NotAllowed,
                    },
                }];
            }
            Inbound::RequestSettings => {
                return vec![Outbound::Settings(self.settings_snapshot())];
            }
            Inbound::SetSetting { key, value } => return self.set_setting(key, value),
            Inbound::Search { query } if demo => return vec![self.search(id, &query)],
            Inbound::TrayAction(action) if demo => match action {
                TrayActionWire::PlayPause => (Input::Command(Command::TogglePlay), true),
                TrayActionWire::Next => (Input::Command(Command::Next), true),
                TrayActionWire::Previous => (Input::Command(Command::Previous), true),
                TrayActionWire::ShowWindow => {
                    return vec![Outbound::Snapshot(self.session.snapshot())];
                }
                TrayActionWire::Quit => {
                    self.quit = true;
                    return Vec::new();
                }
            },
            Inbound::Search { .. }
            | Inbound::Authorized { .. }
            | Inbound::AuthFailed { .. }
            | Inbound::RequestDiagnostics
            | Inbound::TrayAction(_) => {
                return vec![Outbound::Error {
                    code: IpcError::NotAllowed,
                }];
            }
        };

        let (mut outbound, sent_snapshot) = self.apply(input);
        if needs_snapshot && !sent_snapshot {
            outbound.push(Outbound::Snapshot(self.session.snapshot()));
        }
        outbound
    }

    /// Feeds the clock to the session so a pending handoff can complete. In
    /// Demo the fake engine first plays the time since the last tick.
    pub fn tick(&mut self, now_ms: u64) -> Vec<Outbound> {
        let mut outbound = Vec::new();
        if let Some(demo) = &mut self.demo {
            let elapsed = now_ms
                .saturating_sub(demo.last_tick_ms)
                .min(DEMO_TICK_CAP_MS);
            demo.last_tick_ms = demo.last_tick_ms.max(now_ms);
            demo.engine
                .advance(u32::try_from(elapsed).expect("capped at DEMO_TICK_CAP_MS"));
            outbound = self.pump(Vec::new());
        }
        outbound.extend(self.apply(Input::Tick { now_ms }).0);
        outbound
    }

    /// Wipe completions since the last call, for the app to coordinate.
    pub fn take_wiped(&mut self) -> Vec<WipeReason> {
        std::mem::take(&mut self.wiped)
    }

    /// UI metadata never assigns a core lane position, and Demo fills
    /// collections from its library or catalog because the decoder leaves them empty.
    fn prepare(&mut self, command: Command) -> Result<Command, IpcError> {
        Ok(match command {
            Command::PlayNow { track, .. } => Command::PlayNow {
                track,
                origin: Origin::Pick,
            },
            Command::StartCollection {
                source, start_at, ..
            } if self.demo.is_some() => {
                let tracks = self.collection(&source).map_err(|error| {
                    self.log
                        .push(format!("catalog error on collection: {error:?}"));
                    IpcError::NotAllowed
                })?;
                Command::StartCollection {
                    source,
                    tracks,
                    start_at,
                }
            }
            command => command,
        })
    }

    fn search(&mut self, id: u32, query: &str) -> Outbound {
        if query.len() > MAX_QUERY_BYTES {
            return Outbound::Error {
                code: IpcError::Bounds,
            };
        }
        let demo = self.demo.as_ref().expect("search runs in Demo only");
        match demo
            .catalog
            .search_songs(&demo.storefront, query, DEMO_SEARCH_LIMIT, 0)
        {
            Ok(page) => {
                let needle = query.trim().to_lowercase();
                let matches_library = demo
                    .library
                    .songs
                    .iter()
                    .filter_map(|song| demo_library::track(&demo.library, song))
                    .filter(|track| {
                        track.title.as_str().to_lowercase().contains(&needle)
                            || track.artist.as_str().to_lowercase().contains(&needle)
                            || track.album.as_ref().is_some_and(|album| {
                                album.as_str().to_lowercase().contains(&needle)
                            })
                    });
                let mut seen = HashSet::new();
                let tracks = page
                    .items
                    .into_iter()
                    .chain(matches_library)
                    .filter(|track| seen.insert(track.identity.clone()))
                    .take(usize::from(DEMO_SEARCH_LIMIT))
                    .collect();
                Outbound::SearchResults {
                    query_id: id,
                    tracks,
                }
            }
            Err(error) => {
                self.log.push(format!("catalog error on search: {error:?}"));
                Outbound::Error {
                    code: IpcError::NotAllowed,
                }
            }
        }
    }

    fn collection(&self, source: &SourceRef) -> Result<Vec<TrackMeta>, ApiError> {
        let demo = self.demo.as_ref().expect("collections fill in Demo only");
        if source.kind == SourceKind::Album {
            let album = demo
                .library
                .albums
                .iter()
                .find(|album| album.id == source.id.as_str())
                .ok_or(ApiError::NotFound)?;
            return album
                .song_ids
                .iter()
                .map(|id| {
                    let song = demo.library.songs.iter().find(|song| song.id == *id)?;
                    demo_library::track(&demo.library, song)
                })
                .collect::<Option<Vec<_>>>()
                .ok_or(ApiError::NotFound);
        }
        let mut tracks = Vec::new();
        let mut cursor = None;
        loop {
            let page = demo
                .catalog
                .collection_tracks(&demo.storefront, source, cursor.as_ref())?;
            tracks.extend(page.items);
            if tracks.len() >= DEMO_COLLECTION_CAP {
                tracks.truncate(DEMO_COLLECTION_CAP);
                break;
            }
            match page.next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        Ok(tracks)
    }

    /// Runs one input and maps its effects. The flag says a snapshot was sent.
    fn apply(&mut self, input: Input) -> (Vec<Outbound>, bool) {
        let mut outbound = Vec::new();
        let mut sent_snapshot = false;
        let mut players = Vec::new();
        self.map_effects(input, &mut outbound, &mut sent_snapshot, &mut players);
        if self.demo.is_some() {
            for message in self.pump(players) {
                sent_snapshot |= matches!(message, Outbound::Snapshot(_));
                outbound.push(message);
            }
        }
        (outbound, sent_snapshot)
    }

    /// Feeds one input to the session. Player commands go out as
    /// `Outbound::Player` outside Demo and are collected for the engine in Demo.
    fn map_effects(
        &mut self,
        input: Input,
        outbound: &mut Vec<Outbound>,
        sent_snapshot: &mut bool,
        players: &mut Vec<PlayerCommand>,
    ) {
        let demo = self.demo.is_some();
        for effect in self.session.handle(input) {
            outbound.push(match effect {
                Effect::State(snapshot) => {
                    *sent_snapshot = true;
                    Outbound::Snapshot(snapshot)
                }
                Effect::Player(command) if demo => {
                    players.push(command);
                    continue;
                }
                Effect::Player(command) => Outbound::Player(command),
                Effect::Prompt(prompt) => Outbound::Prompt(prompt),
                Effect::Notice(notice) => Outbound::Notice(notice),
                Effect::Wiped(reason) => {
                    self.wiped.push(reason);
                    continue;
                }
            });
        }
    }

    /// Demo only: applies player commands to the fake engine and feeds its
    /// reports back to the session until both are quiet, for at most
    /// `DEMO_PUMP_ROUNDS` rounds. The engine's pending reports are drained
    /// even when there are no commands, so `tick` can use it too.
    fn pump(&mut self, mut commands: Vec<PlayerCommand>) -> Vec<Outbound> {
        let mut outbound = Vec::new();
        let mut sent_snapshot = false;
        let stop = run_pump(
            self,
            &mut commands,
            |router, commands| {
                let demo = router.demo.as_mut().expect("pump runs in Demo only");
                for command in commands.drain(..) {
                    if let Err(error) = demo.engine.apply(&command) {
                        router.log.push(format!("engine error: {error:?}"));
                        return None;
                    }
                }
                Some(demo.engine.drain_reports())
            },
            |router, reports, commands| {
                for report in reports {
                    router.map_effects(
                        Input::Player(report),
                        &mut outbound,
                        &mut sent_snapshot,
                        commands,
                    );
                }
            },
        );
        if stop == PumpStop::Capped {
            self.log.push(format!(
                "engine pump stopped after {DEMO_PUMP_ROUNDS} rounds"
            ));
        }
        outbound
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PumpStop {
    Quiet,
    EngineError,
    Capped,
}

/// The pump loop on its own so its round cap can be tested without a real
/// feedback loop. `engine` applies the pending commands and returns the
/// reports, or `None` on an engine error. `feed` hands the reports to the
/// session and collects the next commands.
fn run_pump<S>(
    state: &mut S,
    commands: &mut Vec<PlayerCommand>,
    mut engine: impl FnMut(&mut S, &mut Vec<PlayerCommand>) -> Option<Vec<PlayerReport>>,
    mut feed: impl FnMut(&mut S, Vec<PlayerReport>, &mut Vec<PlayerCommand>),
) -> PumpStop {
    for _ in 0..DEMO_PUMP_ROUNDS {
        let Some(reports) = engine(state, commands) else {
            return PumpStop::EngineError;
        };
        if reports.is_empty() && commands.is_empty() {
            return PumpStop::Quiet;
        }
        feed(state, reports, commands);
    }
    PumpStop::Capped
}

#[cfg(test)]
mod pump_tests {
    use super::*;
    use banana_core::ids::EntryId;

    #[test]
    fn an_endless_feedback_loop_stops_after_the_round_cap() {
        // (applied, fed)
        let mut counts = (0_usize, 0_usize);
        let stop = run_pump(
            &mut counts,
            &mut vec![PlayerCommand::Play],
            |counts, commands| {
                counts.0 += commands.drain(..).count();
                Some(vec![PlayerReport::Started {
                    entry: EntryId::from_raw(1),
                }])
            },
            |counts, _, commands| {
                counts.1 += 1;
                commands.push(PlayerCommand::Play);
            },
        );
        assert_eq!(stop, PumpStop::Capped);
        assert_eq!(counts, (DEMO_PUMP_ROUNDS, DEMO_PUMP_ROUNDS));
    }

    #[test]
    fn an_engine_error_stops_the_pump_at_once() {
        let mut rounds = 0_usize;
        let stop = run_pump(
            &mut rounds,
            &mut vec![PlayerCommand::Play],
            |rounds, _| {
                *rounds += 1;
                None
            },
            |_, _, _| unreachable!("no reports after an engine error"),
        );
        assert_eq!(stop, PumpStop::EngineError);
        assert_eq!(rounds, 1);
    }

    #[test]
    fn a_quiet_engine_ends_the_pump_in_one_round() {
        let stop = run_pump(
            &mut (),
            &mut Vec::new(),
            |_, _| Some(Vec::new()),
            |_, _, _| unreachable!("nothing to feed"),
        );
        assert_eq!(stop, PumpStop::Quiet);
    }

    #[test]
    fn the_demo_engine_logs_its_error_by_name_and_stops() {
        let mut router = Router::new(HostMode::Demo);
        router
            .demo
            .as_mut()
            .expect("demo router has a demo engine")
            .engine
            .crash();
        let _ = router.drain_log();
        let _ = router.pump(vec![PlayerCommand::Play]);
        let log = router.drain_log();
        assert_eq!(log.len(), 1, "{log:?}");
        assert!(log[0].starts_with("engine error: "), "{log:?}");
    }
}
