//! System media controls (Windows SMTC, Now Playing on macOS) behind the `banana_os::MediaControls` boundary.
//!
//! The pure parts (event mapping, metadata and playback conversion, snapshot
//! application, key gating, push caching) are tested on a recording fake. Only
//! [`SystemMediaControls`] touches souvlaki, and no unit test lets it reach the
//! operating system.
//!
//! Integration rules for `main.rs` and `mac.rs`:
//!
//! 1. Create [`SystemMediaControls`] on the main thread after the window exists,
//!    and call `attach` before the first snapshot push. souvlaki enables the
//!    buttons and sets the Music display type only inside `attach`.
//! 2. The `attach` handler runs on an operating system thread pool thread. It
//!    must only forward the raw key through the event loop proxy, must never
//!    panic, and must ignore the proxy send result (the loop may be gone while
//!    the app exits). souvlaki calls it under a lock and unwraps that lock.
//! 3. Windows media keys never arrive as `Toggle`: the play/pause key comes as
//!    `Play` or `Pause` according to the last pushed state. On macOS the key is
//!    `Toggle`, and the buttons in Control Center are `Play` and `Pause`. On the
//!    main thread, pass every key through [`KeyGate`] before acting on it.
//! 4. Push snapshots through [`MediaSync`], not `apply_snapshot` directly, so
//!    position-only snapshots do not churn the system panel.
//! 5. Drop [`SystemMediaControls`] before the tao window is destroyed.
//! 6. Attach once per process. Re-attach after `detach` is not supported
//!    (see [`AttachOnce`]).
//!
//! macOS has one Now Playing entry for each app, so no window belongs to it, and
//! souvlaki reports no errors there. It does not hear how long the song is: with
//! that Control Center has a bar to move, and nothing follows it yet.

use banana_core::session::QueueSnapshot;
use banana_os::{
    KeyDeduper, MediaControls, MediaKey, MediaPlayback, NowPlayingMeta, OsError, snapshot_to_media,
};
use souvlaki::{MediaControlEvent, MediaPosition, PlatformConfig};
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Attach-once state. A claim is released only when the attach call itself
/// failed. It is never released on `detach`: souvlaki's `detach` can stop early
/// and never removes the position handler, so a second attach could double
/// events.
#[derive(Debug)]
pub struct AttachOnce(AtomicBool);

impl AttachOnce {
    pub const fn new() -> Self {
        Self(AtomicBool::new(false))
    }

    /// Claims the single attach. A second claim is a duplicate handler.
    pub fn claim(&self) -> Result<(), OsError> {
        self.0
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| OsError::DuplicateHandler)
    }

    /// Gives the claim back after an attach call that failed.
    pub fn release_after_failed_attach(&self) {
        self.0.store(false, Ordering::Release);
    }

    pub fn is_claimed(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

impl Default for AttachOnce {
    fn default() -> Self {
        Self::new()
    }
}

/// One media key handler per process, matching the `MediaControls` contract.
static HANDLER_ATTACHED: AttachOnce = AttachOnce::new();

/// Main-thread gate for media keys coming from the operating system.
///
/// `playing` is the last playback state that Banana pushed to the system panel.
/// `Play` is dropped when already playing and `Pause` when not playing, because
/// the key direction follows the panel state and a late or doubled key would
/// otherwise flip playback the wrong way. `Play` and `Pause` share one dedupe
/// slot (with `Toggle`), so a quick double press acts once. `Next`, `Previous`
/// and `Stop` use the per-key dedupe window.
#[derive(Debug, Default)]
pub struct KeyGate {
    deduper: KeyDeduper,
}

impl KeyGate {
    /// Returns true when the key should be forwarded to the shell.
    pub fn should_forward(&mut self, key: MediaKey, playing: bool, now_ms: u64) -> bool {
        match key {
            MediaKey::Play if playing => false,
            MediaKey::Pause if !playing => false,
            MediaKey::Play | MediaKey::Pause | MediaKey::Toggle => {
                self.deduper.accept(MediaKey::Toggle, now_ms)
            }
            MediaKey::Next | MediaKey::Previous | MediaKey::Stop => {
                self.deduper.accept(key, now_ms)
            }
        }
    }
}

/// Position drift, in milliseconds, that still counts as normal playback.
pub const POSITION_TOLERANCE_MS: i64 = 1_500;

/// Maps an operating system media event to a Banana media key.
/// Seek, volume, open and raise events are ignored.
pub fn event_to_key(event: &MediaControlEvent) -> Option<MediaKey> {
    match event {
        MediaControlEvent::Play => Some(MediaKey::Play),
        MediaControlEvent::Pause => Some(MediaKey::Pause),
        MediaControlEvent::Toggle => Some(MediaKey::Toggle),
        MediaControlEvent::Next => Some(MediaKey::Next),
        MediaControlEvent::Previous => Some(MediaKey::Previous),
        MediaControlEvent::Stop => Some(MediaKey::Stop),
        _ => None,
    }
}

/// Text and duration handed to souvlaki. Cleared metadata uses empty strings,
/// and [`text_field`] makes of them what each system needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetadataFields<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    pub duration: Option<Duration>,
}

