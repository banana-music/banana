//! Core-thread router: owns the session and turns decoded messages into
//! outbound messages, without touching any I/O.

use banana_api::{ApiError, AppleCatalog, MockAppleCatalog};
use banana_core::account::{AccountMatch, WipeReason};
use banana_core::ids::{StorefrontId, TrackIdentity};
use banana_core::player::{PlayerCommand, PlayerReport};
use banana_core::queue::{Origin, RepeatMode};
use banana_core::session::{AccountEvent, Command, Effect, Input, QueueSnapshot, Session};
use banana_core::sound::{
    AppleEqualizer, AudioLevels, BAND_HZ, CROSSFADE_MAX_SECS, CROSSFADE_MIN_SECS, Loudness,
    clamp_steps,
};
use banana_core::track::{PlainText, SourceKind, SourceRef, TrackMeta};
use banana_ipc::{
    BrowseProblem, Inbound, IpcError, LOCKED_SETTINGS, LibMode, LibrarySnapshot, ListenerSave,
    LocalLibrary, LockedSetting, MAX_QUERY_BYTES, Outbound, ScanStatus, Sender, SettingKey,
    SettingsSnapshot, Skipped, SoundChange, SoundLock, SoundSnapshot, TrayActionWire,
};
use banana_playback::{FakePlaybackEngine, FakeScript, PlaybackEngine};
use banana_store::Preferences;

use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};

/// The shortest wait before more pages of a big library go out, so that clicks and other messages pass between them.
const LIBRARY_PAGE_PACE: Duration = Duration::from_millis(15);

/// The official Spotify add-on. Connecting it lets Banana show the account's library; disconnecting it takes that back.
const SPOTIFY_ADDON_ID: &str = "spotify-librespot";

mod addons;
mod apple;
mod artist_look;
mod demo_library;
mod isrc;
mod listen;
mod listener;
mod local;
mod lyrics;
mod queue_art;
mod soundcloud;
mod startup;
mod stream_fade;
mod update;
mod web_output;
pub use addons::AddonRequest;
pub use artist_look::{APPLE_ARTIST_LOOK, ArtistLookRequest};

/// Something the page asked of the theme gallery. The desktop does it.
#[derive(Debug, PartialEq, Eq)]
pub enum GalleryAsk {
    Open,
    Install(String),
    Remove(String),
}
pub use apple::{
    APPLE_ALLOWLIST_CAP, APPLE_LISTEN_REQUESTS, AppleAccount, AppleEvent, AppleListenFound,
    AppleRequest,
};
pub use isrc::{MAX_ISRCS, is_isrc};
pub use listen::{ListenEvent, ListenId, ListenSong, Sources};
pub use listener::ListenerText;
pub use local::ShellRequest;
pub use lyrics::{LyricsRequest, OnlineRequest};
pub use queue_art::{QUEUE_ART_NEXT, QUEUE_ART_ROWS, QueueArtPlace, QueueArtRow};
pub use soundcloud::{
    Access, LinkRequest, ListRequest, Listed, Listing, MAX_LISTED_SONGS, MAX_PLAYLIST_SONGS,
    Member, PlaylistRequest, ResolvedLink, ResolvedPlaylist, SoundCloudFade, resolve_link,
    resolve_playlist,
};
pub use startup::StartupRegistration;
use stream_fade::{Blend, Next, Service, StreamFade};
pub use stream_fade::{FADE_STEP_MS, FULL_GAIN};
pub use update::UpdateOutcome;

/// What would stop a player whose song is still the tail of a blend.
#[derive(Default)]
struct Held {
    pc: Option<PlayerCommand>,
    apple: Option<AppleRequest>,
}

/// Maximum number of results for a Demo search.
pub const DEMO_SEARCH_LIMIT: u8 = 25;
/// Collections stop filling at this many tracks.
pub const DEMO_COLLECTION_CAP: usize = 5_000;
/// Engine feedback rounds per call before the pump gives up.
pub const DEMO_PUMP_ROUNDS: usize = 16;
/// Longest stretch of virtual time one `tick` hands to the fake engine.
pub const DEMO_TICK_CAP_MS: u64 = 5_000;
/// The oldest a local position report can be and still be told to the page as that old. The core loop turns about every
/// quarter second, so anything much older means the playhead and the report do not belong together.
const MAX_REPORT_AGE_MS: u32 = 1_000;

/// `Demo` opens the session at startup and plays through a fake engine and
/// the mock catalog. `Local` plays from the supplied library and engine.
/// `HeadlessTest` opens the session the same way but sends
/// player commands out as `Outbound::Player`. `Live` stays locked until sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostMode {
    Demo,
    Local,
    HeadlessTest,
    Live,
}

#[derive(Debug)]
struct Demo {
    engine: Box<FakePlaybackEngine>,
    catalog: MockAppleCatalog,
    library: LibrarySnapshot,
    storefront: StorefrontId,
    last_tick_ms: u64,
}

pub struct Router {
    session: Session,
    mode: HostMode,
    demo: Option<Demo>,
    local_engine: Option<Box<dyn PlaybackEngine + Send>>,
    local: local::Local,
    roots: Vec<PlainText>,
    missing_roots: Vec<PlainText>,
    scan: ScanStatus,
    shell_requests: Vec<ShellRequest>,
    wiped: Vec<WipeReason>,
    quit: bool,
    log: Vec<String>,
    /// Device preferences. The router does no I/O: the app hands in what it
    /// loaded and takes the changes back to save.
    prefs: Preferences,
    prefs_dirty: bool,
    /// The page's own document on its way to the shell, which keeps it.
    listener: listener::Inbox,
    /// The saved queue, held until the library can name its songs. Dropped when the user starts anything first.
    pending_resume: Option<banana_core::session::ResumeState>,
    /// The session revision right after the saved queue came back. Until it moves, the user has done nothing, so there
    /// is nothing new to save, and the saved file is left as it was.
    resume_baseline: Option<u64>,
    /// The saved queue has to be deleted: the switch went off or the queue was cleared.
    clear_resume: bool,
    /// The sound lock and loudness source the page was last told about.
    sound_seen: (Option<SoundLock>, Loudness),
    /// The audio levels the page was last told about.
    levels_seen: Option<AudioLevels>,
    /// The full screen player is open, so the page wants the audio levels.
    watching_levels: bool,
    /// The page asked for the color themes; the shell reads the folder.
    themes_asked: bool,
    /// The listener asked for the themes folder; the shell opens it.
    themes_folder_asked: bool,
    /// What the page asked of the theme gallery, in order, for the shell.
    gallery_asked: Vec<GalleryAsk>,
    last_audio_output: Option<banana_ipc::settings::AudioOutputSnapshot>,
    soundcloud: soundcloud::SoundCloud,
    apple: apple::Apple,
    web: web_output::WebOutputs,
    /// The system's open-at-sign-in entry, when the shell supplies one.
    startup: Option<Box<dyn StartupRegistration>>,
    /// True when the build supplies a public Discord application ID for local RPC.
    discord_available: bool,
    addons: addons::Addons,
    /// Apple Music's look for Spotify and SoundCloud artist pages, queued for the desktop.
    artist_looks: artist_look::ArtistLooks,
    /// Crossfade for the songs that Apple Music and SoundCloud play.
    stream_fade: StreamFade,
    /// Where a player other than the local engine (an add-on, SoundCloud or Apple Music) was last heard: the place its
    /// last report gave, and when that report came, or when the song started, stopped or went on.
    heard: Option<banana_playback::Playhead>,
    held: Held,
    lyrics_request: Option<LyricsRequest>,
    /// The newest `lyricsSearch` the shell has not taken: its message id and text.
    lyrics_search: Option<(u32, String)>,
    lookups: lyrics::Lookups,
    updates: update::Updates,
    /// Song trackers callers asked for ([`Router::listen_to_songs`]). Empty unless one did.
    listens: Vec<Option<listen::Listen>>,
    /// The ISRCs of songs a service named, for Listen together.
    isrcs: isrc::Isrcs,
}

impl std::fmt::Debug for Router {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Router")
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

fn idle_scan() -> ScanStatus {
    ScanStatus::Idle {
        songs: 0,
        skipped: Skipped::default(),
    }
}

impl Router {
    /// Whether a request for `target` of `source` is a Spotify playlist that the listener does not let Banana show yet.
    fn spotify_playlist_held(&self, source: &str, target: &str) -> bool {
        source == "spotify"
            && target.trim().starts_with("spotify:playlist:")
            && !self.prefs.spotify_library
    }

    pub fn new(mode: HostMode) -> Self {
        match mode {
            HostMode::Demo => {
                Self::with_demo_fixtures(MockAppleCatalog::demo(), FakeScript::default())
            }
            // A native engine is supplied by the desktop with `with_local`.
            HostMode::Local => Self::with_local(
                Box::new(FakePlaybackEngine::new(FakeScript {
                    confirm_delay_ms: 0,
                    ..FakeScript::default()
                })),
                LocalLibrary::default(),
            ),
            HostMode::HeadlessTest | HostMode::Live => Self::build(mode, None, None),
        }
    }

    /// A `Demo` router over the given fixtures, for tests that script the
    /// catalog or the engine.
    pub fn with_demo_fixtures(catalog: MockAppleCatalog, script: FakeScript) -> Self {
        Self::build(HostMode::Demo, Some(Self::demo(catalog, script)), None)
    }

    /// Starts in Demo and keeps the supplied engine ready for a Local switch.
    pub fn with_engines(engine: Box<dyn PlaybackEngine + Send>) -> Self {
        Self::build(
            HostMode::Demo,
            Some(Self::demo(MockAppleCatalog::demo(), FakeScript::default())),
            Some(engine),
        )
    }

    /// Starts in Local with an initial library, such as a cached scan.
    pub fn with_local(engine: Box<dyn PlaybackEngine + Send>, library: LocalLibrary) -> Self {
        let mut router = Self::build(
            HostMode::Local,
            Some(Self::demo(MockAppleCatalog::demo(), FakeScript::default())),
            Some(engine),
        );
        router.set_library(library);
        router
    }

