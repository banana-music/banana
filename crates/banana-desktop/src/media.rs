//! System media controls (Windows SMTC) behind the `banana_os::MediaControls` boundary.
//!
//! The pure parts (event mapping, metadata and playback conversion, snapshot
//! application) are tested on a recording fake. Only [`SystemMediaControls`]
//! touches souvlaki, and it is never created in unit tests.

use banana_core::session::QueueSnapshot;
use banana_os::{
    MediaControls, MediaKey, MediaPlayback, NowPlayingMeta, OsError, snapshot_to_media,
};
use souvlaki::{MediaControlEvent, MediaPosition, PlatformConfig};
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// One media key handler per process, matching the `MediaControls` contract.
static HANDLER_ATTACHED: AtomicBool = AtomicBool::new(false);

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
/// because souvlaki leaves a field untouched when it is `None`.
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

/// Windows System Media Transport Controls through souvlaki.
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
    pub fn new(hwnd: *mut c_void) -> Result<Self, OsError> {
        let inner = souvlaki::MediaControls::new(PlatformConfig {
            dbus_name: "banana",
            display_name: "Banana",
            hwnd: Some(hwnd),
        })
        .map_err(|_| OsError::Unavailable)?;
        Ok(Self {
            inner,
            attached: false,
        })
    }
}

impl MediaControls for SystemMediaControls {
    /// The handler runs on an operating system thread, not on the UI thread.
    /// It must only forward the key (for example through the event loop proxy).
    fn attach(&mut self, handler: Box<dyn FnMut(MediaKey) + Send>) -> Result<(), OsError> {
        HANDLER_ATTACHED
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| OsError::DuplicateHandler)?;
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
                HANDLER_ATTACHED.store(false, Ordering::Release);
                Err(OsError::Unavailable)
            }
        }
    }

    fn set_metadata(&mut self, meta: Option<&NowPlayingMeta>) -> Result<(), OsError> {
        let fields = metadata_fields(meta);
        self.inner
            .set_metadata(souvlaki::MediaMetadata {
                title: Some(fields.title),
                album: Some(fields.album),
                artist: Some(fields.artist),
                cover_url: None,
                duration: fields.duration,
            })
            .map_err(|_| OsError::Unavailable)
    }

    fn set_playback(&mut self, state: MediaPlayback) -> Result<(), OsError> {
        self.inner
            .set_playback(playback_to_souvlaki(state))
            .map_err(|_| OsError::Unavailable)
    }

    fn detach(&mut self) {
        if self.attached {
            let _ = self.inner.detach();
            self.attached = false;
            HANDLER_ATTACHED.store(false, Ordering::Release);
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
            }),
            playing,
            position_ms,
            picks: Vec::new(),
            lane: Vec::new(),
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
}