/// Converts Banana metadata to souvlaki fields. `None` clears every field.
pub fn metadata_fields(meta: Option<&NowPlayingMeta>) -> MetadataFields<'_> {
    match meta {
        Some(meta) => MetadataFields {
            title: meta.title.as_str(),
            artist: meta.artist.as_str(),
            album: meta.album.as_ref().map_or("", |album| album.as_str()),
            duration: meta
                .duration_ms
                .map(|milliseconds| Duration::from_millis(u64::from(milliseconds))),
        },
        None => MetadataFields {
            title: "",
            artist: "",
            album: "",
            duration: None,
        },
    }
}

/// The text of a field for souvlaki. On Windows a field that is left out keeps
/// its old text, so there an empty text clears it. On macOS every push replaces
/// the whole entry, so an empty text is left out and Control Center shows no
/// empty line for it.
fn text_field(text: &str) -> Option<&str> {
    (cfg!(windows) || !text.is_empty()).then_some(text)
}

/// Converts Banana playback state to the souvlaki value.
pub fn playback_to_souvlaki(state: MediaPlayback) -> souvlaki::MediaPlayback {
    let progress =
        |position_ms: u32| Some(MediaPosition(Duration::from_millis(u64::from(position_ms))));
    match state {
        MediaPlayback::Stopped => souvlaki::MediaPlayback::Stopped,
        MediaPlayback::Paused { position_ms } => souvlaki::MediaPlayback::Paused {
            progress: progress(position_ms),
        },
        MediaPlayback::Playing { position_ms } => souvlaki::MediaPlayback::Playing {
            progress: progress(position_ms),
        },
    }
}

/// Pushes one snapshot to the controls: metadata first, then playback.
/// `Locked` and an empty current track clear the panel. Both calls always run,
/// so a failing metadata write does not leave a stale playback state. The first
/// error is returned.
pub fn apply_snapshot(
    controls: &mut dyn MediaControls,
    snapshot: &QueueSnapshot,
    demo_mode: bool,
) -> Result<(), OsError> {
    let (meta, playback) = snapshot_to_media(snapshot, demo_mode);
    let metadata = controls.set_metadata(meta.as_ref());
    let state = controls.set_playback(playback);
    metadata.and(state)
}

/// What was last pushed to the system panel, so repeat snapshots cost nothing.
#[derive(Debug, Default)]
pub struct MediaSync {
    metadata: Option<Option<NowPlayingMeta>>,
    playback: Option<(MediaPlayback, u64)>,
}