    fn demo(catalog: MockAppleCatalog, script: FakeScript) -> Demo {
        // Asking the mock for its storefront would use up a failure a test
        // queued for the first search or collection, so name it directly.
        let storefront = StorefrontId::new("us").expect("static storefront id is valid");
        Demo {
            engine: Box::new(FakePlaybackEngine::new(script)),
            catalog,
            library: demo_library::snapshot(),
            storefront,
            last_tick_ms: 0,
        }
    }

    fn build(
        mode: HostMode,
        demo: Option<Demo>,
        local_engine: Option<Box<dyn PlaybackEngine + Send>>,
    ) -> Self {
        let mut router = Self {
            session: Session::default(),
            mode,
            demo,
            local_engine,
            local: local::Local::default(),
            roots: Vec::new(),
            missing_roots: Vec::new(),
            scan: idle_scan(),
            shell_requests: Vec::new(),
            wiped: Vec::new(),
            quit: false,
            log: Vec::new(),
            prefs: Preferences::default(),
            prefs_dirty: false,
            listener: listener::Inbox::default(),
            pending_resume: None,
            resume_baseline: None,
            clear_resume: false,
            sound_seen: (None, Loudness::default()),
            levels_seen: None,
            watching_levels: false,
            themes_asked: false,
            themes_folder_asked: false,
            gallery_asked: Vec::new(),
            last_audio_output: None,
            soundcloud: soundcloud::SoundCloud::default(),
            apple: apple::Apple::default(),
            web: web_output::WebOutputs::default(),
            startup: None,
            discord_available: false,
            addons: addons::Addons::default(),
            artist_looks: artist_look::ArtistLooks::default(),
            stream_fade: StreamFade::default(),
            heard: None,
            held: Held::default(),
            lyrics_request: None,
            lyrics_search: None,
            lookups: lyrics::Lookups::default(),
            updates: update::Updates::default(),
            listens: Vec::new(),
            isrcs: isrc::Isrcs::default(),
        };
        router.apply_saved_volume();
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

    /// Hands the router the system's open-at-sign-in entry. Without one the setting stays locked off.
    pub fn set_startup_registration(&mut self, control: Box<dyn StartupRegistration>) {
        self.startup = Some(control);
    }

    /// Marks local Discord Rich Presence as available in this build (public client ID configured).
    pub fn enable_discord(&mut self) {
        self.discord_available = true;
    }

    /// The desktop runs an add-on supervisor. From now on `providerSearch`, `setAddonEnabled`, `installAddon` and
    /// `uninstallAddon` are queued for it (see [`Router::take_addon_requests`]), and opening Settings asks it for the
    /// add-on list.
    pub fn enable_addons(&mut self) {
        self.addons.enabled = true;
        // The supervisor attaches after the saved volume was applied, so it is told what that is.
        self.addons
            .start_at_volume(self.prefs.volume, self.prefs.muted);
    }

    /// The desktop just installed the SoundCloud add-on for the first time (`true`), or uninstalled it (`false`).
    /// Installing turns SoundCloud on Home on; uninstalling resets the choice and brings its button back.
    pub fn soundcloud_home_installed(&mut self, installed: bool) -> Vec<Outbound> {
        if self.prefs.soundcloud_home == installed && !self.prefs.soundcloud_home_hidden {
            return Vec::new();
        }
        self.prefs.soundcloud_home = installed;
        self.prefs.soundcloud_home_hidden = false;
        self.prefs_dirty = true;
        vec![Outbound::Settings(self.settings_snapshot())]
    }

    /// The add-on requests the page sent since the last call, in order.
    pub fn take_addon_requests(&mut self) -> Vec<AddonRequest> {
        std::mem::take(&mut self.addons.requests)
    }

    /// What the page asked about Soloist since the last call, in order.
    pub fn take_soloist_requests(&mut self) -> Vec<banana_ipc::SoloistOp> {
        std::mem::take(&mut self.addons.soloist)
    }

    /// Switches from Local to Demo. Returns the new snapshot and settings.
    pub fn enter_demo(&mut self) -> Vec<Outbound> {
        self.switch_mode(HostMode::Local, HostMode::Demo)
    }

    /// Switches from Demo to Local when a Local engine was configured.
    /// Returns the new snapshot and settings.
    pub fn enter_local(&mut self) -> Vec<Outbound> {
        if self.local_engine.is_none() {
            return Vec::new();
        }
        self.switch_mode(HostMode::Demo, HostMode::Local)
    }

    fn switch_mode(&mut self, from: HostMode, to: HostMode) -> Vec<Outbound> {
        if self.mode != from {
            return Vec::new();
        }
        self.soundcloud.invalidate_links();
        // Use the session's existing reset path so entry IDs and revisions
        // remain monotonic. A mode switch is internal, not a sign-out.
        for effect in self.session.handle(Input::Account(AccountEvent::SignedOut)) {
            if let Effect::Player(PlayerCommand::ResetSession) = effect {
                self.apply_engine_command(&PlayerCommand::ResetSession);
            }
        }
        if let Some(engine) = self.active_engine() {
            // Reports from an engine being parked cannot affect the next mode.
            engine.drain_reports();
        }
        self.mode = to;
        self.apply_saved_volume();
        if to == HostMode::Demo {
            self.local.set_library(LocalLibrary::default());
            self.scan = idle_scan();
        } else {
            self.local.invalidate_pages();
        }
        let _ = self.apply(Input::Account(AccountEvent::Reauthorized {
            result: AccountMatch::Confirmed,
        }));
        vec![
            self.snapshot_message(self.session.snapshot()),
            Outbound::Settings(self.settings_snapshot()),
        ]
    }

    /// Installs the scanner's data and abandons pages from the prior generation.
    pub fn set_library(&mut self, library: LocalLibrary) {
        self.local.set_library(library);
    }

    /// Holds the queue saved by the last run until the library is ready. Only a Local router with the switch on keeps it.
    pub fn stage_resume(&mut self, state: Option<banana_core::session::ResumeState>) {
        if self.mode == HostMode::Local && self.prefs.resume {
            self.pending_resume = state;
        }
    }

    /// Puts the saved queue back, paused, once the scan has installed the library and the engine's file index. Songs that
    /// are gone are skipped; when the current song is gone the next one that exists starts at 0:00. Does nothing when the
    /// user already started something, or when there is nothing saved. A file with no current song brings back only
    /// Shuffle and Repeat: an older Banana saved the local songs left behind an Apple Music or SoundCloud song that way.
    pub fn restore_paused(&mut self) -> Vec<Outbound> {
        let Some(state) = self
            .pending_resume
            .take()
            .filter(|_| self.mode == HostMode::Local)
        else {
            return Vec::new();
        };
        let saved_up_next = if state.current.is_some() {
            &state.up_next[..]
        } else {
            &[]
        };
        let mut up_next: VecDeque<_> = saved_up_next
            .iter()
            .enumerate()
            .filter_map(|(place, id)| {
                let place = place as u32;
                let marks = (state.auto.contains(&place), state.related.contains(&place));
                Some((self.local.track(id).cloned()?, marks))
            })
            .collect();
        let mut current = state
            .current
            .as_ref()
            .and_then(|id| self.local.track(id).cloned());
        let mut position_ms = state.position_ms;
        if current.is_none() {
            position_ms = 0;
            current = up_next.pop_front().map(|(track, _)| track);
        }
        // The places move up when a saved song is gone.
        let auto = (0..)
            .zip(&up_next)
            .filter_map(|(place, (_, (auto, _)))| auto.then_some(place))
            .collect();
        let related = (0..)
            .zip(&up_next)
            .filter_map(|(place, (_, (_, related)))| related.then_some(place))
            .collect();
        let outbound = self
            .apply(Input::RestorePaused {
                current,
                position_ms,
                up_next: up_next.into_iter().map(|(track, _)| track).collect(),
                auto,
                related,
                shuffle: state.shuffle,
                repeat: state.repeat,
            })
            .0;
        self.resume_baseline = Some(self.session.resume_revision());
        outbound
    }

    /// The session revision to save, or None when there is nothing to save yet: the switch is off or the route is not
    /// Local, the saved queue has not come back, or it has come back and nothing has happened since.
    pub fn resume_revision(&self) -> Option<u64> {
        if self.mode != HostMode::Local || !self.prefs.resume || self.pending_resume.is_some() {
            return None;
        }
        Some(self.session.resume_revision())
            .filter(|revision| Some(*revision) != self.resume_baseline)
    }

    /// Stays the same while only the place in the song moves (see [`Router::resume_revision`]).
    pub fn state_revision(&self) -> u64 {
        self.session.state_revision()
    }

    pub fn resume_state(
        &self,
    ) -> Option<(
        Option<banana_core::ids::EntryId>,
        bool,
        banana_core::session::ResumeState,
    )> {
        self.session.resume_state(banana_store::RESUME_QUEUE_CAP)
    }

    /// True once after the switch went off or the queue was cleared: the saved file has to go.
    pub fn take_clear_resume(&mut self) -> bool {
        std::mem::take(&mut self.clear_resume)
    }

    /// Updates folder display labels and switches modes at the empty boundary.
    /// Returns settings and, on a switch, the empty queue snapshot.
    pub fn set_roots(&mut self, roots: Vec<PlainText>) -> Vec<Outbound> {
        self.roots = roots;
        self.roots.truncate(16);
        self.missing_roots
            .retain(|folder| self.roots.contains(folder));
        // With Apple Music on, the mode was decided at startup and stays Local.
        let switched = if self.apple.enabled {
            Vec::new()
        } else if self.roots.is_empty() {
            self.enter_demo()
        } else {
            self.enter_local()
        };
        if switched.is_empty() {
            vec![Outbound::Settings(self.settings_snapshot())]
        } else {
            switched
        }
    }

    /// The saved folders the last finished scan could not reach. The page learns of them with the next settings.
    pub fn set_missing_folders(&mut self, folders: Vec<PlainText>) {
        self.missing_roots = folders;
    }

    /// Returns the settings update for the page. A completed scan should
    /// install its library before publishing the Idle status.
    pub fn set_scan_status(&mut self, scan: ScanStatus) -> Vec<Outbound> {
        self.scan = scan;
        vec![Outbound::Settings(self.settings_snapshot())]
    }

    /// Takes shell work once, in the order the page requested it.
    pub fn take_shell_requests(&mut self) -> Vec<ShellRequest> {
        std::mem::take(&mut self.shell_requests)
    }

    pub fn snapshot(&self) -> QueueSnapshot {
        self.session.snapshot()
    }

    /// The current song with its cover, as the page draws it, and none of the songs after it. For Discord, which is asked
    /// about four times a second.
    pub fn current_with_art(&self) -> QueueSnapshot {
        let mut snapshot = self.session.snapshot_of_current();
        self.apple_art(&mut snapshot);
        self.addons.soundcloud_art(&mut snapshot);
        self.addons.addon_art(&mut snapshot);
        self.queue_cover(&mut snapshot);
        snapshot
    }

    /// The current song and nothing after it, without covers. Cheap enough for every turn of the core loop.
    pub fn current_only(&self) -> QueueSnapshot {
        self.session.snapshot_of_current()
    }

    /// Where the current song is as last heard: the local engine's playhead in Local mode, or the last report of the player
    /// that has the song (an add-on, SoundCloud or Apple Music), dated when Banana got it.
    pub fn playhead(&self) -> Option<banana_playback::Playhead> {
        if self.other_player() {
            return self.heard;
        }
        match self.mode {
            HostMode::Local => self.local_engine.as_deref()?.playhead(),
            _ => None,
        }
    }

    /// The local library's songs, for listen together to look one up by its tags.
    pub fn local_songs(&self) -> impl Iterator<Item = &TrackMeta> {
        self.local.songs()
    }

    /// A song of a service as its own answers named it to this Banana, when one did. Nothing is asked for it.
    pub fn named_song(&self, song: &TrackIdentity) -> Option<&TrackMeta> {
        match song {
            TrackIdentity::Catalog(_) => self.named_apple_track(song),
            _ => self.addons.named_track(song),
        }
    }

    /// The public address of a picture of the first artist of an Apple Music song, when Apple named one in an answer Banana
    /// already had. Nothing is asked for it.
    pub fn artist_picture(&self, song: &TrackIdentity) -> Option<&str> {
        let TrackIdentity::Catalog(id) = song else {
            return None;
        };
        self.apple.artist_pictures.get(id).map(String::as_str)
    }

    /// True once a tray Quit or a Shell `quit` arrived. The core loop exits on it.
    pub fn quit_requested(&self) -> bool {
        self.quit
    }

    /// Hands in the preferences the app loaded at startup. Not a change: they
    /// are not saved back.
    pub fn set_preferences(&mut self, prefs: Preferences) {
        self.prefs = prefs;
        self.prefs.volume = self.prefs.volume.min(100);
        self.prefs.sound = self.prefs.sound.sanitized();
        self.prefs_dirty = false;
        if let Some(engine) = &mut self.local_engine {
            engine.select_output_device(self.prefs.output_device.clone());
            engine.set_output_quality(self.prefs.output_quality);
        }
        self.refresh_web_output();
        self.apply_saved_volume();
        self.apply_sound();
    }

    fn apply_saved_volume(&mut self) {
        if matches!(self.mode, HostMode::Demo | HostMode::Local) {
            self.apply_engine_command(&PlayerCommand::SetVolume {
                percent: self.prefs.volume,
                muted: self.prefs.muted,
            });
        }
    }

    fn playlist_genre_reply(&self, key: String) -> Outbound {
        let genre = self.prefs.playlist_genre(&key).map(str::to_owned);
        Outbound::PlaylistGenre { key, genre }
    }

    fn lyrics_offset_reply(&self, key: String) -> Outbound {
        let ms = self.prefs.lyrics_offset(&key);
        Outbound::LyricsOffset { key, ms }
    }

    pub fn preferences(&self) -> &Preferences {
        &self.prefs
    }

    /// Marks or clears the Apple sign out the next start still has to do.
    pub fn set_apple_sign_out_owed(&mut self, owed: bool) {
        if owed && self.prefs.apple_signed_in.take().is_some() {
            // Not known again until the player answers: Apple can refuse the sign out.
            self.prefs_dirty = true;
        }
        if self.prefs.apple_sign_out_owed != owed {
            self.prefs.apple_sign_out_owed = owed;
            self.prefs_dirty = true;
        }
    }

    /// The Apple player said whether somebody is signed in. A signed out report only counts when nothing was known, as after a
    /// sign out: the player also gives one when it could not read a sign-in that is still there.
    pub fn set_apple_signed_in(&mut self, signed_in: bool) {
        if self.prefs.apple_signed_in != Some(signed_in)
            && (signed_in || self.prefs.apple_signed_in.is_none())
        {
            self.prefs.apple_signed_in = Some(signed_in);
            self.prefs_dirty = true;
        }
    }

    /// The preferences to write to disk, once per change. `None` when nothing
    /// changed since the last call.
    pub fn take_prefs_to_save(&mut self) -> Option<Preferences> {
        std::mem::take(&mut self.prefs_dirty).then(|| self.prefs.clone())
    }

    /// The newest whole document the page sent with `saveListenerData`, once. The shell keeps it and answers.
    pub fn take_listener_text(&mut self) -> Option<ListenerText> {
        self.listener.take()
    }

    /// Whether the page asked for the color themes since the last call. The shell answers with `Outbound::Themes`.
    pub fn take_themes_request(&mut self) -> bool {
        std::mem::take(&mut self.themes_asked)
    }

    /// Whether the listener asked for the themes folder since the last call.
    pub fn take_themes_folder(&mut self) -> bool {
        std::mem::take(&mut self.themes_folder_asked)
    }

    /// What the page asked of the theme gallery since the last call.
    pub fn take_gallery_asks(&mut self) -> Vec<GalleryAsk> {
        std::mem::take(&mut self.gallery_asked)
    }

    fn ask_gallery(&mut self, ask: GalleryAsk) -> Vec<Outbound> {
        self.gallery_asked.push(ask);
        Vec::new()
    }

    /// The authoritative settings the page renders. Both modes persist the two
    /// shell settings. Local scan state and folder labels come from the shell.
    pub fn settings_snapshot(&self) -> SettingsSnapshot {
        // Read from the system every time, so the page shows what Windows will really do.
        let startup = self
            .startup
            .as_ref()
            .and_then(|control| control.registered());
        let locked = LOCKED_SETTINGS
            .into_iter()
            .filter(|setting| {
                (startup.is_none() || *setting != LockedSetting::OpenAtStartup)
                    && (!self.discord_available || *setting != LockedSetting::Discord)
                    && (!self.update_check_enabled() || *setting != LockedSetting::AutoUpdate)
            })
            .collect();
        SettingsSnapshot {
            sound: self.sound_snapshot(),
            mode: if self.mode == HostMode::Local {
                LibMode::Local
            } else {
                LibMode::Demo
            },
            keep_in_tray: self.prefs.close_to_tray,
            media_keys: self.prefs.media_keys,
            resume: self.prefs.resume,
            open_at_startup: startup.unwrap_or(false),
            prefer_embedded: self.prefs.prefer_embedded_art,
            watch_folders: self.prefs.watch_folders,
            discord: self.discord_available && self.prefs.discord,
            discord_card: self.prefs.discord_card,
            online_lyrics: self.prefs.online_lyrics,
            spotify_library: self.prefs.spotify_library,
            soundcloud_home: self.prefs.soundcloud_home,
            soundcloud_home_hidden: self.prefs.soundcloud_home_hidden,
            apple_artist_look: self.artist_look_setting(),
            auto_update: self.update_check_enabled() && self.prefs.auto_update,
            volume: self.prefs.volume,
            muted: self.prefs.muted,
            locked,
            folders: self.roots.clone(),
            missing: self.missing_roots.clone(),
            scan: self.scan,
            library_rev: self.local.revision(),
            stream_quality: self.prefs.stream_quality,
            audio_output: self.audio_output(),
        }
    }

    /// True when Banana's own engine plays the audio, so the sound choices mean something.
    fn engine_shapes_sound(&self) -> bool {
        self.mode == HostMode::Local
            && self
                .local_engine
                .as_deref()
                .is_some_and(PlaybackEngine::shapes_sound)
    }

    /// True when one song can fade into the next. SoundCloud songs have a player each and blend without Banana's engine, so
    /// this also holds with no music folder and no Apple Music.
    fn songs_can_fade(&self) -> bool {
        self.engine_shapes_sound() || self.soundcloud.enabled
    }

    /// The streaming source that is playing now, whose audio never passes through Banana's engine.
    fn sound_lock(&self) -> Option<SoundLock> {
        if self.apple.active.is_some() {
            Some(SoundLock::Apple)
        } else if self.soundcloud.active.is_some() {
            Some(SoundLock::SoundCloud)
        } else if self.addons.active.is_some() {
            Some(SoundLock::Addon)
        } else {
            None
        }
    }

    fn sound_snapshot(&self) -> SoundSnapshot {
        let sound = &self.prefs.sound;
        let available = self.engine_shapes_sound();
        SoundSnapshot {
            available,
            fades: self.songs_can_fade(),
            lock: self.sound_lock(),
            eq_on: sound.eq_on,
            preset: sound.preset,
            steps: sound.curve(),
            custom: sound.custom,
            apple_eq: sound.apple_eq,
            normalization: sound.normalization,
            crossfade: sound.crossfade,
            crossfade_secs: sound.crossfade_secs,
            loudness: if available {
                self.local_engine
                    .as_deref()
                    .map(PlaybackEngine::loudness)
                    .unwrap_or_default()
            } else {
                Loudness::default()
            },
            bands: BAND_HZ,
        }
    }

    /// Hands the saved choices to the engine that plays local files.
    fn apply_sound(&mut self) {
        let sound = self.prefs.sound;
        if let Some(engine) = self.local_engine.as_deref_mut() {
            engine.set_sound(&sound);
        }
        self.sync_apple_equalizer();
    }

    /// The full screen player opened or closed. Opening starts afresh, so the first levels go out on the next tick;
    /// closing tells the page that none follow.
    fn watch_levels(&mut self, on: bool) -> Vec<Outbound> {
        self.watching_levels = on;
        self.levels_seen = None;
        if on {
            Vec::new()
        } else {
            vec![Outbound::AudioLevels(None)]
        }
    }

    fn set_sound(&mut self, change: SoundChange) -> Vec<Outbound> {
        // The choices only mean something for audio that passes through Banana's engine, so without it they are refused, not
        // stored. Crossfade is the exception, see `songs_can_fade`. The equalizer is set by ear, so it is also refused
        // while a source plays that it does not reach; the other choices count for the next song from the PC.
        let equalizer =
            change.eq_on.is_some() || change.preset.is_some() || change.custom.is_some();
        let out_of_reach = match self.sound_lock() {
            Some(SoundLock::Apple) => self.prefs.sound.apple_eq == AppleEqualizer::Off,
            lock => lock.is_some(),
        };
        let only_fades = !equalizer && change.apple_eq.is_none() && change.normalization.is_none();
        let reached = self.engine_shapes_sound() || (only_fades && self.songs_can_fade());
        if (equalizer && out_of_reach) || !reached {
            return vec![
                Outbound::Error {
                    code: IpcError::NotAllowed,
                },
                Outbound::Settings(self.settings_snapshot()),
            ];
        }
        let before = self.prefs.sound;
        let sound = &mut self.prefs.sound;
        if let Some(on) = change.eq_on {
            sound.eq_on = on;
        }
        if let Some(preset) = change.preset {
            sound.preset = preset;
        }
        if let Some(custom) = change.custom {
            sound.custom = clamp_steps(custom);
        }
        if let Some(on) = change.apple_eq {
            sound.apple_eq = if on {
                AppleEqualizer::On
            } else {
                AppleEqualizer::Off
            };
        }
        if let Some(mode) = change.normalization {
            sound.normalization = mode;
        }
        if let Some(on) = change.crossfade {
            sound.crossfade = on;
        }
        if let Some(secs) = change.crossfade_secs {
            sound.crossfade_secs = secs.clamp(CROSSFADE_MIN_SECS, CROSSFADE_MAX_SECS);
        }
        if self.prefs.sound != before {
            self.prefs_dirty = true;
            self.apply_sound();
        }
        vec![Outbound::Settings(self.settings_snapshot())]
    }

    fn audio_output(&self) -> Option<banana_ipc::settings::AudioOutputSnapshot> {
        let output = self.local_engine.as_ref()?.native_output()?;
        let path = output.path.filter(|path| {
            self.mode == HostMode::Local && self.session.is_visible_current(path.entry)
        });
        Some(banana_ipc::settings::AudioOutputSnapshot {
            selected: self.prefs.output_device.clone(),
            devices: output.devices,
            switch_failed: path.is_some() && output.switch_failed,
            path,
            quality: self.prefs.output_quality,
            web_fallback: self.web_fallback(),
        })
    }

    /// Saves one output choice for local files and hands the new set to the engine, which applies it while it plays.
    fn set_output_quality(
        &mut self,
        change: banana_ipc::settings::OutputQualityChange,
    ) -> Vec<Outbound> {
        let Some(engine) = &mut self.local_engine else {
            return vec![Outbound::Error {
                code: IpcError::NotAllowed,
            }];
        };
        if engine.native_output().is_none() {
            return vec![Outbound::Error {
                code: IpcError::NotAllowed,
            }];
        }
        let quality = change.applied_to(self.prefs.output_quality);
        if quality != self.prefs.output_quality {
            engine.set_output_quality(quality);
            self.prefs.output_quality = quality;
            self.prefs_dirty = true;
        }
        vec![Outbound::Settings(self.settings_snapshot())]
    }

    fn select_output_device(&mut self, device: Option<String>) -> Vec<Outbound> {
        let Some(engine) = &mut self.local_engine else {
            return vec![Outbound::Error {
                code: IpcError::NotAllowed,
            }];
        };
        let Some(output) = engine.native_output() else {
            return vec![Outbound::Error {
                code: IpcError::NotAllowed,
            }];
        };
        if device
            .as_ref()
            .is_some_and(|id| !output.devices.iter().any(|item| &item.id == id))
        {
            return vec![Outbound::Settings(self.settings_snapshot())];
        }
        if self.prefs.output_device != device {
            engine.select_output_device(device.clone());
            self.prefs.output_device = device;
            self.prefs_dirty = true;
        }
        // Also when the same device is picked again: a player that could not use it gets another try.
        self.refresh_web_output();
        vec![Outbound::Settings(self.settings_snapshot())]
    }

    fn set_setting(&mut self, key: SettingKey, value: bool) -> Vec<Outbound> {
        let slot = match key {
            SettingKey::KeepInTray => &mut self.prefs.close_to_tray,
            SettingKey::MediaKeys => &mut self.prefs.media_keys,
            SettingKey::Resume => &mut self.prefs.resume,
            SettingKey::OpenAtStartup => return self.set_open_at_startup(value),
            SettingKey::PreferEmbedded => &mut self.prefs.prefer_embedded_art,
            SettingKey::WatchFolders => &mut self.prefs.watch_folders,
            SettingKey::OnlineLyrics => &mut self.prefs.online_lyrics,
            SettingKey::SpotifyLibrary => &mut self.prefs.spotify_library,
            SettingKey::SoundcloudHome => &mut self.prefs.soundcloud_home,
            SettingKey::SoundcloudHomeHidden => &mut self.prefs.soundcloud_home_hidden,
            SettingKey::AppleArtistLook => return self.set_artist_look(value),
            SettingKey::AutoUpdate => {
                if !self.update_check_enabled() {
                    return vec![Outbound::Settings(self.settings_snapshot())];
                }
                &mut self.prefs.auto_update
            }
            SettingKey::Discord => {
                if !self.discord_available {
                    return vec![Outbound::Settings(self.settings_snapshot())];
                }
                &mut self.prefs.discord
            }
        };
        if *slot != value {
            *slot = value;
            self.prefs_dirty = true;
            if key == SettingKey::Resume && !value {
                self.pending_resume = None;
                self.resume_baseline = None;
                self.clear_resume = true;
            }
            // The artwork of the library already scanned is chosen by the scan, so a change reads the folders again.
            if key == SettingKey::PreferEmbedded && self.mode == HostMode::Local {
                self.shell_requests.push(ShellRequest::RescanArtwork);
            }
        }
        let mut outbound = vec![Outbound::Settings(self.settings_snapshot())];
        if key == SettingKey::OnlineLyrics {
            outbound.extend(self.online_lyrics_switched());
        }
        outbound
    }

    fn set_discord_card(
        &mut self,
        change: banana_ipc::settings::DiscordCardChange,
    ) -> Vec<Outbound> {
        let card = change.applied_to(self.prefs.discord_card);
        if self.discord_available && card != self.prefs.discord_card {
            self.prefs.discord_card = card;
            self.prefs_dirty = true;
        }
        vec![Outbound::Settings(self.settings_snapshot())]
    }

    /// Saves how good streamed songs are. Apple's player hears of it here; the shell reads the Spotify add-on's part from the
    /// preferences. The song playing now stays as it is.
    fn set_stream_quality(
        &mut self,
        change: banana_ipc::settings::StreamQualityChange,
    ) -> Vec<Outbound> {
        let quality = change.applied_to(self.prefs.stream_quality);
        if quality != self.prefs.stream_quality {
            self.prefs.stream_quality = quality;
            self.prefs_dirty = true;
            self.sync_apple_quality();
        }
        vec![Outbound::Settings(self.settings_snapshot())]
    }

    /// The one place Banana's sign-in entry is written, and only because the page's switch asked. Without a control that can
    /// say what Windows does, nothing is written and the setting stays locked. The answer is the real state afterwards, with a
    /// save failure when the system refused.
    fn set_open_at_startup(&mut self, value: bool) -> Vec<Outbound> {
        let refused = match self.startup.as_mut() {
            Some(control) if control.registered().is_some() => control.set(value).is_err(),
            _ => false,
        };
        let mut out = vec![Outbound::Settings(self.settings_snapshot())];
        if refused {
            out.push(Outbound::SettingsSaveFailed);
        }
        out
    }

    /// Log lines since the last call: names only, never payloads.
    pub fn drain_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// Decodes one frame (length prefix plus JSON body) from `sender`'s channel.
    pub fn handle(&mut self, sender: Sender, frame: &[u8]) -> Vec<Outbound> {
        match banana_ipc::decode(frame, sender) {
            Ok((id, message)) => self.relay_with_id(id, message),
            Err(code) => {
                let mut outbound = vec![Outbound::Error { code }];
                self.local.drain_pages(&mut outbound);
                outbound
            }
        }
    }

    /// Relays a decoded message that has no envelope id. Search results carry
    /// `query_id` 0; use `relay_with_id` when the id is known.
    pub fn relay(&mut self, message: Inbound) -> Vec<Outbound> {
        self.relay_with_id(0, message)
    }

    pub fn relay_with_id(&mut self, id: u32, message: Inbound) -> Vec<Outbound> {
        let mut outbound = self.route(id, message);
        self.local.drain_pages(&mut outbound);
        outbound
    }

    /// When to call [`Router::library_pages`], while pages of the library the page asked for still wait. Every answer and
    /// tick takes some along too, but a big library would need seconds that way.
    pub fn library_wake(&self, now: Instant) -> Option<Instant> {
        self.local.has_pages().then(|| now + LIBRARY_PAGE_PACE)
    }

    /// The next pages of the library, in order.
    pub fn library_pages(&mut self) -> Vec<Outbound> {
        let mut outbound = Vec::new();
        self.local.drain_pages(&mut outbound);
        outbound
    }

    fn route(&mut self, id: u32, message: Inbound) -> Vec<Outbound> {
        if matches!(
            &message,
            Inbound::Command(
                Command::PlayNow { .. }
                    | Command::StartCollection { .. }
                    | Command::StartList { .. }
                    | Command::ClearQueue
            ) | Inbound::AppleSignOut
        ) {
            self.cancel_artist_play();
        }
        if let Some(outbound) = self.apple_inbound(id, &message) {
            return outbound;
        }
        if let Some(outbound) = self.artist_look_inbound(id, &message) {
            return outbound;
        }
        let embedded = matches!(self.mode, HostMode::Demo | HostMode::Local);
        let (input, needs_snapshot) = match message {
            Inbound::Command(command) => {
                // A drag of the volume or the seek bar sends up to 25 of these a second. None of them changes the queue,
                // and a step of the seek bar has its own `Position`.
                let dragged = matches!(
                    command,
                    Command::SetVolume { .. } | Command::SeekPreview { .. }
                );
                match self.prepare(command) {
                    Ok(command) => (Input::Command(command), !dragged),
                    Err(code) => return vec![Outbound::Error { code }],
                }
            }
            Inbound::PlayerReport(report)
                if self.mode != HostMode::Local
                    && self.soundcloud.active.is_none()
                    && self.addons.active.is_none() =>
            {
                (Input::Player(report), false)
            }
            Inbound::SignOut => {
                self.soundcloud.invalidate_links();
                (Input::Account(AccountEvent::SignedOut), true)
            }
            Inbound::AddSoundCloudLink(permalink, placement)
                if embedded && self.soundcloud.enabled =>
            {
                return self
                    .queue_listed_link(&permalink, placement)
                    .unwrap_or_else(|| self.soundcloud.request_link(permalink, placement));
            }
            Inbound::SoundCloudCover { link } if embedded => {
                return self.want_soundcloud_row_cover(link);
            }
            Inbound::Activate => {
                let mut outbound = vec![self.snapshot_message(self.session.snapshot())];
                // A page that has just loaded missed every status sent before, and a refused helper sends no second one.
                outbound.extend(self.apple_status());
                outbound.extend(self.queue_art_messages());
                return outbound;
            }
            Inbound::Quit => {
                self.quit = true;
                return Vec::new();
            }
            Inbound::WindowClosed => return Vec::new(),
            Inbound::RequestLibrary => {
                return vec![match self.mode {
                    HostMode::Demo => Outbound::Library(
                        self.demo.as_ref().expect("Demo fixtures").library.clone(),
                    ),
                    HostMode::Local => self
                        .local
                        .request_library()
                        .unwrap_or_else(|code| Outbound::Error { code }),
                    HostMode::HeadlessTest | HostMode::Live => Outbound::Error {
                        code: IpcError::NotAllowed,
                    },
                }];
            }
            Inbound::SaveListenerData(part) => {
                let save = part.save;
                let state = match self.listener.add(part) {
                    Ok(()) => return Vec::new(),
                    Err(listener::PartError::Gap) => ListenerSave::Resend,
                    Err(listener::PartError::TooLarge) => ListenerSave::TooLarge,
                };
                return vec![Outbound::ListenerSaved { save, state }];
            }
            Inbound::RequestPlaylistGenre(key) => return vec![self.playlist_genre_reply(key)],
            Inbound::SetPlaylistGenre { key, genre } => {
                if self.prefs.set_playlist_genre(key.clone(), genre) {
                    self.prefs_dirty = true;
                }
                return vec![self.playlist_genre_reply(key)];
            }
            Inbound::RequestLyricsOffset(key) => return vec![self.lyrics_offset_reply(key)],
            Inbound::SetLyricsOffset { key, ms } => {
                if self.prefs.set_lyrics_offset(key.clone(), ms) {
                    self.prefs_dirty = true;
                }
                return vec![self.lyrics_offset_reply(key)];
            }
            Inbound::RequestSettings => {
                if let Some(engine) = &mut self.local_engine {
                    engine.refresh_output_devices();
                }
                self.refresh_web_output();
                let mut outbound = vec![Outbound::Settings(self.settings_snapshot())];
                outbound.extend(self.apple_status());
                outbound.extend(self.apple_browse_state());
                outbound.extend(self.update_status_if_enabled());
                outbound.extend(self.queue_art_messages());
                if self.addons.enabled {
                    self.addons.requests.push(AddonRequest::Refresh);
                }
                return outbound;
            }
            Inbound::ProviderSearch { source, query } if self.addons.enabled => {
                self.addons.requests.push(AddonRequest::Search {
                    query_id: id,
                    source,
                    query,
                });
                return Vec::new();
            }
            Inbound::ProviderSearchCatalog { source, query } if self.addons.enabled => {
                self.addons.requests.push(AddonRequest::SearchCatalog {
                    query_id: id,
                    source,
                    query,
                });
                return Vec::new();
            }
            Inbound::ProviderLookup { source, target } if self.addons.enabled => {
                if let Some(track) = self.addons.named_song(&source, &target) {
                    return vec![Outbound::ProviderLookup {
                        source,
                        query_id: id,
                        track: Some(track),
                        problem: None,
                    }];
                }
                self.addons.requests.push(AddonRequest::Lookup {
                    query_id: id,
                    source,
                    target,
                });
                return Vec::new();
            }
            Inbound::ProviderArtist {
                source,
                target,
                shelf,
            } if self.addons.enabled => {
                self.addons.requests.push(AddonRequest::Artist {
                    query_id: id,
                    source,
                    target,
                    shelf,
                });
                return Vec::new();
            }
            // A Spotify playlist is part of the account's library: while the listener does not let Banana show it, neither the
            // playlist nor its songs are asked for.
            Inbound::ProviderCollection { source, target, .. }
                if self.addons.enabled && self.spotify_playlist_held(&source, &target) =>
            {
                return vec![Outbound::ProviderCollection {
                    source,
                    query_id: id,
                    collection: None,
                    tracks: Vec::new(),
                    credits: Vec::new(),
                    dates: Vec::new(),
                    failed: true,
                    problem: Some(BrowseProblem::Off),
                }];
            }
            Inbound::ProviderArtistTracks { source, target, .. }
                if self.addons.enabled && self.spotify_playlist_held(&source, &target) =>
            {
                return vec![Outbound::ProviderArtistTracks {
                    source,
                    query_id: id,
                    tracks: Vec::new(),
                    dates: Vec::new(),
                    next: None,
                    partial: false,
                    failed: true,
                    problem: Some(BrowseProblem::Off),
                }];
            }
            Inbound::ProviderCollection {
                source,
                target,
                cover_only,
            } if self.addons.enabled => {
                self.addons.requests.push(AddonRequest::Collection {
                    query_id: id,
                    source,
                    target,
                    cover_only,
                });
                return Vec::new();
            }
            Inbound::ProviderRelated { source, target } if self.addons.enabled => {
                self.addons.requests.push(AddonRequest::Related {
                    query_id: id,
                    source,
                    target,
                });
                return Vec::new();
            }
            Inbound::ProviderArtistTracks {
                source,
                target,
                cursor,
            } if self.addons.enabled => {
                self.addons.requests.push(AddonRequest::ArtistTracks {
                    query_id: id,
                    source,
                    target,
                    cursor,
                });
                return Vec::new();
            }
            // The Spotify library is read only while the listener lets Banana show it.
            Inbound::ProviderLibrary { source, list, .. }
                if self.addons.enabled && source == "spotify" && !self.prefs.spotify_library =>
            {
                return vec![Outbound::ProviderLibrary {
                    source,
                    query_id: id,
                    list,
                    tracks: Vec::new(),
                    credits: Vec::new(),
                    collections: Vec::new(),
                    artists: Vec::new(),
                    next: None,
                    partial: false,
                    failed: true,
                    problem: Some(BrowseProblem::Off),
                }];
            }
            Inbound::ProviderLibrary {
                source,
                list,
                cursor,
            } if self.addons.enabled => {
                self.addons.requests.push(AddonRequest::Library {
                    query_id: id,
                    source,
                    list,
                    cursor,
                });
                return Vec::new();
            }
            // SoundCloud's Home shelves are asked for only while the listener has it shown there.
            Inbound::ProviderHome { source, shelf }
                if self.addons.enabled && source == "soundcloud" && !self.prefs.soundcloud_home =>
            {
                return vec![Outbound::ProviderHome {
                    source,
                    query_id: id,
                    shelf,
                    tracks: Vec::new(),
                    rows: Vec::new(),
                    failed: true,
                    problem: Some(BrowseProblem::Off),
                }];
            }
            Inbound::ProviderHome { source, shelf } if self.addons.enabled => {
                self.addons.requests.push(AddonRequest::Home {
                    query_id: id,
                    source,
                    shelf,
                });
                return Vec::new();
            }
            Inbound::SetAddonEnabled { id, enabled } if self.addons.enabled => {
                self.addons
                    .requests
                    .push(AddonRequest::SetEnabled { id, enabled });
                return Vec::new();
            }
            Inbound::InstallAddon { id } if self.addons.enabled => {
                self.addons.requests.push(AddonRequest::Install { id });
                return Vec::new();
            }
            Inbound::UninstallAddon { id } if self.addons.enabled => {
                self.addons.requests.push(AddonRequest::Uninstall { id });
                return Vec::new();
            }
            Inbound::AddonAccount { id, sign_in } if self.addons.enabled => {
                // Connecting Spotify lets Banana show its library, and Disconnect takes that back.
                let spotify = id == SPOTIFY_ADDON_ID && self.prefs.spotify_library != sign_in;
                self.addons
                    .requests
                    .push(AddonRequest::Account { id, sign_in });
                if spotify {
                    self.prefs.spotify_library = sign_in;
                    self.prefs_dirty = true;
                    return vec![Outbound::Settings(self.settings_snapshot())];
                }
                return Vec::new();
            }
            Inbound::OpenAddonSignIn { id, auto } if self.addons.enabled => {
                self.addons
                    .requests
                    .push(AddonRequest::OpenSignIn { id, auto });
                return Vec::new();
            }
            Inbound::CheckAddonUpdates if self.addons.enabled => {
                self.addons.requests.push(AddonRequest::CheckUpdates);
                return Vec::new();
            }
            Inbound::Soloist(op) if self.addons.enabled => {
                self.addons.soloist.push(op);
                return Vec::new();
            }
            Inbound::CheckForUpdate => return self.check_for_update(),
            Inbound::DismissUpdate => return self.dismiss_update(),
            Inbound::OpenReleasePage => return self.open_release_page(),
            Inbound::InstallUpdate => return self.install_update(),
            Inbound::SelectOutputDevice(device) => return self.select_output_device(device),
            Inbound::SetOutputQuality(change) => return self.set_output_quality(change),
            Inbound::SetDiscordCard(change) => return self.set_discord_card(change),
            Inbound::SetStreamQuality(change) => return self.set_stream_quality(change),
            Inbound::SetSetting { key, value } => return self.set_setting(key, value),
            Inbound::SetSound(change) => return self.set_sound(change),
            // The desktop shell consumes this for its native frame before the host sees it; a direct host caller keeps
            // it as a harmless no-op because the host owns no window chrome.
            Inbound::WindowTheme { .. } | Inbound::WindowMode { .. } => return Vec::new(),
            Inbound::WatchLevels { on } => return self.watch_levels(on),
            Inbound::RequestLyrics { entry } => return self.request_lyrics(entry),
            Inbound::RequestThemes => {
                self.themes_asked = true;
                return Vec::new();
            }
            Inbound::OpenThemesFolder => {
                self.themes_folder_asked = true;
                return Vec::new();
            }
            Inbound::RequestThemeGallery => return self.ask_gallery(GalleryAsk::Open),
            Inbound::InstallTheme { id } => return self.ask_gallery(GalleryAsk::Install(id)),
            Inbound::RemoveTheme { id } => return self.ask_gallery(GalleryAsk::Remove(id)),
            Inbound::AddFolder if embedded => return self.queue_shell(ShellRequest::PickFolder),
            Inbound::RemoveFolder { index } if embedded => {
                if usize::from(index) >= self.roots.len() {
                    return vec![Outbound::Error {
                        code: IpcError::Bounds,
                    }];
                }
                return self.queue_shell(ShellRequest::RemoveRoot(index));
            }
            Inbound::Rescan if embedded => return self.queue_shell(ShellRequest::Rescan),
            Inbound::ClearArtCache if embedded => {
                return self.queue_shell(ShellRequest::ClearArtCache);
            }
            Inbound::Search { query } if embedded => return vec![self.search(id, &query)],
            Inbound::LyricsSearch { query } if embedded => {
                self.lyrics_search = Some((id, query));
                return Vec::new();
            }
            Inbound::TrayAction(action) if embedded => match action {
                TrayActionWire::PlayPause => (Input::Command(Command::TogglePlay), true),
                TrayActionWire::Next => (Input::Command(Command::Next), true),
                TrayActionWire::Previous => (Input::Command(Command::Previous), true),
                TrayActionWire::ToggleShuffle => {
                    let QueueSnapshot::Open { shuffle, .. } = self.session.snapshot() else {
                        return Vec::new();
                    };
                    (Input::Command(Command::SetShuffle { on: !shuffle }), true)
                }
                // The same cycle as the player bar's Repeat button, from the core's current mode.
                TrayActionWire::CycleRepeat => {
                    let QueueSnapshot::Open { repeat, .. } = self.session.snapshot() else {
                        return Vec::new();
                    };
                    let mode = match repeat {
                        RepeatMode::Off => RepeatMode::All,
                        RepeatMode::All => RepeatMode::One,
                        RepeatMode::One => RepeatMode::Off,
                    };
                    (Input::Command(Command::SetRepeat { mode }), true)
                }
                TrayActionWire::ShowWindow => {
                    return vec![self.snapshot_message(self.session.snapshot())];
                }
                TrayActionWire::Quit => {
                    self.quit = true;
                    return Vec::new();
                }
            },
            Inbound::Search { .. }
            | Inbound::LyricsSearch { .. }
            | Inbound::AddSoundCloudLink(..)
            | Inbound::SoundCloudCover { .. }
            | Inbound::AddFolder
            | Inbound::RemoveFolder { .. }
            | Inbound::Rescan
            | Inbound::ClearArtCache
            | Inbound::PlayerReport(_)
            | Inbound::Authorized { .. }
            | Inbound::AuthFailed { .. }
            | Inbound::RequestDiagnostics
            | Inbound::TrayAction(_)
            | Inbound::AppleSignIn { .. }
            | Inbound::AppleSignOut
            | Inbound::AppleRetry
            | Inbound::AppleSearch { .. }
            | Inbound::AppleArtist { .. }
            | Inbound::AppleArtistPlay { .. }
            | Inbound::AppleArtistMotion { .. }
            | Inbound::ArtistLook(_)
            | Inbound::ArtistLookMotion { .. }
            | Inbound::AppleMix { .. }
            | Inbound::AppleStation { .. }
            | Inbound::AppleFavorite { .. }
            | Inbound::AppleLibraryWrite(_)
            | Inbound::AppleBrowse(_)
            | Inbound::AppleHiResArt { .. }
            | Inbound::AppleArtDemand(_)
            | Inbound::AppleArtMiss(_)
            | Inbound::ProviderSearch { .. }
            | Inbound::ProviderSearchCatalog { .. }
            | Inbound::ProviderLookup { .. }
            | Inbound::ProviderArtist { .. }
            | Inbound::ProviderCollection { .. }
            | Inbound::ProviderArtistTracks { .. }
            | Inbound::ProviderRelated { .. }
            | Inbound::ProviderLibrary { .. }
            | Inbound::ProviderHome { .. }
            | Inbound::SetAddonEnabled { .. }
            | Inbound::InstallAddon { .. }
            | Inbound::UninstallAddon { .. }
            | Inbound::AddonAccount { .. }
            | Inbound::OpenAddonSignIn { .. }
            | Inbound::CheckAddonUpdates
            | Inbound::Soloist(_) => {
                return vec![Outbound::Error {
                    code: IpcError::NotAllowed,
                }];
            }
        };

        let reply_with_settings =
            embedded && matches!(&input, Input::Command(Command::SetVolume { .. }));
        let (mut outbound, sent_snapshot) = self.apply(input);
        if needs_snapshot && !sent_snapshot {
            outbound.push(self.snapshot_message(self.session.snapshot()));
        }
        if reply_with_settings {
            outbound.push(Outbound::Settings(self.settings_snapshot()));
        }
        outbound
    }

    fn queue_shell(&mut self, request: ShellRequest) -> Vec<Outbound> {
        self.shell_requests.push(request);
        Vec::new()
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
            if self.mode == HostMode::Demo {
                demo.engine
                    .advance(u32::try_from(elapsed).expect("capped at DEMO_TICK_CAP_MS"));
                outbound = self.pump(Vec::new());
            }
        }
        outbound.extend(self.apply(Input::Tick { now_ms }).0);
        self.tick_listen(now_ms);
        outbound.extend(self.soundcloud_covers());
        self.tick_online_lyrics();
        let audio_output = self.audio_output();
        if audio_output != self.last_audio_output {
            self.last_audio_output = audio_output;
            outbound.push(Outbound::Settings(self.settings_snapshot()));
        }
        self.local.drain_pages(&mut outbound);
        // The page shows where the loudness of the song playing comes from, and whether a
        // streaming source has locked the sound choices. Tell it when either changes.
        let seen = (self.sound_lock(), self.sound_snapshot().loudness);
        if seen != self.sound_seen {
            self.sound_seen = seen;
            outbound.push(Outbound::Settings(self.settings_snapshot()));
        }
        // The full screen player moves with how loud a local song is, while it is open. Only Banana's own engine hears
        // its audio.
        let levels = match self.mode {
            HostMode::Local if self.watching_levels => self
                .local_engine
                .as_deref()
                .and_then(|engine| engine.levels()),
            _ => None,
        };
        if levels != self.levels_seen {
            self.levels_seen = levels;
            outbound.push(Outbound::AudioLevels(levels));
        }
        outbound
    }

