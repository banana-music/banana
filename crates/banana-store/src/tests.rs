use crate::files::{
    FileBackend, LibraryRoots, MAX_LIBRARY_ROOTS, MAX_ROOT_BYTES, MAX_ROOTS_FILE_BYTES, load_roots,
    roots_backend, save_roots,
};
use crate::likes::LocalLikes;
use crate::prefs::{
    LibrarySyncChoice, MAX_PREFS_BYTES, MemoryPrefsBackend, Preferences, PrefsBackend,
    PrefsWarning, load_prefs, save_prefs,
};
use crate::resume::{RESUME_QUEUE_CAP, load_resume, resume_backend, save_resume};
use crate::search::SearchIndex;
use banana_core::account::{AccountScoped, WipeReason};
use banana_core::discord::{DiscordCard, LineOrder, SmallImage};
use banana_core::ids::{AccountId, CatalogId, LocalId, TrackIdentity};
use banana_core::queue::RepeatMode;
use banana_core::session::ResumeState;
use banana_core::sound::{AppleEqualizer, EqPreset, Normalization, SoundSettings};
use banana_core::track::{PlainText, TrackMeta};
use std::time::Instant;

fn account(name: &str) -> AccountId {
    AccountId::new(name).expect("valid account id")
}

fn track(identity: &str, title: &str, artist: &str, album: Option<&str>) -> TrackMeta {
    TrackMeta {
        identity: TrackIdentity::Catalog(CatalogId::new(identity).expect("valid catalog id")),
        library_id: None,
        title: PlainText::sanitize(title),
        artist: PlainText::sanitize(artist),
        album: album.map(PlainText::sanitize),
        duration_ms: Some(180_000),
    }
}

struct FailingBackend;

impl PrefsBackend for FailingBackend {
    fn read(&self) -> std::io::Result<Option<Vec<u8>>> {
        Err(std::io::Error::other("disk unreadable"))
    }

    fn write_atomic(&mut self, _bytes: &[u8]) -> std::io::Result<()> {
        Err(std::io::Error::other("disk read only"))
    }
}

#[test]
fn preferences_defaults_match_contract() {
    let p = Preferences::default();
    assert_eq!(p.schema, 1);
    assert_eq!(p.volume, 70);
    assert!(!p.muted);
    assert_eq!(p.library_sync, LibrarySyncChoice::Ask);
    assert!(!p.tour_dismissed);
    assert!(p.close_to_tray);
    assert!(p.resume);
    assert!(p.lyrics_offsets.is_empty());
    assert_eq!(MAX_PREFS_BYTES, 507_904);
}

#[test]
fn empty_backend_returns_defaults_without_warning() {
    let backend = MemoryPrefsBackend::default();
    let (prefs, warning) = load_prefs(&backend);
    assert_eq!(prefs, Preferences::default());
    assert_eq!(warning, None);
}

#[test]
fn a_file_from_before_the_spotify_library_choice_loads_with_it_off() {
    let mut backend = MemoryPrefsBackend::default();
    save_prefs(&mut backend, &Preferences::default()).expect("save works");
    let (loaded, _) = load_prefs(&backend);
    assert!(!loaded.spotify_library);
    let text = serde_json::to_string(&Preferences::default()).unwrap();
    let old = text.replace(",\"spotifyLibrary\":false", "");
    assert!(!old.contains("spotifyLibrary"));
    let read: Preferences = serde_json::from_str(&old).unwrap();
    assert!(!read.spotify_library);
}

#[test]
fn save_then_load_round_trips() {
    let mut backend = MemoryPrefsBackend::default();
    let prefs = Preferences {
        schema: 1,
        volume: 42,
        muted: true,
        library_sync: LibrarySyncChoice::Skipped,
        tour_dismissed: true,
        close_to_tray: false,
        media_keys: false,
        resume: false,
        sound: SoundSettings::default(),
        output_device: Some("wasapi:example".into()),
        output_quality: banana_core::sound::OutputQuality {
            exclusive: true,
            sample_rate: banana_core::sound::SampleRateChoice::Hz192000,
            bit_depth: banana_core::sound::BitDepthChoice::Float32,
            resampler: banana_core::sound::ResamplerQuality::Fast,
        },
        stream_quality: banana_core::sound::StreamQuality {
            highest: false,
            spotify: banana_core::sound::SpotifyQuality::Kbps160,
            apple: banana_core::sound::AppleQuality::Kbps64,
        },
        prefer_embedded_art: false,
        watch_folders: true,
        discord: true,
        discord_card: DiscordCard {
            small_image: SmallImage::Artist,
            order: LineOrder::AlbumArtistSong,
            song_button: false,
            ..DiscordCard::default()
        },
        online_lyrics: true,
        auto_update: false,
        spotify_library: true,
        soundcloud_home: false,
        soundcloud_home_hidden: false,
        dismissed_update: Some("9.0.0".into()),
        playlist_genres: Vec::new(),
        lyrics_offsets: vec![("local:l.0123".into(), 500), ("apple:1440".into(), -1250)],
        apple_sign_out_owed: false,
        apple_signed_in: None,
        apple_artist_look: Some(true),
    };
    save_prefs(&mut backend, &prefs).expect("save works");
    let (loaded, warning) = load_prefs(&backend);
    assert_eq!(loaded, prefs);
    assert_eq!(warning, None);
}