impl MediaSync {
    /// Like [`apply_snapshot`], but only pushes what changed.
    ///
    /// Metadata is pushed when title, artist, album or duration changed, or
    /// nothing was pushed yet. Playback is pushed when the state kind changed,
    /// when metadata was pushed (track change), when the position moved more
    /// than [`POSITION_TOLERANCE_MS`] away from where normal playback would
    /// have put it (a seek), or when nothing was pushed yet. `now_ms` is any
    /// monotonic clock in milliseconds. A failed push is not cached, so the
    /// next snapshot retries it. Both pushes always run and the first error
    /// is returned.
    pub fn apply(
        &mut self,
        controls: &mut dyn MediaControls,
        snapshot: &QueueSnapshot,
        demo_mode: bool,
        now_ms: u64,
    ) -> Result<(), OsError> {
        let (meta, playback) = snapshot_to_media(snapshot, demo_mode);
        let metadata_changed = self.metadata.as_ref() != Some(&meta);
        let metadata_result = if metadata_changed {
            let result = controls.set_metadata(meta.as_ref());
            if result.is_ok() {
                self.metadata = Some(meta);
            }
            result
        } else {
            Ok(())
        };
        let playback_changed = metadata_changed
            || match self.playback {
                None => true,
                Some((last, pushed_at)) => playback_needs_push(last, pushed_at, playback, now_ms),
            };
        let playback_result = if playback_changed {
            let result = controls.set_playback(playback);
            if result.is_ok() {
                self.playback = Some((playback, now_ms));
            }
            result
        } else {
            Ok(())
        };
        metadata_result.and(playback_result)
    }
}

fn playback_needs_push(
    last: MediaPlayback,
    pushed_at_ms: u64,
    next: MediaPlayback,
    now_ms: u64,
) -> bool {
    let elapsed = i64::try_from(now_ms.saturating_sub(pushed_at_ms)).unwrap_or(i64::MAX);
    let (expected, actual) = match (last, next) {
        (MediaPlayback::Stopped, MediaPlayback::Stopped) => return false,
        (MediaPlayback::Paused { position_ms: a }, MediaPlayback::Paused { position_ms: b }) => {
            (i64::from(a), i64::from(b))
        }
        (MediaPlayback::Playing { position_ms: a }, MediaPlayback::Playing { position_ms: b }) => {
            (i64::from(a).saturating_add(elapsed), i64::from(b))
        }
        _ => return true,
    };
    (actual - expected).abs() > POSITION_TOLERANCE_MS
}

/// Windows System Media Transport Controls, or Now Playing and the media keys on
/// macOS, through souvlaki.
///
/// Main-thread object. Drop it before the tao window is destroyed; `Drop`
/// detaches the handler.
pub struct SystemMediaControls {
    inner: souvlaki::MediaControls,
    attached: bool,
}

impl std::fmt::Debug for SystemMediaControls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemMediaControls")
            .field("attached", &self.attached)
            .finish_non_exhaustive()
    }
}

impl SystemMediaControls {
    /// Creates the controls for the window with this handle (tao `hwnd()`
    /// cast to `*mut c_void`). Call it on the main thread after the window exists.
    #[cfg(windows)]
    pub fn new(hwnd: *mut c_void) -> Result<Self, OsError> {
        Self::with_config(Some(hwnd))
    }

    /// Creates the controls of this app. Call it on the main thread.
    #[cfg(target_os = "macos")]
    pub fn new() -> Result<Self, OsError> {
        Self::with_config(None)
    }

    fn with_config(hwnd: Option<*mut c_void>) -> Result<Self, OsError> {
        let inner = souvlaki::MediaControls::new(PlatformConfig {
            dbus_name: "banana",
            display_name: "Banana",
            hwnd,
        })
        .map_err(|_| OsError::Unavailable)?;
        Ok(Self {
            inner,
            attached: false,
        })
    }

    /// The song as souvlaki gets it.
    fn metadata(meta: Option<&NowPlayingMeta>) -> souvlaki::MediaMetadata<'_> {
        let fields = metadata_fields(meta);
        souvlaki::MediaMetadata {
            title: text_field(fields.title),
            album: text_field(fields.album),
            artist: text_field(fields.artist),
            cover_url: None,
            duration: fields.duration.filter(|_| cfg!(windows)),
        }
    }
}