    /// While `on`, two songs of different services never blend: during Listen together each listener hears one service at a
    /// time. Songs of one service keep their crossfade.
    pub fn one_service_at_a_time(&mut self, on: bool) {
        self.stream_fade.set_one_service(on);
    }

    /// Moves the fades between songs on to `now_ms`, and starts a blend into the next song when its time has come. The shell
    /// calls it after every message and tick, before it takes the commands for the players.
    pub fn advance_stream_fade(&mut self, now_ms: u64) -> Vec<Outbound> {
        let length = if self.songs_can_fade() {
            self.prefs.sound.crossfade_ms()
        } else {
            0
        };
        let mut outbound = Vec::new();
        let next = self
            .session
            .follower()
            .filter(|next| self.has_player(&next.track.identity))
            .map(Next::from);
        if let Some(link) = self.stream_fade.prepare(now_ms, length, next.as_ref()) {
            self.soundcloud.lead.push(SoundCloudFade::Prepare(link));
        }
        if let Some(ahead) = self.stream_fade.prepare_apple(now_ms, next.as_ref()) {
            self.apple.requests.push(AppleRequest::PrepareNext(ahead));
        }
        if let Some(blend) = self.stream_fade.begin(now_ms, length, next.as_ref()) {
            outbound = self.blend(blend);
        }
        let step = self
            .stream_fade
            .advance(now_ms, length, self.session.continues());
        match step.stop {
            Some(Service::Pc) => {
                if let Some(command) = self.held.pc.take() {
                    self.apply_base_command(&command);
                }
            }
            Some(Service::Apple) => self.apple.requests.extend(self.held.apple.take()),
            Some(Service::SoundCloud) => self.soundcloud.fade.push(SoundCloudFade::TailEnd),
            None => {}
        }
        for (service, gain) in [Service::Pc, Service::Apple, Service::SoundCloud]
            .into_iter()
            .zip(step.gains)
        {
            if let Some(gain) = gain {
                let gain = self.gain(service, gain);
                self.soundcloud.fade.extend(gain);
            }
        }
        if let Some(gain) = step.soundcloud_tail {
            self.soundcloud.fade.push(SoundCloudFade::TailGain(gain));
        }
        if let Some(entry) = step.mixed {
            let report = PlayerReport::Crossfade {
                entry,
                duration_ms: 0,
            };
            outbound.extend(self.apply(Input::Player(report)).0);
        }
        if self.soundcloud.enabled && self.soundcloud.fade_ms != Some(length) {
            self.soundcloud.fade_ms = Some(length);
            let ahead = stream_fade::prepare_ahead_ms(length);
            self.soundcloud
                .lead
                .push(SoundCloudFade::PrepareAhead(ahead));
        }
        outbound
    }