#[test]
fn apple_s_artist_look_is_not_asked_yet_until_the_file_says_yes_or_no() {
    let load = |bytes: &[u8]| {
        let mut backend = MemoryPrefsBackend::default();
        backend.write_atomic(bytes).expect("write works");
        load_prefs(&backend).0
    };
    assert_eq!(Preferences::default().apple_artist_look, None);
    assert_eq!(load(br#"{"schema":1,"volume":33}"#).apple_artist_look, None);
    assert_eq!(
        load(br#"{"schema":1,"appleArtistLook":false}"#).apple_artist_look,
        Some(false)
    );
    // Anything else is not an answer, and the rest of the file stays.
    let odd = load(br#"{"schema":1,"volume":33,"appleArtistLook":"yes"}"#);
    assert_eq!((odd.apple_artist_look, odd.volume), (None, 33));
}

#[test]
fn online_lyrics_are_on_unless_the_file_says_off() {
    let load = |bytes: &[u8]| {
        let mut backend = MemoryPrefsBackend::default();
        backend.write_atomic(bytes).expect("write works");
        load_prefs(&backend).0
    };
    assert!(Preferences::default().online_lyrics);
    assert!(load(br#"{"schema":1,"volume":33}"#).online_lyrics);
    assert!(!load(br#"{"schema":1,"onlineLyrics":false}"#).online_lyrics);
}

#[test]
fn an_older_file_keeps_its_discord_switch_and_gets_the_cards_defaults() {
    let load = |bytes: &[u8]| {
        let mut backend = MemoryPrefsBackend::default();
        backend.write_atomic(bytes).expect("write works");
        load_prefs(&backend)
    };
    let (older, warning) = load(br#"{"schema":1,"volume":33,"discord":true}"#);
    assert_eq!(warning, None);
    assert!(older.discord);
    assert_eq!(older.discord_card, DiscordCard::default());
    // A file with only some of the choices keeps those.
    let (some, _) = load(br#"{"schema":1,"discordCard":{"cover":false}}"#);
    assert_eq!(
        some.discord_card,
        DiscordCard {
            cover: false,
            ..DiscordCard::default()
        }
    );
    // A choice from a newer build resets the card only.
    let (newer, warning) =
        load(br#"{"schema":1,"volume":44,"discord":true,"discordCard":{"time":"clock"}}"#);
    assert_eq!(warning, None);
    assert_eq!((newer.volume, newer.discord), (44, true));
    assert_eq!(newer.discord_card, DiscordCard::default());
}

#[test]
fn sound_choices_default_to_off_and_flat_and_an_older_file_loads_with_them() {
    let defaults = Preferences::default().sound;
    assert!(!defaults.eq_on);
    assert_eq!(defaults.preset, EqPreset::Flat);
    assert_eq!(defaults.custom, [0; 10]);
    assert_eq!(defaults.normalization, Normalization::Off);

    let mut backend = MemoryPrefsBackend::default();
    backend
        .write_atomic(br#"{"schema":1,"volume":33,"muted":false,"closeToTray":false}"#)
        .expect("write works");
    let (loaded, warning) = load_prefs(&backend);
    assert_eq!(warning, None);
    assert_eq!(loaded.sound, defaults);
    // A choice from a newer build resets only the output choices; the rest of the file stays.
    let mut newer = MemoryPrefsBackend::default();
    newer
        .write_atomic(
            br#"{"schema":1,"volume":44,"outputQuality":{"exclusive":true,"sampleRate":"384000"}}"#,
        )
        .expect("write works");
    let (kept, warning) = load_prefs(&newer);
    assert_eq!(warning, None);
    assert_eq!(kept.volume, 44);
    assert_eq!(
        kept.output_quality,
        banana_core::sound::OutputQuality::default()
    );
    // A file from before the output choices existed plays as before: shared mode, balanced resampler.
    assert_eq!(
        loaded.output_quality,
        banana_core::sound::OutputQuality::default()
    );
    assert_eq!(loaded.volume, 33);
}

#[test]
fn the_equalizer_curve_and_normalization_survive_a_restart() {
    let scratch = Scratch::new("sound");
    let mut backend = FileBackend::new(scratch.file("prefs.json"));
    let chosen = Preferences {
        sound: SoundSettings {
            eq_on: true,
            preset: EqPreset::Custom,
            custom: [4, 3, 2, 1, 0, -1, -2, -3, -4, 12],
            apple_eq: AppleEqualizer::Off,
            normalization: Normalization::Album,
            crossfade: true,
            crossfade_secs: 9,
        },
        ..Preferences::default()
    };
    save_prefs(&mut backend, &chosen).expect("save works");
    let raw = String::from_utf8(backend.read().unwrap().unwrap()).unwrap();
    assert!(raw.contains("\"eqOn\":true"), "{raw}");
    assert!(raw.contains("\"preset\":\"custom\""), "{raw}");
    assert!(raw.contains("\"appleEq\":\"off\""), "{raw}");
    assert!(raw.contains("\"normalization\":\"album\""), "{raw}");
    assert!(raw.contains("\"crossfade\":true"), "{raw}");
    assert!(raw.contains("\"crossfadeSecs\":9"), "{raw}");

    // A new process reads the same file.
    let reopened = FileBackend::new(scratch.file("prefs.json"));
    let (loaded, warning) = load_prefs(&reopened);
    assert_eq!(warning, None);
    assert_eq!(loaded.sound, chosen.sound);
    assert_eq!(loaded.sound.applied(), [4, 3, 2, 1, 0, -1, -2, -3, -4, 12]);
}

#[test]
fn a_named_preset_is_remembered_with_the_custom_curve_kept_beside_it() {
    let mut backend = MemoryPrefsBackend::default();
    let chosen = Preferences {
        sound: SoundSettings {
            eq_on: true,
            preset: EqPreset::BassBoost,
            custom: [1; 10],
            normalization: Normalization::Track,
            ..SoundSettings::default()
        },
        ..Preferences::default()
    };
    save_prefs(&mut backend, &chosen).unwrap();
    let (loaded, _) = load_prefs(&backend);
    assert_eq!(loaded.sound.preset, EqPreset::BassBoost);
    assert_eq!(loaded.sound.custom, [1; 10]);
    assert_eq!(loaded.sound.applied(), EqPreset::BassBoost.steps().unwrap());
}

#[test]
fn an_out_of_range_curve_is_clamped_on_load_and_on_save() {
    let mut backend = MemoryPrefsBackend::default();
    backend
        .write_atomic(
            br#"{"schema":1,"sound":{"eqOn":true,"preset":"custom","custom":[100,-100,0,0,0,0,0,0,0,127]}}"#,
        )
        .unwrap();
    let (loaded, warning) = load_prefs(&backend);
    assert_eq!(warning, None);
    assert_eq!(loaded.sound.custom, [24, -24, 0, 0, 0, 0, 0, 0, 0, 24]);

    let wild = Preferences {
        sound: SoundSettings {
            custom: [-128, 127, 0, 0, 0, 0, 0, 0, 0, 0],
            ..SoundSettings::default()
        },
        ..Preferences::default()
    };
    save_prefs(&mut backend, &wild).unwrap();
    let (again, _) = load_prefs(&backend);
    assert_eq!(again.sound.custom, [-24, 24, 0, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn a_file_with_an_unknown_preset_or_mode_falls_back_to_all_defaults() {
    for text in [
        &br#"{"schema":1,"sound":{"preset":"surround"}}"#[..],
        &br#"{"schema":1,"sound":{"normalization":"loud"}}"#[..],
        &br#"{"schema":1,"sound":{"custom":[1,2,3]}}"#[..],
    ] {
        let mut backend = MemoryPrefsBackend::default();
        backend.write_atomic(text).unwrap();
        let (loaded, warning) = load_prefs(&backend);
        assert_eq!(warning, Some(PrefsWarning::ResetToDefaults));
        assert_eq!(loaded, Preferences::reset());
    }
}

#[test]
fn legacy_partial_json_fills_missing_fields_with_defaults() {
    let mut backend = MemoryPrefsBackend::default();
    backend
        .write_atomic(br#"{"volume":55,"muted":true}"#)
        .expect("write works");
    let (loaded, warning) = load_prefs(&backend);
    assert_eq!(warning, None);
    assert_eq!(loaded.volume, 55);
    assert!(loaded.muted);
    assert_eq!(loaded.schema, 1);
    assert!(loaded.close_to_tray);
    assert!(
        loaded.prefer_embedded_art,
        "files written before the choice existed prefer the cover inside the file"
    );
    assert!(!loaded.watch_folders);
    assert_eq!(loaded.library_sync, LibrarySyncChoice::Ask);
    assert!(loaded.resume, "resuming is on until the user turns it off");
}

#[test]
fn unknown_fields_are_ignored_on_load_and_dropped_on_save() {
    let mut backend = MemoryPrefsBackend::default();
    backend
        .write_atomic(
            // `lastfmNowPlaying` was a switch in test builds of the Last.fm add-on; a file that still has it loads.
            br#"{"schema":1,"volume":80,"muted":false,"librarySync":"enabled","tourDismissed":true,"closeToTray":false,"accountId":"acct-1","token":"secret-value","queue":["a","b"],"lastfmNowPlaying":true}"#,
        )
        .expect("write works");
    let (loaded, warning) = load_prefs(&backend);
    assert_eq!(warning, None);
    assert_eq!(loaded.library_sync, LibrarySyncChoice::Enabled);
    assert_eq!(loaded.volume, 80);

    save_prefs(&mut backend, &loaded).expect("save works");
    let raw =
        String::from_utf8(backend.read().expect("read works").expect("bytes exist")).expect("utf8");
    assert!(raw.contains("\"schema\":1"));
    assert!(raw.contains("\"librarySync\":\"enabled\""));
    assert!(!raw.contains("accountId"));
    assert!(!raw.contains("secret-value"));
    assert!(!raw.contains("queue"));
    assert!(!raw.contains("lastfmNowPlaying"));
}

#[test]
fn volume_is_clamped_on_load_and_save() {
    let mut backend = MemoryPrefsBackend::default();
    backend
        .write_atomic(br#"{"schema":1,"volume":250}"#)
        .expect("write works");
    let (loaded, warning) = load_prefs(&backend);
    assert_eq!(warning, None);
    assert_eq!(loaded.volume, 100);

    let hot = Preferences {
        volume: 255,
        ..Preferences::default()
    };
    save_prefs(&mut backend, &hot).expect("save works");
    let raw =
        String::from_utf8(backend.read().expect("read works").expect("bytes exist")).expect("utf8");
    assert!(raw.contains("\"volume\":100"));
    let (reloaded, warning) = load_prefs(&backend);
    assert_eq!(warning, None);
    assert_eq!(reloaded.volume, 100);
}

#[test]
fn oversize_invalid_or_future_schema_resets_to_defaults() {
    let mut backend = MemoryPrefsBackend::default();
    let oversize = vec![b' '; MAX_PREFS_BYTES + 1];
    backend.write_atomic(&oversize).expect("write works");
    let (prefs, warning) = load_prefs(&backend);
    assert_eq!(prefs, Preferences::reset());
    assert_eq!(warning, Some(PrefsWarning::ResetToDefaults));

    backend.write_atomic(b"{ not json").expect("write works");
    let (prefs, warning) = load_prefs(&backend);
    assert_eq!(prefs, Preferences::reset());
    assert_eq!(warning, Some(PrefsWarning::ResetToDefaults));

    backend
        .write_atomic(br#"{"schema":2,"volume":10,"muted":true}"#)
        .expect("write works");
    let (prefs, warning) = load_prefs(&backend);
    assert_eq!(prefs, Preferences::reset());
    assert_eq!(warning, Some(PrefsWarning::ResetToDefaults));

    backend
        .write_atomic(br#"{"schema":1,"volume":"loud"}"#)
        .expect("write works");
    let (prefs, warning) = load_prefs(&backend);
    assert_eq!(prefs, Preferences::reset());
    assert_eq!(warning, Some(PrefsWarning::ResetToDefaults));
}

#[test]
fn a_file_that_cannot_be_used_leaves_online_lyrics_off() {
    let mut backend = MemoryPrefsBackend::default();
    assert!(load_prefs(&backend).0.online_lyrics, "on for a first start");
    backend
        .write_atomic(br#"{"schema":1,"volume":"0","onlineLyrics":false}"#)
        .expect("write works");
    let (prefs, warning) = load_prefs(&backend);
    assert_eq!(warning, Some(PrefsWarning::ResetToDefaults));
    assert!(!prefs.online_lyrics);
    assert_eq!(
        Preferences {
            online_lyrics: true,
            ..prefs
        },
        Preferences::default(),
        "only that switch differs"
    );
}

#[test]
fn a_reset_keeps_the_update_check_off_when_the_file_says_so() {
    let load = |bytes: &[u8]| {
        let mut backend = MemoryPrefsBackend::default();
        backend.write_atomic(bytes).expect("write works");
        load_prefs(&backend)
    };
    // A value this build does not know, and a file from a later schema.
    for bytes in [
        br#"{"schema":1,"librarySync":"later","onlineLyrics":true,"autoUpdate":false}"#.as_slice(),
        br#"{"schema":2,"autoUpdate":false}"#,
    ] {
        let (prefs, warning) = load(bytes);
        assert_eq!(warning, Some(PrefsWarning::ResetToDefaults));
        assert!(!prefs.auto_update);
        assert!(!prefs.online_lyrics, "lyrics stay off after any reset");
    }
    let (prefs, _) = load(b"not json");
    assert!(prefs.auto_update && !prefs.online_lyrics);
}

#[test]
fn a_reset_keeps_an_owed_apple_sign_out() {
    let mut backend = MemoryPrefsBackend::default();
    backend
        .write_atomic(br#"{"schema":1,"volume":"0","appleSignOutOwed":true,"appleSignedIn":true}"#)
        .expect("write works");
    let (prefs, warning) = load_prefs(&backend);
    assert_eq!(warning, Some(PrefsWarning::ResetToDefaults));
    assert!(prefs.apple_sign_out_owed);
    assert_eq!(prefs.apple_signed_in, Some(true));
    // A file that is not JSON says nothing: the player is asked, as at a first start.
    backend.write_atomic(b"{ not json").expect("write works");
    let (prefs, _) = load_prefs(&backend);
    assert!(!prefs.apple_sign_out_owed);
    assert_eq!(prefs.apple_signed_in, None);
}

#[test]
fn read_failure_resets_to_defaults_and_write_failure_propagates() {
    let failing = FailingBackend;
    let (prefs, warning) = load_prefs(&failing);
    assert_eq!(prefs, Preferences::reset());
    assert_eq!(warning, Some(PrefsWarning::ResetToDefaults));

    let mut failing = FailingBackend;
    assert!(save_prefs(&mut failing, &Preferences::default()).is_err());
}

/// A scratch folder under the system temp dir, removed on drop.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("banana-store-{}-{tag}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn file(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn media_keys_defaults_on_and_a_v1_file_without_it_still_loads() {
    assert!(Preferences::default().media_keys);
    let mut backend = MemoryPrefsBackend::default();
    backend
        .write_atomic(
            br#"{"schema":1,"volume":33,"muted":false,"librarySync":"skipped","tourDismissed":true,"closeToTray":false}"#,
        )
        .expect("write works");
    let (loaded, warning) = load_prefs(&backend);
    assert_eq!(warning, None);
    assert_eq!(loaded.schema, 1);
    assert_eq!(loaded.volume, 33);
    assert!(!loaded.close_to_tray);
    assert!(loaded.media_keys, "missing field takes its default");

    let off = Preferences {
        media_keys: false,
        ..loaded
    };
    save_prefs(&mut backend, &off).expect("save works");
    let raw =
        String::from_utf8(backend.read().expect("read works").expect("bytes exist")).expect("utf8");
    assert!(raw.contains("\"mediaKeys\":false"), "{raw}");
    assert!(raw.contains("\"schema\":1"), "{raw}");
}

#[test]
fn file_backend_round_trips_and_a_missing_file_is_none() {
    let scratch = Scratch::new("roundtrip");
    let mut backend = FileBackend::new(scratch.file("prefs.json"));
    assert_eq!(backend.read().expect("missing file is not an error"), None);
    let (prefs, warning) = load_prefs(&backend);
    assert_eq!((prefs, warning), (Preferences::default(), None));

    let changed = Preferences {
        volume: 12,
        close_to_tray: false,
        media_keys: false,
        ..Preferences::default()
    };
    save_prefs(&mut backend, &changed).expect("save creates the folder and the file");
    let reopened = FileBackend::new(scratch.file("prefs.json"));
    assert_eq!(load_prefs(&reopened), (changed, None));
}

#[test]
fn a_damaged_settings_file_is_copied_aside_and_stays() {
    let scratch = Scratch::new("damaged-copy");
    std::fs::create_dir_all(&scratch.0).expect("make the folder");
    let backend = FileBackend::new(scratch.file("prefs.json"));
    assert!(backend.keep_damaged_copy().is_err(), "nothing to copy");
    std::fs::write(scratch.file("prefs.json"), b"{ first").expect("write");
    backend.keep_damaged_copy().expect("copied");
    std::fs::write(scratch.file("prefs.json"), b"{ second").expect("write");
    backend.keep_damaged_copy().expect("copied again");
    assert_eq!(
        std::fs::read(scratch.file("prefs.json.damaged")).unwrap(),
        b"{ second",
        "one copy, the newest"
    );
    assert_eq!(
        std::fs::read(scratch.file("prefs.json")).unwrap(),
        b"{ second"
    );
    std::fs::write(
        scratch.file("prefs.json"),
        vec![b' '; MAX_PREFS_BYTES * 16 + 1],
    )
    .expect("write");
    assert!(backend.keep_damaged_copy().is_err(), "too large");
}

#[test]
fn file_backend_reopens_playlist_genres_and_keeps_the_newest_512() {
    let scratch = Scratch::new("playlist-genres");
    let path = scratch.file("prefs.json");
    let mut prefs = Preferences::default();
    let genre = "\u{1f3b5}".repeat(96);
    for index in 0..513 {
        let key = format!("local:{index:0250}");
        assert!(prefs.set_playlist_genre(key, Some(genre.clone())));
    }
    let apple_key = format!("apple:{}", "a".repeat(64));
    assert!(prefs.set_playlist_genre(apple_key.clone(), Some("Indie Rock".into())));
    save_prefs(&mut FileBackend::new(&path), &prefs).unwrap();

    let (reopened, warning) = load_prefs(&FileBackend::new(&path));
    assert_eq!(warning, None);
    assert_eq!(reopened.playlist_genres.len(), 512);
    assert_eq!(reopened.playlist_genre(&format!("local:{:0250}", 1)), None);
    assert_eq!(
        reopened.playlist_genre(&format!("local:{:0250}", 2)),
        Some(genre.as_str())
    );
    assert_eq!(reopened.playlist_genre(&apple_key), Some("Indie Rock"));
}

#[test]
fn lyrics_offsets_round_to_quarter_seconds_stay_within_ten_seconds_and_zero_removes_them() {
    let mut prefs = Preferences::default();
    let key = "local:l.00ff".to_owned();
    assert_eq!(prefs.lyrics_offset(&key), 0);
    for (asked, saved) in [
        (250, 250),
        (-250, -250),
        (124, 0),
        (125, 250),
        (-125, -250),
        (374, 250),
        (9_999, 10_000),
        (10_001, 10_000),
        (i32::MAX, 10_000),
        (i32::MIN, -10_000),
    ] {
        assert!(prefs.set_lyrics_offset(key.clone(), asked), "{asked}");
        assert_eq!(prefs.lyrics_offset(&key), saved, "{asked}");
    }
    assert!(prefs.set_lyrics_offset(key.clone(), 0));
    assert_eq!(prefs.lyrics_offset(&key), 0);
    assert!(prefs.lyrics_offsets.is_empty(), "0 keeps no entry");

    for bad in [
        String::new(),
        "x".repeat(257),
        "local:with space".into(),
        "local:\u{7}".into(),
        "local:\"quoted\"".into(),
        "local:back\\slash".into(),
        "local:caf\u{e9}".into(),
    ] {
        assert!(!prefs.set_lyrics_offset(bad.clone(), 500), "{bad:?}");
        assert_eq!(prefs.lyrics_offset(&bad), 0);
    }
    assert!(prefs.set_lyrics_offset("x".repeat(256), 500));
    assert!(prefs.set_lyrics_offset(
        "soundcloud:https://soundcloud.com/someone/a-made-up-song".into(),
        750
    ));
}

#[test]
fn lyrics_offsets_reopen_keep_the_newest_512_and_fit_beside_the_most_playlist_genres() {
    let scratch = Scratch::new("lyrics-offsets");
    let path = scratch.file("prefs.json");
    let mut prefs = Preferences::default();
    // The largest file there can be: every genre and every timing at its longest.
    let genre = "\u{1f3b5}".repeat(96);
    for index in 0..512 {
        assert!(prefs.set_playlist_genre(format!("local:{index:0250}"), Some(genre.clone())));
    }
    for index in 0..513 {
        assert!(prefs.set_lyrics_offset(format!("{index:0256}"), -10_000));
    }
    // Setting one again makes it the newest.
    assert!(prefs.set_lyrics_offset(format!("{:0256}", 1), 2_500));
    assert!(prefs.set_lyrics_offset(format!("{:0256}", 3), -10_000));
    save_prefs(&mut FileBackend::new(&path), &prefs).expect("the largest file still fits");

    let (reopened, warning) = load_prefs(&FileBackend::new(&path));
    assert_eq!(warning, None);
    assert_eq!(reopened.lyrics_offsets.len(), 512);
    assert_eq!(reopened.playlist_genres.len(), 512);
    assert_eq!(
        reopened.lyrics_offset(&format!("{:0256}", 0)),
        0,
        "the oldest went"
    );
    assert_eq!(reopened.lyrics_offset(&format!("{:0256}", 1)), 2_500);
    assert_eq!(reopened.lyrics_offset(&format!("{:0256}", 2)), -10_000);
    assert_eq!(
        reopened.lyrics_offsets.last().unwrap().0,
        format!("{:0256}", 3)
    );
}

#[test]
fn lyrics_offsets_load_from_older_files_and_drop_bad_entries() {
    let load = |bytes: &[u8]| {
        let mut backend = MemoryPrefsBackend::default();
        backend.write_atomic(bytes).expect("write works");
        load_prefs(&backend)
    };
    let (older, warning) = load(br#"{"schema":1,"volume":33}"#);
    assert_eq!(warning, None);
    assert!(older.lyrics_offsets.is_empty());

    let (loaded, warning) = load(
        br#"{"schema":1,"lyricsOffsets":[["local:a",260],["bad key",500],["local:b",0],["local:a",-99999],["spotify:c",1000]]}"#,
    );
    assert_eq!(warning, None);
    assert_eq!(
        loaded.lyrics_offsets,
        vec![
            ("local:a".to_owned(), -10_000),
            ("spotify:c".to_owned(), 1_000)
        ]
    );

    // A value this build cannot read drops the timings only, not the other settings.
    let (odd, warning) = load(br#"{"schema":1,"volume":33,"lyricsOffsets":[["local:a","soon"]]}"#);
    assert_eq!(warning, None);
    assert_eq!(odd.volume, 33);
    assert!(odd.lyrics_offsets.is_empty());
}

#[test]
fn file_backend_write_is_atomic_and_leaves_no_temp_file() {
    let scratch = Scratch::new("atomic");
    let mut backend = FileBackend::new(scratch.file("prefs.json"));
    backend.write_atomic(b"{\"first\":1}").expect("first write");
    backend
        .write_atomic(b"{\"second\":2}")
        .expect("overwrite replaces the file");
    assert_eq!(
        backend.read().expect("read works").as_deref(),
        Some(&b"{\"second\":2}"[..])
    );
    assert_eq!(scratch.names(), vec!["prefs.json".to_owned()]);

    // A failed write (the target is a directory) removes its temp file too.
    let blocked = scratch.file("blocked.json");
    std::fs::create_dir_all(&blocked).expect("make a directory at the target path");
    let mut blocked_backend = FileBackend::new(&blocked);
    assert!(blocked_backend.write_atomic(b"{}").is_err());
    assert_eq!(
        scratch.names(),
        vec!["blocked.json".to_owned(), "prefs.json".to_owned()]
    );
}

#[test]
fn file_backend_oversize_and_garbage_files_load_defaults_with_a_warning() {
    let scratch = Scratch::new("bad");
    let path = scratch.file("prefs.json");
    std::fs::create_dir_all(&scratch.0).expect("make the folder");

    // Oversize: only MAX_PREFS_BYTES + 1 bytes are ever read.
    std::fs::write(&path, vec![b' '; MAX_PREFS_BYTES * 4]).expect("write the file");
    let backend = FileBackend::new(&path);
    assert_eq!(
        backend.read().expect("read works").map(|bytes| bytes.len()),
        Some(MAX_PREFS_BYTES + 1)
    );
    assert_eq!(
        load_prefs(&backend),
        (Preferences::reset(), Some(PrefsWarning::ResetToDefaults))
    );

    // Garbage.
    for garbage in [&b"\xff\xfe\x00 not json"[..], b"{ not json", b""] {
        std::fs::write(&path, garbage).expect("write the file");
        assert_eq!(
            load_prefs(&FileBackend::new(&path)),
            (Preferences::reset(), Some(PrefsWarning::ResetToDefaults)),
            "{garbage:?}"
        );
    }

    // An unreadable path (a directory) is a read error: defaults with a warning.
    std::fs::remove_file(&path).expect("remove the file");
    std::fs::create_dir_all(&path).expect("make a directory at the path");
    assert_eq!(
        load_prefs(&FileBackend::new(&path)),
        (Preferences::reset(), Some(PrefsWarning::ResetToDefaults))
    );
}

#[test]
fn library_roots_round_trip_in_their_own_file() {
    let scratch = Scratch::new("roots");
    let mut backend = roots_backend(scratch.file("library.json"));
    assert_eq!(load_roots(&backend), (LibraryRoots::default(), None));

    let roots = LibraryRoots {
        schema: 1,
        roots: vec!["D:\\Music".to_owned(), "E:\\More Music".to_owned()],
    };
    save_roots(&mut backend, &roots).expect("save works");
    assert_eq!(
        load_roots(&roots_backend(scratch.file("library.json"))),
        (roots, None)
    );
    assert_eq!(scratch.names(), vec!["library.json".to_owned()]);
}

#[test]
fn library_roots_caps_are_16_folders_and_1024_bytes_each() {
    let ok = |roots: Vec<String>| LibraryRoots { schema: 1, roots };
    let at_cap = ok((0..MAX_LIBRARY_ROOTS)
        .map(|i| format!("D:\\{i:02}{}", "x".repeat(MAX_ROOT_BYTES - 5)))
        .collect());
    assert!(at_cap.roots.iter().all(|root| root.len() == MAX_ROOT_BYTES));
    assert!(at_cap.within_caps());

    let mut backend = MemoryPrefsBackend::default();
    // 16 roots of 1 KiB are 16 KiB: inside the file cap, and accepted.
    save_roots(&mut backend, &at_cap).expect("the cap itself is accepted");
    assert_eq!(load_roots(&backend), (at_cap.clone(), None));

    let too_many = ok((0..=MAX_LIBRARY_ROOTS)
        .map(|i| format!("D:\\{i}"))
        .collect());
    let too_long = ok(vec!["x".repeat(MAX_ROOT_BYTES + 1)]);
    let empty_root = ok(vec![String::new()]);
    for bad in [&too_many, &too_long, &empty_root] {
        assert!(save_roots(&mut MemoryPrefsBackend::default(), bad).is_err());
        // The same lists found on disk are discarded, not truncated.
        let mut disk = MemoryPrefsBackend::default();
        disk.write_atomic(&serde_json::to_vec(bad).unwrap())
            .expect("write works");
        assert_eq!(
            load_roots(&disk),
            (LibraryRoots::default(), Some(PrefsWarning::ResetToDefaults))
        );
    }
}

#[test]
fn library_roots_bad_files_load_the_empty_list_with_a_warning() {
    let scratch = Scratch::new("roots-bad");
    std::fs::create_dir_all(&scratch.0).expect("make the folder");
    let path = scratch.file("library.json");
    let reset = (LibraryRoots::default(), Some(PrefsWarning::ResetToDefaults));

    std::fs::write(&path, vec![b' '; MAX_ROOTS_FILE_BYTES * 2]).expect("write the file");
    assert_eq!(load_roots(&roots_backend(&path)), reset);
    for garbage in [
        &b"not json"[..],
        br#"{"schema":2,"roots":["D:\\a"]}"#,
        br#"{"schema":1,"roots":[1,2]}"#,
        br#"{"schema":1,"roots":"D:\\a"}"#,
    ] {
        std::fs::write(&path, garbage).expect("write the file");
        assert_eq!(load_roots(&roots_backend(&path)), reset, "{garbage:?}");
    }
    assert_eq!(load_roots(&FailingBackend), reset);
    assert!(save_roots(&mut FailingBackend, &LibraryRoots::default()).is_err());
}

#[test]
fn search_matches_token_prefixes_not_substrings() {
    let me = account("me");
    let mut index = SearchIndex::new(me.clone());
    let tracks = vec![
        track("c1", "Harbor", "North Hall", Some("Shoreline")),
        track("c2", "Harbor (Live)", "North Hall", Some("Live at Dusk")),
        track("c3", "Northbound", "Oren Grey", Some("Distance")),
        track("c4", "Low Tide", "North Hall", Some("Shoreline")),
    ];
    assert_eq!(index.insert_batch(&me, &tracks), 4);
    assert_eq!(index.len(), 4);
    assert!(!index.is_empty());

    let harbor = index.search("Harbor", 10);
    assert_eq!(harbor.len(), 2);
    assert_eq!(harbor[0].doc.index(), 0);
    assert_eq!(harbor[0].track.title.as_str(), "Harbor");
    assert_eq!(harbor[1].track.title.as_str(), "Harbor (Live)");

    // Token prefix: "nort" finds North / Northbound / Northbound's artist etc.
    let nort = index.search("nort", 10);
    assert!(nort.iter().any(|h| h.track.title.as_str() == "Northbound"));
    // Not substring search: "orth" finds nothing.
    assert!(index.search("orth", 10).is_empty());

    // "North Hall" requires both tokens.
    let north_hall = index.search("north hall", 10);
    let titles: Vec<&str> = north_hall.iter().map(|h| h.track.title.as_str()).collect();
    assert!(titles.contains(&"Harbor"));
    assert!(titles.contains(&"Low Tide"));
    assert!(titles.contains(&"Harbor (Live)"));
    assert!(!titles.contains(&"Northbound"));

    // Album tokens match too.
    let shore = index.search("shore", 10);
    assert_eq!(shore.len(), 2);
}

#[test]
fn search_scores_title_over_artist_over_album_with_exact_bonus() {
    let me = account("me");
    let mut index = SearchIndex::new(me.clone());
    let tracks = vec![
        track("c1", "Harborlight", "Someone", None),
        track("c2", "Other Song", "Harbor Band", Some("Elsewhere")),
        track("c3", "Another Song", "Nobody", Some("Harbor")),
        track("c4", "Harbor", "Nobody", None),
    ];
    assert_eq!(index.insert_batch(&me, &tracks), 4);
    let hits = index.search("harbor", 10);
    let titles: Vec<&str> = hits.iter().map(|h| h.track.title.as_str()).collect();
    assert_eq!(
        titles,
        vec!["Harbor", "Harborlight", "Other Song", "Another Song"]
    );
    assert_eq!(hits[0].score, 4, "title exact: 3 + 1");
    assert_eq!(hits[1].score, 3, "title prefix");
    assert_eq!(hits[2].score, 3, "artist exact: 2 + 1");
    assert_eq!(hits[3].score, 2, "album exact: 1 + 1");
}

#[test]
fn search_ties_keep_insertion_order_and_limit_applies() {
    let me = account("me");
    let mut index = SearchIndex::new(me.clone());
    let tracks = vec![
        track("c1", "Echo", "One", None),
        track("c2", "Echo", "Two", None),
        track("c3", "Echo", "Three", None),
    ];
    assert_eq!(index.insert_batch(&me, &tracks), 3);
    let all = index.search("echo", 10);
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].doc.index(), 0);
    assert_eq!(all[1].doc.index(), 1);
    assert_eq!(all[2].doc.index(), 2);
    let limited = index.search("echo", 2);
    assert_eq!(limited.len(), 2);
    assert_eq!(limited[0].doc.index(), 0);
    assert_eq!(index.search("echo", 0).len(), 0);
}

#[test]
fn search_ignores_empty_punctuation_queries_and_extra_tokens() {
    let me = account("me");
    let mut index = SearchIndex::new(me.clone());
    let tracks = vec![track(
        "c1",
        "Harbor Lights",
        "North Hall",
        Some("Shoreline"),
    )];
    assert_eq!(index.insert_batch(&me, &tracks), 1);
    assert!(index.search("", 10).is_empty());
    assert!(index.search("   ... ---", 10).is_empty());
    // Nine tokens: only the first eight count, so a ninth mismatch does not exclude.
    let hits = index.search("harbor lights north hall shoreline shor harb lig ZZZZZ", 10);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].score, 4 + 4 + 3 + 3 + 2 + 1 + 3 + 3);
}

#[test]
fn insert_handles_duplicates_account_scope_and_wipe() {
    let me = account("me");
    let other = account("other");
    let mut index = SearchIndex::new(me.clone());
    let first = vec![
        track("dup", "Harbor", "North Hall", None),
        track("dup", "Harbor Copy", "North Hall", None),
        track("c2", "Blue Hour", "Mira Vale", None),
    ];
    assert_eq!(index.insert_batch(&me, &first), 2);
    // Duplicate identity across batches is still indexed once.
    assert_eq!(
        index.insert_batch(&me, &[track("dup", "Again", "Someone", None)]),
        0
    );
    assert_eq!(index.len(), 2);
    // Another account is ignored.
    assert_eq!(
        index.insert_batch(&other, &[track("c9", "Harbor", "X", None)]),
        0
    );
    assert_eq!(index.len(), 2);
    let hits = index.search("harbor", 10);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].track.identity, first[0].identity);

    index.wipe_account_state(WipeReason::SignOut);
    assert!(index.is_empty());
    assert_eq!(index.len(), 0);
    assert!(index.search("harbor", 10).is_empty());
    // After a wipe the same identity can be indexed again.
    assert_eq!(
        index.insert_batch(&me, &[track("dup", "Harbor Reborn", "X", None)]),
        1
    );
}

#[test]
fn indexing_caps_at_max_docs_without_panic() {
    let me = account("me");
    let mut index = SearchIndex::new(me.clone());
    let mut indexed = 0usize;
    let mut next = 0usize;
    while next < SearchIndex::MAX_DOCS + 50 {
        let batch: Vec<TrackMeta> = (next..(next + 10_000).min(SearchIndex::MAX_DOCS + 50))
            .map(|i| TrackMeta {
                identity: TrackIdentity::Catalog(
                    CatalogId::new(format!("cap{i}")).expect("valid catalog id"),
                ),
                library_id: None,
                title: PlainText::sanitize(&format!("Track {i}")),
                artist: PlainText::sanitize("Bulk Artist"),
                album: None,
                duration_ms: None,
            })
            .collect();
        next += 10_000;
        indexed += index.insert_batch(&me, &batch);
    }
    assert_eq!(indexed, SearchIndex::MAX_DOCS);
    assert_eq!(index.len(), SearchIndex::MAX_DOCS);
    assert!(!index.search("track 99999", 5).is_empty());
}

fn synthetic_track(i: usize) -> TrackMeta {
    const WORDS: [&str; 24] = [
        "harbor",
        "north",
        "hall",
        "shoreline",
        "velvet",
        "sky",
        "golden",
        "hour",
        "night",
        "drive",
        "sunday",
        "slow",
        "blue",
        "light",
        "orbit",
        "first",
        "soft",
        "focus",
        "echo",
        "tide",
        "distance",
        "bloom",
        "ember",
        "quiet",
    ];
    let title = format!(
        "{} {} song {i}",
        WORDS[i % WORDS.len()],
        WORDS[(i * 7 + 3) % WORDS.len()]
    );
    let artist = format!("Artist {} {}", i % 997, WORDS[(i * 5) % WORDS.len()]);
    let album = Some(format!(
        "Album {} {}",
        i % 389,
        WORDS[(i * 11) % WORDS.len()]
    ));
    TrackMeta {
        identity: TrackIdentity::Catalog(CatalogId::new(format!("bench{i}")).expect("valid id")),
        library_id: None,
        title: PlainText::sanitize(&title),
        artist: PlainText::sanitize(&artist),
        album: album.as_deref().map(PlainText::sanitize),
        duration_ms: Some(200_000),
    }
}

#[test]
#[ignore = "release benchmark: cargo test --release -p banana-store -- --ignored"]
fn search_benchmark_50k_tracks_100_queries_p95_under_50ms() {
    let me = account("bench");
    let mut index = SearchIndex::new(me.clone());
    let tracks: Vec<TrackMeta> = (0..50_000).map(synthetic_track).collect();
    let start_build = Instant::now();
    let indexed = index.insert_batch(&me, &tracks);
    let build_ms = start_build.elapsed().as_millis();
    assert_eq!(indexed, 50_000);

    const WORDS: [&str; 24] = [
        "harbor", "north", "hall", "shore", "velvet", "sky", "gold", "hour", "night", "drive",
        "sunday", "slow", "blue", "light", "orbit", "first", "soft", "focus", "echo", "tide",
        "distance", "bloom", "ember", "quiet",
    ];
    let queries: Vec<String> = (0..100)
        .map(|q| {
            let w1 = WORDS[q % WORDS.len()];
            let artist = (q * 37) % 997;
            format!("{w1} artist {artist}")
        })
        .collect();
    assert_eq!(queries.len(), 100);

    let mut durations_us: Vec<u128> = Vec::with_capacity(queries.len());
    let mut total_hits = 0usize;
    for query in &queries {
        let start = Instant::now();
        let hits = index.search(query, 20);
        durations_us.push(start.elapsed().as_micros());
        total_hits += hits.len();
    }
    durations_us.sort_unstable();
    let p95_index = (durations_us.len() * 95).div_ceil(100).saturating_sub(1);
    let p95_us = durations_us[p95_index];
    let p95_ms = p95_us as f64 / 1000.0;
    assert!(total_hits > 0, "benchmark queries should hit some tracks");
    assert!(build_ms < 60_000, "index build took {build_ms} ms");
    assert!(
        p95_ms < 50.0,
        "p95 search latency {p95_ms:.3} ms exceeds 50 ms (build {build_ms} ms, total hits {total_hits})"
    );
}

#[test]
fn local_likes_toggle_contains_and_wipe() {
    let mut likes = LocalLikes::default();
    let catalog = TrackIdentity::Catalog(CatalogId::new("c1").expect("valid id"));
    assert!(!likes.contains(&catalog));
    assert!(likes.toggle(&catalog));
    assert!(likes.contains(&catalog));
    assert!(!likes.toggle(&catalog));
    assert!(!likes.contains(&catalog));
    let _ = likes.toggle(&catalog);
    likes.wipe_account_state(WipeReason::SignOut);
    assert!(!likes.contains(&catalog));
}

fn resume_state(songs: usize) -> ResumeState {
    let id = |n: usize| LocalId::from_bytes((n as u128).to_be_bytes());
    ResumeState {
        current: Some(id(0)),
        position_ms: 61_500,
        up_next: (1..=songs).map(id).collect(),
        auto: Vec::new(),
        related: Vec::new(),
        shuffle: true,
        repeat: RepeatMode::One,
    }
}

#[test]
fn the_playback_file_round_trips_beside_the_other_files_and_leaves_no_temp_file() {
    let scratch = Scratch::new("resume");
    let mut backend = resume_backend(&scratch.0);
    assert_eq!(backend.path(), scratch.file("playback.json"));
    assert_eq!(load_resume(&backend), None, "nothing saved yet");
    let state = resume_state(40);
    save_resume(&mut backend, &state).unwrap();
    assert_eq!(scratch.names(), ["playback.json"]);
    assert_eq!(load_resume(&resume_backend(&scratch.0)), Some(state));
    // The newest write wins, and removing the file is not an error when it is already gone.
    let newer = resume_state(2);
    save_resume(&mut backend, &newer).unwrap();
    assert_eq!(load_resume(&backend), Some(newer));
    backend.remove().unwrap();
    backend.remove().unwrap();
    assert_eq!(load_resume(&backend), None);
}

#[test]
fn a_broken_oversized_newer_or_overlong_playback_file_is_ignored() {
    let scratch = Scratch::new("resume-bad");
    let mut backend = resume_backend(&scratch.0);
    let good = serde_json::to_string(&serde_json::json!({
        "version": 1, "current": null, "positionMs": 0, "upNext": [], "shuffle": false, "repeat": "off"
    }))
    .unwrap();
    backend.write_atomic(good.as_bytes()).unwrap();
    assert!(load_resume(&backend).is_some());

    let id = "l.00000000000000000000000000000001";
    let wrong = |body: &str| {
        let mut backend = resume_backend(&scratch.0);
        backend.write_atomic(body.as_bytes()).unwrap();
        load_resume(&backend)
    };
    assert_eq!(wrong("not json"), None);
    assert_eq!(wrong(""), None);
    assert_eq!(wrong("[]"), None);
    // A newer file format is left alone, not guessed at.
    assert_eq!(
        wrong(
            r#"{"version":2,"current":null,"positionMs":0,"upNext":[],"shuffle":false,"repeat":"off"}"#
        ),
        None
    );
    // Ids that are not ours, a wrong type, and a missing field.
    assert_eq!(
        wrong(
            r#"{"version":1,"current":"x","positionMs":0,"upNext":[],"shuffle":false,"repeat":"off"}"#
        ),
        None
    );
    assert_eq!(
        wrong(&format!(
            r#"{{"version":1,"current":"{id}","positionMs":-1,"upNext":[],"shuffle":false,"repeat":"off"}}"#
        )),
        None
    );
    assert_eq!(wrong(r#"{"version":1,"current":null}"#), None);
    // Far too big: it is not even read whole.
    let big = format!(
        r#"{{"version":1,"current":null,"positionMs":0,"upNext":[{}],"shuffle":false,"repeat":"off"}}"#,
        vec![format!("\"{id}\""); 6_000].join(",")
    );
    assert!(big.len() > 192 * 1024);
    assert_eq!(wrong(&big), None);
    // Too many songs is refused when saving too, and the file on disk stays as it was.
    let mut backend = resume_backend(&scratch.0);
    backend.write_atomic(good.as_bytes()).unwrap();
    let error = save_resume(&mut backend, &resume_state(RESUME_QUEUE_CAP + 1)).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert!(load_resume(&backend).is_some());
    // The most it keeps still fits in the limit.
    let most = resume_state(RESUME_QUEUE_CAP);
    save_resume(&mut backend, &most).unwrap();
    assert_eq!(load_resume(&backend), Some(most));
}

#[test]
fn an_owed_apple_sign_out_is_kept_and_a_bad_mark_is_no_mark() {
    let mut backend = MemoryPrefsBackend::default();
    save_prefs(&mut backend, &Preferences::default()).unwrap();
    let raw = String::from_utf8(backend.read().unwrap().unwrap()).unwrap();
    assert!(!raw.contains("appleSignOutOwed"), "{raw}");
    let owed = Preferences {
        apple_sign_out_owed: true,
        volume: 33,
        ..Preferences::default()
    };
    save_prefs(&mut backend, &owed).unwrap();
    assert_eq!(load_prefs(&backend), (owed, None));
    backend
        .write_atomic(br#"{"schema":1,"volume":33,"appleSignOutOwed":"perhaps"}"#)
        .unwrap();
    let (loaded, warning) = load_prefs(&backend);
    assert_eq!(warning, None);
    assert_eq!((loaded.apple_sign_out_owed, loaded.volume), (false, 33));
}

#[test]
fn the_apple_sign_in_mark_is_kept_and_a_bad_one_is_not_known() {
    let mut backend = MemoryPrefsBackend::default();
    save_prefs(&mut backend, &Preferences::default()).unwrap();
    let raw = String::from_utf8(backend.read().unwrap().unwrap()).unwrap();
    assert!(!raw.contains("appleSignedIn"), "{raw}");
    for mark in [true, false] {
        let prefs = Preferences {
            apple_signed_in: Some(mark),
            ..Preferences::default()
        };
        save_prefs(&mut backend, &prefs).unwrap();
        assert_eq!(load_prefs(&backend), (prefs, None));
    }
    backend
        .write_atomic(br#"{"schema":1,"volume":33,"appleSignedIn":"perhaps"}"#)
        .unwrap();
    let (loaded, warning) = load_prefs(&backend);
    assert_eq!(warning, None);
    assert_eq!((loaded.apple_signed_in, loaded.volume), (None, 33));
}

#[test]
fn streamed_songs_start_at_the_highest_and_a_value_from_a_newer_banana_resets_only_that() {
    use banana_core::sound::StreamQuality;
    for file in [
        &br#"{"schema":1,"volume":44}"#[..],
        br#"{"schema":1,"volume":44,"streamQuality":{"highest":false,"spotify":"lossless"}}"#,
    ] {
        let mut backend = MemoryPrefsBackend::default();
        backend.write_atomic(file).expect("write works");
        let (prefs, warning) = load_prefs(&backend);
        assert_eq!(warning, None);
        assert_eq!(prefs.volume, 44);
        assert_eq!(prefs.stream_quality, StreamQuality::default());
    }
}

#[test]
fn a_quality_switch_under_a_name_this_build_does_not_know_starts_on_and_nothing_else_changes() {
    use banana_core::sound::{AppleQuality, SpotifyQuality, StreamQuality};
    let saved = Preferences {
        volume: 44,
        muted: true,
        output_device: Some("wasapi:example".into()),
        media_keys: false,
        watch_folders: true,
        dismissed_update: Some("9.0.0".into()),
        lyrics_offsets: vec![("local:l.0123".into(), 500)],
        stream_quality: StreamQuality {
            highest: false,
            spotify: SpotifyQuality::Kbps96,
            apple: AppleQuality::Kbps64,
        },
        ..Preferences::default()
    };
    let mut backend = MemoryPrefsBackend::default();
    save_prefs(&mut backend, &saved).expect("save works");
    let raw = String::from_utf8(backend.read().unwrap().unwrap()).unwrap();
    // Test builds saved the switch under another name.
    let old = raw.replacen("\"highest\"", "\"automatic\"", 1);
    assert_ne!(old, raw);
    backend.write_atomic(old.as_bytes()).expect("write works");
    let (loaded, warning) = load_prefs(&backend);
    assert_eq!(warning, None);
    let quality = loaded.stream_quality;
    assert_eq!((quality.spotify_kbps(), quality.apple_kbps()), (320, 256));
    let on = StreamQuality {
        highest: true,
        ..saved.stream_quality
    };
    assert_eq!(
        loaded,
        Preferences {
            stream_quality: on,
            ..saved
        }
    );
    // The next save writes the new name only.
    save_prefs(&mut backend, &loaded).expect("save works");
    let raw = String::from_utf8(backend.read().unwrap().unwrap()).unwrap();
    assert!(raw.contains("\"highest\"") && !raw.contains("\"automatic\""));
}