impl MediaControls for SystemMediaControls {
    /// The handler runs on an operating system thread, not on the UI thread.
    /// It must only forward the raw key (for example through the event loop
    /// proxy), must never panic, and must ignore the send result. Call this
    /// before the first `set_metadata` or `set_playback`. Attach works once per
    /// process: a second call, also after `detach`, returns `DuplicateHandler`.
    fn attach(&mut self, handler: Box<dyn FnMut(MediaKey) + Send>) -> Result<(), OsError> {
        HANDLER_ATTACHED.claim()?;
        let handler = Mutex::new(handler);
        let result = self.inner.attach(move |event| {
            if let Some(key) = event_to_key(&event)
                && let Ok(mut handler) = handler.lock()
            {
                (*handler)(key);
            }
        });
        match result {
            Ok(()) => {
                self.attached = true;
                Ok(())
            }
            Err(_) => {
                HANDLER_ATTACHED.release_after_failed_attach();
                Err(OsError::Unavailable)
            }
        }
    }

    fn set_metadata(&mut self, meta: Option<&NowPlayingMeta>) -> Result<(), OsError> {
        self.inner
            .set_metadata(Self::metadata(meta))
            .map_err(|_| OsError::Unavailable)
    }

    fn set_playback(&mut self, state: MediaPlayback) -> Result<(), OsError> {
        self.inner
            .set_playback(playback_to_souvlaki(state))
            .map_err(|_| OsError::Unavailable)
    }

    fn detach(&mut self) {
        if self.attached {
            // Without this Control Center shows the last song until the process is gone.
            #[cfg(target_os = "macos")]
            {
                let _ = self.set_metadata(None);
                let _ = self.set_playback(MediaPlayback::Stopped);
            }
            // The attach claim stays set: attach once per process, no re-attach.
            let _ = self.inner.detach();
            self.attached = false;
        }
    }
}