    /// The song can play here, so a blend may move on to it early.
    fn has_player(&self, song: &TrackIdentity) -> bool {
        match song {
            TrackIdentity::SoundCloud(_) => self.soundcloud.enabled,
            TrackIdentity::Catalog(_) => self.apple.enabled,
            _ => true,
        }
    }

    /// Moves the queue on to the next song now. The song before keeps its player as the tail.
    fn blend(&mut self, blend: Blend) -> Vec<Outbound> {
        if blend.from == Service::SoundCloud {
            self.soundcloud.lead.push(SoundCloudFade::Tail);
        }
        let silent = self.gain(blend.to, 0);
        self.soundcloud.lead.extend(silent);
        let mut outbound = Vec::new();
        // The same two reports the engine gives when it mixes two songs from this PC.
        for report in [
            PlayerReport::Crossfade {
                entry: blend.next,
                duration_ms: blend.length_ms,
            },
            PlayerReport::Started { entry: blend.next },
        ] {
            outbound.extend(self.apply(Input::Player(report)).0);
        }
        outbound
    }

    /// Gives a player its share of the volume. SoundCloud's is returned, because its place among the commands matters.
    fn gain(&mut self, service: Service, gain: u16) -> Option<SoundCloudFade> {
        match service {
            Service::Pc => {
                if let Some(engine) = self.active_engine() {
                    engine.set_gain(gain);
                }
                None
            }
            Service::Apple => {
                if self.apple.enabled {
                    self.apple.requests.push(AppleRequest::Gain(gain));
                }
                None
            }
            Service::SoundCloud => self
                .soundcloud
                .enabled
                .then_some(SoundCloudFade::Gain(gain)),
        }
    }

    /// While a song from the Apple player is the tail, the window that would stop that player waits until the fade is over.
    /// When a song for the same player comes first, the stop goes out in front of it: that song may be the tail itself, which
    /// the player would otherwise take for the one it already plays, and not start again.
    fn hold_apple(&mut self) {
        let tail = self.stream_fade.tail() == Some(Service::Apple);
        let held = &mut self.held.apple;
        for request in std::mem::take(&mut self.apple.requests) {
            if let AppleRequest::Player(PlayerCommand::LoadWindow(window)) = &request {
                // Only the newest stop counts, whether it waits or goes out.
                let stop = held.take();
                if window.current.is_some() {
                    self.apple.requests.extend(stop);
                } else if tail {
                    *held = Some(request);
                    continue;
                }
            }
            self.apple.requests.push(request);
        }
    }

    /// True while a streaming song fades, so [`Router::advance_stream_fade`] is due every [`FADE_STEP_MS`].
    pub fn stream_fading(&self) -> bool {
        self.stream_fade.moving()
    }

    /// Wipe completions since the last call, for the app to coordinate.
    pub fn take_wiped(&mut self) -> Vec<WipeReason> {
        std::mem::take(&mut self.wiped)
    }

    /// UI metadata never assigns a core lane position, and Demo fills
    /// collections from its library or catalog because the decoder leaves them empty.
    fn prepare(&mut self, command: Command) -> Result<Command, IpcError> {
        Ok(match command {
            Command::QueueSoundCloud { .. } | Command::QueueSoundCloudPlaylist { .. } => {
                return Err(IpcError::NotAllowed);
            }
            Command::PlayNow { track, .. } => Command::PlayNow {
                track: self.prepare_track(track)?,
                origin: Origin::Pick,
            },
            Command::PlayNext { track } => Command::PlayNext {
                track: self.prepare_track(track)?,
            },
            Command::PlayNextRun { track, join } => Command::PlayNextRun {
                track: self.prepare_track(track)?,
                join,
            },
            Command::AppendAutoplay { track, related } => Command::AppendAutoplay {
                track: self.prepare_track(track)?,
                related,
            },
            Command::AppendArtistTrack { track } => {
                if !self.apple.enabled || !matches!(&track.identity, TrackIdentity::Catalog(_)) {
                    return Err(IpcError::NotAllowed);
                }
                Command::AppendArtistTrack {
                    track: self.prepare_track(track)?,
                }
            }
            Command::InsertBefore { tracks, before } => Command::InsertBefore {
                tracks: tracks
                    .into_iter()
                    .map(|track| self.prepare_track(track))
                    .collect::<Result<_, _>>()?,
                before,
            },
            Command::AddToEnd { track } => Command::AddToEnd {
                track: self.prepare_track(track)?,
            },
            Command::StartList {
                list,
                source,
                tracks,
                picked,
            } => Command::StartList {
                list,
                source,
                tracks: self.prepare_list(tracks)?,
                picked,
            },
            Command::ExtendList {
                list,
                tracks,
                earlier,
            } => Command::ExtendList {
                list,
                tracks: self.prepare_list(tracks)?,
                earlier,
            },
            Command::StartCollection {
                source,
                start_at,
                picked,
                ..
            } if self.mode == HostMode::Local => {
                let (tracks, start_at) = self
                    .local
                    .collection(&source, start_at)
                    .map_err(|_| IpcError::Bounds)?;
                if start_at as usize >= tracks.len() {
                    return Err(IpcError::Bounds);
                }
                Command::StartCollection {
                    source,
                    tracks,
                    start_at,
                    picked,
                }
            }
            Command::StartCollection {
                source,
                start_at,
                picked,
                ..
            } if self.mode == HostMode::Demo => {
                let tracks = self.collection(&source).map_err(|error| {
                    self.log
                        .push(format!("catalog error on collection: {error:?}"));
                    IpcError::NotAllowed
                })?;
                Command::StartCollection {
                    source,
                    tracks,
                    start_at,
                    picked,
                }
            }
            command => command,
        })
    }