impl Drop for SystemMediaControls {
    fn drop(&mut self) {
        self.detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use banana_core::ids::{CatalogId, EntryId, TrackIdentity};
    use banana_core::player::Availability;
    use banana_core::queue::{Entry, Origin, RepeatMode};
    use banana_core::session::EntryView;
    use banana_core::track::{PlainText, TrackMeta};
    use banana_os::TrayAction;
    use banana_os::{DEMO_ALBUM_TITLE, KeyDeduper, MockMediaControls, accept_media_key_action};
    use souvlaki::{MediaControlEvent as Event, SeekDirection};
    use std::sync::{Arc, Mutex as StdMutex};

    /// Recording fake. Never touches SMTC.
    #[derive(Default)]
    struct Recorder {
        metadata: Vec<Option<NowPlayingMeta>>,
        playback: Vec<MediaPlayback>,
        fail_metadata: bool,
    }

    impl MediaControls for Recorder {
        fn attach(&mut self, _: Box<dyn FnMut(MediaKey) + Send>) -> Result<(), OsError> {
            Ok(())
        }
        fn set_metadata(&mut self, meta: Option<&NowPlayingMeta>) -> Result<(), OsError> {
            self.metadata.push(meta.cloned());
            if self.fail_metadata {
                Err(OsError::Unavailable)
            } else {
                Ok(())
            }
        }
        fn set_playback(&mut self, state: MediaPlayback) -> Result<(), OsError> {
            self.playback.push(state);
            Ok(())
        }
        fn detach(&mut self) {}
    }

    fn open(current: bool, playing: bool, position_ms: u32) -> QueueSnapshot {
        QueueSnapshot::Open {
            rev: 1,
            current: current.then(|| EntryView {
                entry: Entry {
                    id: EntryId::from_raw(1),
                    track: TrackMeta {
                        identity: TrackIdentity::Catalog(
                            CatalogId::new("c001").expect("valid catalog id"),
                        ),
                        library_id: None,
                        title: PlainText::sanitize("Harbor"),
                        artist: PlainText::sanitize("North Hall"),
                        album: Some(PlainText::sanitize("Shoreline")),
                        duration_ms: Some(188_000),
                    },
                    origin: Origin::Pick,
                },
                availability: Availability::Confirmed,
                art_url: None,
                moved_from: None,
            }),
            playing,
            play_pending: false,
            held: false,
            position_ms,
            crossfade_ms: None,
            picks: Vec::new(),
            lane: Vec::new(),
            tail: Vec::new(),
            lane_source: None,
            upcoming_count: 0,
            next_two_confirmed: false,
            shuffle: false,
            repeat: RepeatMode::Off,
            undo: None,
            can_next: false,
            can_edit: false,
            has_history: false,
            ever_advanced: false,
        }
    }

    #[test]
    fn t_media_events_map_to_keys_and_others_are_ignored() {
        let cases = [
            (Event::Play, Some(MediaKey::Play)),
            (Event::Pause, Some(MediaKey::Pause)),
            (Event::Toggle, Some(MediaKey::Toggle)),
            (Event::Next, Some(MediaKey::Next)),
            (Event::Previous, Some(MediaKey::Previous)),
            (Event::Stop, Some(MediaKey::Stop)),
            (Event::Seek(SeekDirection::Forward), None),
            (Event::SetVolume(0.5), None),
            (Event::OpenUri("https://example.com/".into()), None),
            (Event::Raise, None),
            (Event::Quit, None),
        ];
        for (event, expected) in cases {
            assert_eq!(event_to_key(&event), expected, "{event:?}");
        }
    }

    #[test]
    fn t_metadata_fields_cover_present_and_cleared_metadata() {
        let meta = NowPlayingMeta {
            title: PlainText::sanitize("Harbor"),
            artist: PlainText::sanitize("North Hall"),
            album: Some(PlainText::sanitize(DEMO_ALBUM_TITLE)),
            duration_ms: Some(312_000),
        };
        let fields = metadata_fields(Some(&meta));
        assert_eq!(fields.title, "Harbor");
        assert_eq!(fields.artist, "North Hall");
        assert_eq!(fields.album, DEMO_ALBUM_TITLE);
        assert_eq!(fields.duration, Some(Duration::from_secs(312)));

        let no_album = NowPlayingMeta {
            album: None,
            duration_ms: None,
            ..meta
        };
        let fields = metadata_fields(Some(&no_album));
        assert_eq!(fields.album, "");
        assert_eq!(fields.duration, None);

        let cleared = metadata_fields(None);
        assert_eq!((cleared.title, cleared.artist, cleared.album), ("", "", ""));
        assert_eq!(cleared.duration, None);
    }

    #[test]
    fn t_empty_text_clears_a_field_on_windows_and_is_left_out_on_macos() {
        assert_eq!(text_field("Harbor"), Some("Harbor"));
        assert_eq!(text_field(""), cfg!(windows).then_some(""));
    }

    #[test]
    fn t_the_song_goes_to_macos_without_its_length() {
        let meta = NowPlayingMeta {
            title: PlainText::sanitize("Harbor"),
            artist: PlainText::sanitize("North Hall"),
            album: Some(PlainText::sanitize("Shoreline")),
            duration_ms: Some(312_000),
        };
        let song = SystemMediaControls::metadata(Some(&meta));
        assert_eq!(
            (song.title, song.artist, song.album),
            (Some("Harbor"), Some("North Hall"), Some("Shoreline"))
        );
        assert_eq!(
            song.duration,
            cfg!(windows).then_some(Duration::from_secs(312))
        );
    }

    #[test]
    fn t_playback_converts_state_and_position() {
        assert_eq!(
            playback_to_souvlaki(MediaPlayback::Stopped),
            souvlaki::MediaPlayback::Stopped
        );
        assert_eq!(
            playback_to_souvlaki(MediaPlayback::Paused { position_ms: 1500 }),
            souvlaki::MediaPlayback::Paused {
                progress: Some(MediaPosition(Duration::from_millis(1500)))
            }
        );
        assert_eq!(
            playback_to_souvlaki(MediaPlayback::Playing { position_ms: 0 }),
            souvlaki::MediaPlayback::Playing {
                progress: Some(MediaPosition(Duration::ZERO))
            }
        );
    }

    #[test]
    fn t_open_snapshot_sets_demo_metadata_and_playback() {
        let mut recorder = Recorder::default();
        apply_snapshot(&mut recorder, &open(true, true, 1_234), true).expect("apply");
        let meta = recorder.metadata[0].as_ref().expect("metadata present");
        assert_eq!(meta.title.as_str(), "Harbor");
        assert_eq!(meta.artist.as_str(), "North Hall");
        assert_eq!(
            meta.album.as_ref().map(PlainText::as_str),
            Some(DEMO_ALBUM_TITLE)
        );
        assert_eq!(meta.duration_ms, Some(188_000));
        assert_eq!(
            recorder.playback,
            vec![MediaPlayback::Playing { position_ms: 1_234 }]
        );

        let mut live = Recorder::default();
        apply_snapshot(&mut live, &open(true, false, 9), false).expect("apply");
        let meta = live.metadata[0].as_ref().expect("metadata present");
        assert_eq!(
            meta.album.as_ref().map(PlainText::as_str),
            Some("Shoreline")
        );
        assert_eq!(
            live.playback,
            vec![MediaPlayback::Paused { position_ms: 9 }]
        );
    }

    #[test]
    fn t_locked_and_empty_snapshots_clear_metadata_and_stop_playback() {
        for snapshot in [QueueSnapshot::Locked { rev: 7 }, open(false, true, 900)] {
            let mut recorder = Recorder::default();
            apply_snapshot(&mut recorder, &snapshot, true).expect("apply");
            assert_eq!(recorder.metadata, vec![None]);
            assert_eq!(recorder.playback, vec![MediaPlayback::Stopped]);
        }
    }

    #[test]
    fn t_apply_snapshot_still_sets_playback_when_metadata_fails() {
        let mut recorder = Recorder {
            fail_metadata: true,
            ..Recorder::default()
        };
        let result = apply_snapshot(&mut recorder, &open(true, true, 5), true);
        assert_eq!(result, Err(OsError::Unavailable));
        assert_eq!(
            recorder.playback,
            vec![MediaPlayback::Playing { position_ms: 5 }]
        );
    }

    #[test]
    fn t_pressed_keys_dedupe_to_one_tray_action_each() {
        let sent = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::clone(&sent);
        let mut deduper = KeyDeduper::default();
        let mut now_ms = 1_000_u64;
        let mut mock = MockMediaControls::default();
        let clock = Arc::new(StdMutex::new(now_ms));
        let handler_clock = Arc::clone(&clock);
        mock.attach(Box::new(move |key| {
            let now = *handler_clock.lock().expect("clock lock");
            if let Some(action) = accept_media_key_action(&mut deduper, key, now) {
                sink.lock().expect("sink lock").push(action);
            }
        }))
        .expect("attach");

        mock.press(MediaKey::Toggle, now_ms);
        now_ms += 100;
        *clock.lock().expect("clock lock") = now_ms;
        mock.press(MediaKey::Toggle, now_ms); // repeat inside the window: dropped
        mock.press(MediaKey::Next, now_ms); // other key: independent
        now_ms += 300;
        *clock.lock().expect("clock lock") = now_ms;
        mock.press(MediaKey::Toggle, now_ms); // outside the window: acts again
        mock.press(MediaKey::Stop, now_ms); // Stop has no tray action

        assert_eq!(
            *sent.lock().expect("sink lock"),
            [
                TrayAction::PlayPause,
                TrayAction::Next,
                TrayAction::PlayPause
            ]
        );
    }

    fn gate_forwards(key: MediaKey, playing: bool) -> bool {
        KeyGate::default().should_forward(key, playing, 1_000)
    }

    #[test]
    fn t_gate_drops_play_while_playing_and_pause_while_paused() {
        assert!(!gate_forwards(MediaKey::Play, true), "Play while playing");
        assert!(gate_forwards(MediaKey::Play, false), "Play while paused");
        assert!(gate_forwards(MediaKey::Pause, true), "Pause while playing");
        assert!(!gate_forwards(MediaKey::Pause, false), "Pause while paused");
    }

    #[test]
    fn t_gate_lets_toggle_next_previous_and_stop_through_in_either_state() {
        for playing in [true, false] {
            for key in [
                MediaKey::Toggle,
                MediaKey::Next,
                MediaKey::Previous,
                MediaKey::Stop,
            ] {
                assert!(gate_forwards(key, playing), "{key:?} playing={playing}");
            }
        }
    }

    #[test]
    fn t_gate_dedupes_a_repeat_inside_the_window_and_allows_it_after() {
        for key in [
            MediaKey::Toggle,
            MediaKey::Next,
            MediaKey::Previous,
            MediaKey::Stop,
        ] {
            let mut gate = KeyGate::default();
            assert!(gate.should_forward(key, true, 1_000), "{key:?} first");
            assert!(!gate.should_forward(key, true, 1_100), "{key:?} repeat");
            assert!(
                gate.should_forward(key, true, 1_300),
                "{key:?} after window"
            );
        }
    }

    #[test]
    fn t_gate_shares_one_slot_for_play_and_pause() {
        // Play from paused acts. A Pause right after it, before the panel state
        // updates, would not be a real press: it is dropped by state, and a
        // Pause once the state flipped is dropped by the shared slot.
        let mut gate = KeyGate::default();
        assert!(gate.should_forward(MediaKey::Play, false, 1_000));
        assert!(!gate.should_forward(MediaKey::Pause, false, 1_050));
        assert!(!gate.should_forward(MediaKey::Pause, true, 1_100));
        assert!(!gate.should_forward(MediaKey::Toggle, true, 1_150));
        assert!(gate.should_forward(MediaKey::Pause, true, 1_300));
    }

    #[test]
    fn t_gate_dropped_keys_do_not_open_the_dedupe_window() {
        let mut gate = KeyGate::default();
        assert!(!gate.should_forward(MediaKey::Play, true, 1_000));
        assert!(gate.should_forward(MediaKey::Pause, true, 1_010));
    }

    fn with_title(mut snapshot: QueueSnapshot, title: &str) -> QueueSnapshot {
        if let QueueSnapshot::Open {
            current: Some(view),
            ..
        } = &mut snapshot
        {
            view.entry.track.title = PlainText::sanitize(title);
        }
        snapshot
    }

    fn pushes(recorder: &Recorder) -> (usize, usize) {
        (recorder.metadata.len(), recorder.playback.len())
    }

    #[test]
    fn t_sync_first_snapshot_pushes_both() {
        let (mut sync, mut recorder) = (MediaSync::default(), Recorder::default());
        sync.apply(&mut recorder, &open(true, true, 0), true, 0)
            .expect("apply");
        assert_eq!(pushes(&recorder), (1, 1));
    }

    #[test]
    fn t_sync_same_metadata_repeat_pushes_nothing() {
        let (mut sync, mut recorder) = (MediaSync::default(), Recorder::default());
        sync.apply(&mut recorder, &open(true, true, 0), true, 0)
            .expect("apply");
        sync.apply(&mut recorder, &open(true, true, 0), true, 0)
            .expect("apply");
        assert_eq!(pushes(&recorder), (1, 1));
    }

    #[test]
    fn t_sync_position_ticks_within_tolerance_push_nothing() {
        let (mut sync, mut recorder) = (MediaSync::default(), Recorder::default());
        sync.apply(&mut recorder, &open(true, true, 10_000), true, 5_000)
            .expect("apply");
        for tick in 1..=20_u32 {
            let elapsed = tick * 250;
            sync.apply(
                &mut recorder,
                &open(true, true, 10_000 + elapsed),
                true,
                5_000 + u64::from(elapsed),
            )
            .expect("apply");
        }
        assert_eq!(pushes(&recorder), (1, 1));
        // A paused position that barely moved also stays quiet.
        let (mut sync, mut recorder) = (MediaSync::default(), Recorder::default());
        sync.apply(&mut recorder, &open(true, false, 10_000), true, 0)
            .expect("apply");
        sync.apply(&mut recorder, &open(true, false, 10_300), true, 250)
            .expect("apply");
        assert_eq!(pushes(&recorder), (1, 1));
    }

    #[test]
    fn t_sync_seek_pushes_playback_only() {
        let (mut sync, mut recorder) = (MediaSync::default(), Recorder::default());
        sync.apply(&mut recorder, &open(true, true, 10_000), true, 0)
            .expect("apply");
        sync.apply(&mut recorder, &open(true, true, 90_000), true, 250)
            .expect("apply");
        assert_eq!(pushes(&recorder), (1, 2));
        assert_eq!(
            recorder.playback[1],
            MediaPlayback::Playing {
                position_ms: 90_000
            }
        );
    }

    #[test]
    fn t_sync_play_pause_change_pushes_playback_only() {
        let (mut sync, mut recorder) = (MediaSync::default(), Recorder::default());
        sync.apply(&mut recorder, &open(true, true, 10_000), true, 0)
            .expect("apply");
        sync.apply(&mut recorder, &open(true, false, 10_250), true, 250)
            .expect("apply");
        assert_eq!(pushes(&recorder), (1, 2));
        assert_eq!(
            recorder.playback[1],
            MediaPlayback::Paused {
                position_ms: 10_250
            }
        );
    }

    #[test]
    fn t_sync_track_change_pushes_both() {
        let (mut sync, mut recorder) = (MediaSync::default(), Recorder::default());
        sync.apply(&mut recorder, &open(true, true, 0), true, 0)
            .expect("apply");
        let next = with_title(open(true, true, 0), "Lighthouse");
        sync.apply(&mut recorder, &next, true, 250).expect("apply");
        assert_eq!(pushes(&recorder), (2, 2));
    }

    #[test]
    fn t_sync_cleared_metadata_pushes_once_and_failures_are_retried() {
        let (mut sync, mut recorder) = (MediaSync::default(), Recorder::default());
        sync.apply(&mut recorder, &open(true, true, 0), true, 0)
            .expect("apply");
        let locked = QueueSnapshot::Locked { rev: 2 };
        sync.apply(&mut recorder, &locked, true, 250)
            .expect("apply");
        sync.apply(&mut recorder, &locked, true, 500)
            .expect("apply");
        assert_eq!(pushes(&recorder), (2, 2));
        assert_eq!(recorder.metadata[1], None);
        assert_eq!(recorder.playback[1], MediaPlayback::Stopped);

        let mut failing = Recorder {
            fail_metadata: true,
            ..Recorder::default()
        };
        let mut sync = MediaSync::default();
        let snapshot = open(true, true, 0);
        assert_eq!(
            sync.apply(&mut failing, &snapshot, true, 0),
            Err(OsError::Unavailable)
        );
        assert_eq!(
            sync.apply(&mut failing, &snapshot, true, 250),
            Err(OsError::Unavailable)
        );
        assert_eq!(failing.metadata.len(), 2, "failed push is retried");
    }

    #[test]
    fn t_attach_once_claims_once_and_never_releases_on_detach() {
        let once = AttachOnce::new();
        assert!(!once.is_claimed());
        once.claim().expect("first claim");
        assert!(once.is_claimed());
        assert_eq!(once.claim(), Err(OsError::DuplicateHandler));
        // Detach has no release path: the claim stays set.
        assert!(once.is_claimed());
        assert_eq!(once.claim(), Err(OsError::DuplicateHandler));
        // Only a failed attach call gives the claim back.
        once.release_after_failed_attach();
        assert!(!once.is_claimed());
        once.claim().expect("claim after failed attach");
    }
}