    /// The songs of a page list that can be queued. One that cannot, such as a file removed since the page was drawn, is left
    /// out; a list with none is refused.
    fn prepare_list(&self, tracks: Vec<TrackMeta>) -> Result<Vec<TrackMeta>, IpcError> {
        let mut refused = IpcError::Bounds;
        let known: Vec<_> = tracks
            .into_iter()
            .filter_map(|track| {
                self.prepare_track(track)
                    .map_err(|error| refused = error)
                    .ok()
            })
            .collect();
        if known.is_empty() {
            return Err(refused);
        }
        Ok(known)
    }

    fn prepare_track(&self, track: TrackMeta) -> Result<TrackMeta, IpcError> {
        if let TrackIdentity::SoundCloud(_) = &track.identity
            && !self.soundcloud.enabled
        {
            return Err(IpcError::NotAllowed);
        }
        if matches!(
            track.identity,
            TrackIdentity::Addon(_) | TrackIdentity::SoundCloud(_)
        ) {
            // Never the page's metadata: only what an add-on's answer gave the router. For a SoundCloud song that is also
            // the credit it plays with.
            return self
                .addons
                .allowed_track(&track.identity)
                .cloned()
                .ok_or(IpcError::NotAllowed);
        }
        if self.apple.enabled
            && matches!(
                track.identity,
                TrackIdentity::Catalog(_) | TrackIdentity::LibraryUpload(_)
            )
        {
            // Never the page's metadata: only what Apple search or lookup results gave the router.
            return self
                .allowed_apple_track(&track.identity)
                .filter(|_| !self.session.apple_set_aside())
                .cloned()
                .ok_or(IpcError::NotAllowed);
        }
        match (&track.identity, self.mode) {
            (TrackIdentity::Local(id), HostMode::Local) => {
                self.local.track(id).cloned().ok_or(IpcError::Bounds)
            }
            (TrackIdentity::Local(_), HostMode::Demo) | (_, HostMode::Local) => {
                Err(IpcError::NotAllowed)
            }
            _ => Ok(track),
        }
    }

    fn search(&mut self, id: u32, query: &str) -> Outbound {
        if query.len() > MAX_QUERY_BYTES {
            return Outbound::Error {
                code: IpcError::Bounds,
            };
        }
        if self.mode == HostMode::Local {
            return self.local.search(id, query);
        }
        let demo = self.demo.as_ref().expect("search runs in Demo or Local");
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

    fn snapshot_message(&self, mut snapshot: QueueSnapshot) -> Outbound {
        self.apple_art(&mut snapshot);
        self.addons.soundcloud_art(&mut snapshot);
        if self.mode == HostMode::Local || self.soundcloud.enabled {
            local::snapshot(snapshot)
        } else {
            Outbound::Snapshot(snapshot)
        }
    }

    /// Runs one input and maps its effects. The flag says a snapshot was sent.
    fn apply(&mut self, input: Input) -> (Vec<Outbound>, bool) {
        let mut outbound = Vec::new();
        let mut sent_snapshot = false;
        let mut players = Vec::new();
        self.map_effects(input, &mut outbound, &mut sent_snapshot, &mut players);
        if matches!(self.mode, HostMode::Demo | HostMode::Local) {
            for message in self.pump(players) {
                sent_snapshot |= matches!(message, Outbound::Snapshot(_));
                outbound.push(message);
            }
        }
        (outbound, sent_snapshot)
    }

    /// Feeds one input to the session. Player commands go out as
    /// `Outbound::Player` in external modes and to the engine in Demo or Local.
    fn map_effects(
        &mut self,
        input: Input,
        outbound: &mut Vec<Outbound>,
        sent_snapshot: &mut bool,
        players: &mut Vec<PlayerCommand>,
    ) {
        let embedded = matches!(self.mode, HostMode::Demo | HostMode::Local);
        self.soundcloud.note_input(&input);
        if let Input::Player(report) = &input {
            let current = matches!(report, PlayerReport::Ended { entry } if self.session.is_visible_current(*entry));
            if current {
                self.listen_song_ended();
            }
            self.stream_fade
                .report(report, current, self.session.continues());
        }
        // Clearing the queue also clears what was saved, and what was still waiting to come back.
        if self.mode == HostMode::Local
            && let Input::Command(command @ Command::ClearQueue) = &input
            && self.session.validate(command).is_ok()
        {
            self.pending_resume = None;
            self.resume_baseline = None;
            self.clear_resume = true;
        }
        let position_report = matches!(input, Input::Player(PlayerReport::Position { .. }));
        // A word from the player about where its song is, or a seek: either dates the song's place again.
        let placed = matches!(
            input,
            Input::Player(
                PlayerReport::Position { .. }
                    | PlayerReport::Paused { .. }
                    | PlayerReport::PausedElsewhere { .. }
            ) | Input::Command(Command::SeekCommit { .. })
        );
        for effect in self.session.handle(input) {
            match &effect {
                Effect::Player(PlayerCommand::SetVolume { percent, muted })
                    if embedded && (self.prefs.volume, self.prefs.muted) != (*percent, *muted) =>
                {
                    self.prefs.volume = *percent;
                    self.prefs.muted = *muted;
                    self.prefs_dirty = true;
                }
                _ => {}
            }
            outbound.push(match effect {
                Effect::State(snapshot) => {
                    *sent_snapshot = true;
                    self.snapshot_message(snapshot)
                }
                Effect::Position { entry, position_ms } => Outbound::Position {
                    entry,
                    position_ms,
                    age_ms: if position_report {
                        self.report_age_ms(entry, position_ms)
                    } else {
                        0
                    },
                },
                Effect::Player(command) if embedded => {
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
        self.note_heard(placed);
        // Whatever the user started first wins: the saved queue is dropped and never put on top of it.
        if self.pending_resume.is_some() && self.session.has_queue() {
            self.pending_resume = None;
        }
    }

    /// True while an add-on, SoundCloud or Apple Music has the current song, not the local engine.
    fn other_player(&self) -> bool {
        self.soundcloud.active.is_some()
            || self.apple.active.is_some()
            || self.addons.active.is_some()
    }

    /// Dates what the other player last said. Such a player gives no playhead of its own, and listen together needs to know
    /// where its song is: a host sends it to the guest, and a guest compares it with the host's. A song that is asked to
    /// play but hasn't started, or whose sound stands still, has no place yet: a guest waits for it instead of taking it
    /// for paused, and a host sends nothing until it is heard.
    fn note_heard(&mut self, placed: bool) {
        if !self.other_player() {
            self.heard = None;
            return;
        }
        if let QueueSnapshot::Open {
            play_pending, held, ..
        } = self.session.snapshot_of_current()
            && (play_pending || held)
        {
            self.heard = None;
            return;
        }
        let Some((entry, playing, position_ms)) = self
            .session
            .heard()
            .map(|(entry, playing, position_ms)| (entry.id, playing, position_ms))
        else {
            self.heard = None;
            return;
        };
        // Nothing new about this song: it neither started, stopped, went on nor moved (a Previous starts it again at 0).
        if !placed
            && self.heard.is_some_and(|heard| {
                heard.entry == entry && heard.playing == playing && heard.position_ms == position_ms
            })
        {
            return;
        }
        self.heard = Some(banana_playback::Playhead {
            entry,
            position_ms,
            at: std::time::Instant::now(),
            playing,
        });
    }

    /// How long ago the local engine's song was heard at `position_ms`, from its playhead. Its reports wait for the next
    /// turn of the core loop, up to a quarter second, and the page would otherwise take each one as now. 0 when the
    /// playhead does not describe this report: another player has the song, it is paused, or the two are far apart.
    fn report_age_ms(&self, entry: banana_core::ids::EntryId, position_ms: u32) -> u32 {
        if self.other_player() {
            return 0;
        }
        let Some(head) = self
            .playhead()
            .filter(|head| head.entry == entry && head.playing)
        else {
            return 0;
        };
        // The playhead may have moved on since the report: the sound was at `position_ms` that much earlier.
        let Some(ahead) = head.position_ms.checked_sub(position_ms) else {
            return 0;
        };
        let now = std::time::Instant::now();
        let since = now.saturating_duration_since(head.at).as_millis();
        let until = head.at.saturating_duration_since(now).as_millis();
        let age = (u128::from(ahead) + since).saturating_sub(until);
        u32::try_from(age)
            .ok()
            .filter(|age| *age <= MAX_REPORT_AGE_MS)
            .unwrap_or(0)
    }

    fn active_engine(&mut self) -> Option<&mut (dyn PlaybackEngine + Send + 'static)> {
        match self.mode {
            HostMode::Demo => self
                .demo
                .as_mut()
                .map(|demo| demo.engine.as_mut() as &mut (dyn PlaybackEngine + Send)),
            HostMode::Local => self.local_engine.as_deref_mut(),
            HostMode::Live | HostMode::HeadlessTest => None,
        }
    }

    fn apply_engine_command(&mut self, command: &PlayerCommand) -> bool {
        self.stream_fade.command(command);
        let applied = self.route_engine_command(command);
        self.hold_apple();
        applied
    }

    fn route_engine_command(&mut self, command: &PlayerCommand) -> bool {
        // A web player's song is on its way: the chosen device may have come or gone since it was last looked at.
        if self.prefs.output_device.is_some()
            && let PlayerCommand::LoadWindow(window) = command
            && window.current.as_ref().is_some_and(|slot| {
                matches!(
                    slot.track.identity,
                    TrackIdentity::Catalog(_)
                        | TrackIdentity::LibraryUpload(_)
                        | TrackIdentity::SoundCloud(_)
                )
            })
        {
            self.refresh_web_output();
        }
        if !self.soundcloud.enabled && !self.addons.enabled {
            return self.apply_apple_then_base(command, None);
        }
        let unavailable = self.session.current_unavailable();
        let mut routed = if self.soundcloud.enabled {
            self.soundcloud.route(command, unavailable)
        } else {
            Some(command.clone())
        };
        if self.addons.enabled {
            routed = routed.and_then(|command| self.addons.route(&command, unavailable));
        }
        // The Apple engine checks the Apple items coming up in the queue's own order, also behind a SoundCloud or add-on
        // item that its route keeps from the base engine.
        let lookahead = match command {
            PlayerCommand::LoadWindow(window) => Some(&window.next),
            _ => None,
        };
        match routed {
            Some(routed) => self.apply_apple_then_base(&routed, lookahead),
            None => {
                if self.apple.enabled
                    && let PlayerCommand::LoadWindow(window) = command
                {
                    self.apple.lookahead_only(window);
                }
                true
            }
        }
    }

    /// The Apple route runs after the SoundCloud route, on what that route left for the base engine. `lookahead` is the
    /// window's own next two slots, for the Apple engine.
    fn apply_apple_then_base(
        &mut self,
        command: &PlayerCommand,
        lookahead: Option<&[Option<banana_core::player::WindowSlot>; 2]>,
    ) -> bool {
        if !self.apple.enabled {
            return self.apply_base_command(command);
        }
        let command = self
            .apple
            .route(command, self.session.current_unavailable(), lookahead);
        command
            .as_ref()
            .is_none_or(|command| self.apply_base_command(command))
    }

    fn apply_base_command(&mut self, command: &PlayerCommand) -> bool {
        if let PlayerCommand::LoadWindow(window) = command {
            // Its song is the tail and plays on: the window that would stop it waits until the fade is over.
            if window.current.is_none() && self.stream_fade.tail() == Some(Service::Pc) {
                self.held.pc = Some(command.clone());
                return true;
            }
            // As in `hold_apple`: the song before is stopped first, also when it is the one that comes back.
            if let Some(stop) = self.held.pc.take().filter(|_| window.current.is_some())
                && !self.tell_base_engine(&stop)
            {
                return false;
            }
        }
        self.tell_base_engine(command)
    }

    fn tell_base_engine(&mut self, command: &PlayerCommand) -> bool {
        let result = self
            .active_engine()
            .expect("embedded engine")
            .apply(command);
        if let Err(error) = result {
            self.log.push(format!("engine error: {error:?}"));
        }
        result.is_ok()
    }

    /// Applies player commands to the current embedded engine and feeds its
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
                for command in commands.drain(..) {
                    if !router.apply_engine_command(&command) {
                        return None;
                    }
                }
                let reports = router
                    .active_engine()
                    .expect("embedded engine")
                    .drain_reports();
                Some(
                    if router.soundcloud.active.is_some()
                        || router.apple.active.is_some()
                        || router.addons.active.is_some()
                    {
                        Vec::new()
                    } else {
                        reports
                    },
                )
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
mod blend_tests;
#[cfg(test)]
mod sound_tests;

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
