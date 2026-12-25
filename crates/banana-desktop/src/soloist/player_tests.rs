//! The Soloist player against recorded commands, and the route against the fake Soloist.

use super::State;
use super::player::{Remote, SoloistPlayer, track_uri};
use super::protocol::{Command, Event, parse};
use super::route::{AddonPlayer, IDLE_LIMIT, MARK_FILE, SpotifyRoute};
use super::tests::{Out, fake_soloist, heard, launcher, paired, setup, write_port};
#[cfg(windows)]
use super::{
    Problem,
    route::{REMOVAL_FILE, ask_removal},
};
use crate::addons::{PLAY_TIMEOUT, SpotifyNews};
use banana_core::ids::{AddonTrackRef, EntryId, TrackIdentity};
use banana_core::player::{
    PlayerCommand, PlayerReport, PlayerWindow, UnavailableReason, WindowRev, WindowSlot,
};
use banana_core::track::{PlainText, TrackMeta};
use std::thread;
use std::time::{Duration, Instant};

const A: &str = "spotify:track:2JRo0gjbX4GrCqBYdRohoo";
const B: &str = "spotify:track:4uLU6hMCjMI75M1A2tKUQC";
const C: &str = "spotify:track:0VjIjW4GlUZAMYd2vXMi3b";
const NOW_MS: i64 = 1_800_000_000_000;

#[derive(Default)]
struct Sent {
    commands: Vec<Command>,
    down: bool,
}

impl Remote for Sent {
    fn send(&mut self, command: &Command) -> bool {
        if self.down {
            return false;
        }
        self.commands.push(command.clone());
        true
    }
}

impl Sent {
    fn take(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.commands)
    }
}

fn entry(raw: u64) -> EntryId {
    EntryId::from_raw(raw)
}

fn window_with(
    rev: u64,
    raw: u64,
    source: &str,
    id: &str,
    playing: bool,
    position_ms: u32,
) -> PlayerWindow {
    PlayerWindow {
        rev: WindowRev(rev),
        current: Some(WindowSlot {
            entry: entry(raw),
            track: TrackMeta {
                identity: TrackIdentity::Addon(AddonTrackRef::new(source, id).unwrap()),
                library_id: None,
                title: PlainText::sanitize("t"),
                artist: PlainText::sanitize("a"),
                album: None,
                duration_ms: None,
            },
        }),
        next: [None, None],
        playing,
        position_ms,
    }
}

fn window(rev: u64, raw: u64, id: &str, playing: bool) -> PlayerWindow {
    window_with(rev, raw, "spotify", id, playing, 0)
}

fn load(window: PlayerWindow) -> PlayerCommand {
    PlayerCommand::LoadWindow(window)
}

fn events(texts: &[&str]) -> Vec<Event> {
    texts.iter().map(|text| parse(text).unwrap()).collect()
}

fn track(uri: &str) -> String {
    format!(
        r#"{{"type":"track_changed","item":{{"uri":"{uri}","decorations":{{"playback":{{"duration_ms":200000}}}}}}}}"#
    )
}

fn status(status: &str) -> String {
    format!(r#"{{"type":"playback_changed","status":"{status}"}}"#)
}

/// A player that plays `A` as entry 1, started, with the commands and reports so far taken.
fn playing_a() -> (SoloistPlayer, Sent, Instant) {
    let mut player = SoloistPlayer::new(70);
    let mut sent = Sent::default();
    let now = Instant::now();
    player.player(&load(window(1, 1, A, true)), &mut sent, now, NOW_MS);
    player.heard(
        events(&[&track(A), &status("playing")]),
        &mut sent,
        now,
        NOW_MS,
    );
    sent.take();
    player.take_reports();
    (player, sent, now)
}

#[test]
fn the_first_song_activates_soloist_sets_the_volume_and_plays_the_uri() {
    let mut player = SoloistPlayer::new(70);
    let mut sent = Sent::default();
    let now = Instant::now();
    player.player(&load(window(1, 1, A, true)), &mut sent, now, NOW_MS);
    assert_eq!(
        sent.take(),
        [
            Command::Activate,
            Command::SetVolume(70),
            Command::Play(Some(A.into()))
        ]
    );
    assert_eq!(
        player.take_reports(),
        [PlayerReport::Accepted {
            rev: WindowRev(1),
            entry: entry(1)
        }]
    );
    player.heard(
        events(&[&track(A), &status("playing")]),
        &mut sent,
        now,
        NOW_MS,
    );
    assert_eq!(
        player.take_reports(),
        [
            PlayerReport::Duration {
                entry: entry(1),
                duration_ms: 200_000
            },
            PlayerReport::Started { entry: entry(1) },
            PlayerReport::Position {
                entry: entry(1),
                position_ms: 0
            },
        ]
    );
    // The next song needs no activate, and the song before is paused first.
    player.player(&load(window(2, 2, B, true)), &mut sent, now, NOW_MS);
    assert_eq!(
        sent.take(),
        [
            Command::Pause,
            Command::SetVolume(70),
            Command::Play(Some(B.into()))
        ]
    );
}

#[test]
fn a_late_event_from_the_song_before_is_ignored() {
    let (mut player, mut sent, now) = playing_a();
    player.player(&load(window(2, 2, B, true)), &mut sent, now, NOW_MS);
    player.take_reports();
    sent.take();
    // A is still what Soloist says it plays, then it stops: none of that is about B.
    player.heard(
        events(&[&track(A), &status("playing"), &status("idle"), &track(C)]),
        &mut sent,
        now,
        NOW_MS,
    );
    assert_eq!(player.take_reports(), []);
    assert_eq!(sent.take(), []);
    player.heard(
        events(&[&track(B), &status("playing")]),
        &mut sent,
        now,
        NOW_MS,
    );
    assert!(
        player
            .take_reports()
            .contains(&PlayerReport::Started { entry: entry(2) })
    );
}

#[test]
fn soloist_moving_on_by_itself_ends_the_song_and_is_paused_at_once() {
    let (mut player, mut sent, now) = playing_a();
    // Autoplay picked C after A.
    player.heard(
        events(&[&track(C), &status("playing")]),
        &mut sent,
        now,
        NOW_MS,
    );
    assert_eq!(sent.take(), [Command::Pause]);
    assert_eq!(
        player.take_reports(),
        [PlayerReport::Ended { entry: entry(1) }]
    );
}

#[test]
fn soloist_going_idle_after_the_song_ends_it() {
    let (mut player, mut sent, now) = playing_a();
    player.heard(events(&[&status("idle")]), &mut sent, now, NOW_MS);
    assert_eq!(
        player.take_reports(),
        [PlayerReport::Ended { entry: entry(1) }]
    );
    // Once ended, nothing more is reported for it.
    player.heard(
        events(&[&status("idle"), &track(C)]),
        &mut sent,
        now,
        NOW_MS,
    );
    assert_eq!(player.take_reports(), []);
}

#[test]
fn another_device_taking_over_shows_paused_and_banana_does_not_take_it_back() {
    let (mut player, mut sent, now) = playing_a();
    let later = NOW_MS + 30_000;
    player.heard(
        events(&[r#"{"type":"device_changed","is_active":false,"device_name":"Phone"}"#]),
        &mut sent,
        now,
        later,
    );
    assert_eq!(sent.take(), [], "Banana sends nothing");
    assert_eq!(
        player.take_reports(),
        [PlayerReport::Paused {
            entry: entry(1),
            position_ms: 30_000
        }]
    );
    // The phone's events are not Banana's song any more.
    player.heard(
        events(&[&track(C), &status("playing")]),
        &mut sent,
        now,
        later,
    );
    assert_eq!(player.take_reports(), []);
    assert_eq!(sent.take(), []);
    // Play in Banana takes it back, where it was.
    player.player(&PlayerCommand::Play, &mut sent, now, later);
    assert_eq!(
        sent.take(),
        [
            Command::Activate,
            Command::SetVolume(70),
            Command::Play(Some(A.into()))
        ]
    );
    player.heard(
        events(&[&track(A), &status("playing")]),
        &mut sent,
        now,
        later,
    );
    assert_eq!(sent.take(), [Command::Seek(30_000)]);
    assert!(
        player
            .take_reports()
            .contains(&PlayerReport::Started { entry: entry(1) })
    );
}

#[test]
fn a_pause_from_elsewhere_shows_paused() {
    let (mut player, mut sent, now) = playing_a();
    player.heard(
        events(&[r#"{"type":"position_sync","position":{"position_ms":5000,"timestamp_ms":1800000000000,"speed":0}}"#, &status("paused")]),
        &mut sent,
        now,
        NOW_MS,
    );
    assert_eq!(
        player.take_reports(),
        [
            PlayerReport::Position {
                entry: entry(1),
                position_ms: 5_000
            },
            PlayerReport::Paused {
                entry: entry(1),
                position_ms: 5_000
            },
        ]
    );
}

#[test]
fn pause_play_seek_and_volume_become_soloist_commands() {
    let (mut player, mut sent, now) = playing_a();
    player.player(&PlayerCommand::Pause, &mut sent, now, NOW_MS + 2_000);
    player.player(
        &PlayerCommand::Seek {
            position_ms: 60_000,
        },
        &mut sent,
        now,
        NOW_MS + 2_000,
    );
    player.player(&PlayerCommand::Play, &mut sent, now, NOW_MS + 2_000);
    player.player(
        &PlayerCommand::SetVolume {
            percent: 30,
            muted: false,
        },
        &mut sent,
        now,
        NOW_MS,
    );
    player.player(
        &PlayerCommand::SetVolume {
            percent: 30,
            muted: true,
        },
        &mut sent,
        now,
        NOW_MS,
    );
    assert_eq!(
        sent.take(),
        [
            Command::Pause,
            Command::Seek(60_000),
            Command::Play(None),
            Command::SetVolume(30),
            Command::SetVolume(0),
        ]
    );
    player.player(&PlayerCommand::ResetSession, &mut sent, now, NOW_MS);
    assert_eq!(sent.take(), [Command::Pause]);
    assert_eq!(player.entry(), None);
}

#[test]
fn a_song_loaded_paused_waits_for_play_and_starts_where_the_queue_was() {
    let mut player = SoloistPlayer::new(50);
    let mut sent = Sent::default();
    let now = Instant::now();
    player.player(
        &load(window_with(1, 1, "spotify", A, false, 42_000)),
        &mut sent,
        now,
        NOW_MS,
    );
    assert_eq!(sent.take(), []);
    player.player(&PlayerCommand::Play, &mut sent, now, NOW_MS);
    assert_eq!(sent.take().last(), Some(&Command::Play(Some(A.into()))));
    // Paused while Soloist is still getting there is not the listener's pause.
    player.heard(
        events(&[&track(A), &status("paused"), &status("playing")]),
        &mut sent,
        now,
        NOW_MS,
    );
    assert_eq!(sent.take(), [Command::Seek(42_000)]);
    let reports = player.take_reports();
    assert!(reports.contains(&PlayerReport::Position {
        entry: entry(1),
        position_ms: 42_000
    }));
    assert!(
        !reports
            .iter()
            .any(|r| matches!(r, PlayerReport::Paused { .. }))
    );
}

#[test]
fn a_song_that_does_not_start_in_time_or_is_refused_fails() {
    let mut player = SoloistPlayer::new(50);
    let mut sent = Sent::default();
    let now = Instant::now();
    player.player(&load(window(1, 1, A, true)), &mut sent, now, NOW_MS);
    player.take_reports();
    player.tick(
        &mut sent,
        now + PLAY_TIMEOUT - Duration::from_millis(1),
        NOW_MS,
    );
    assert_eq!(player.take_reports(), []);
    player.tick(&mut sent, now + PLAY_TIMEOUT, NOW_MS);
    let failed = PlayerReport::Failed {
        entry: entry(1),
        reason: UnavailableReason::AddonUnavailable,
    };
    assert_eq!(player.take_reports(), std::slice::from_ref(&failed));

    player.player(&load(window(2, 1, A, true)), &mut sent, now, NOW_MS);
    player.take_reports();
    player.heard(
        events(&[r#"{"type":"error","message":"track unavailable"}"#]),
        &mut sent,
        now,
        NOW_MS,
    );
    assert_eq!(player.take_reports(), std::slice::from_ref(&failed));

    // No connection to send on.
    sent.down = true;
    player.player(&load(window(3, 1, A, true)), &mut sent, now, NOW_MS);
    assert!(player.take_reports().contains(&failed));
    // An id that is no Spotify track.
    sent.down = false;
    player.player(
        &load(window(4, 1, "spotify:episode:x", true)),
        &mut sent,
        now,
        NOW_MS,
    );
    assert_eq!(player.take_reports(), [failed]);
}

#[test]
fn the_position_moves_on_between_soloists_reports() {
    let (mut player, mut sent, now) = playing_a();
    player.tick(&mut sent, now + Duration::from_millis(500), NOW_MS + 500);
    assert_eq!(player.take_reports(), []);
    player.tick(&mut sent, now + Duration::from_secs(1), NOW_MS + 1_000);
    assert_eq!(
        player.take_reports(),
        [PlayerReport::Position {
            entry: entry(1),
            position_ms: 1_000
        }]
    );
    // Never past the end.
    player.tick(&mut sent, now + Duration::from_secs(2), NOW_MS + 900_000);
    assert_eq!(
        player.take_reports(),
        [PlayerReport::Position {
            entry: entry(1),
            position_ms: 200_000
        }]
    );
}

#[test]
fn track_ids_become_spotify_uris() {
    assert_eq!(track_uri(A).as_deref(), Some(A));
    assert_eq!(track_uri("2JRo0gjbX4GrCqBYdRohoo").as_deref(), Some(A));
    assert_eq!(track_uri("spotify:track:short"), None);
    assert_eq!(track_uri("spotify:track:2JRo0gjbX4GrCqBYdRoho!"), None);
}

// The route.

#[derive(Default)]
struct AddonSide(Vec<PlayerCommand>);

impl AddonPlayer for AddonSide {
    fn player(&mut self, command: &PlayerCommand, _now: Instant) {
        self.0.push(command.clone());
    }
}

fn failed(raw: u64) -> PlayerReport {
    PlayerReport::Failed {
        entry: entry(raw),
        reason: UnavailableReason::AddonUnavailable,
    }
}

/// Spotify refused the song that is queue entry `raw`; each entry is another song.
fn refusal(raw: u64) -> SpotifyNews {
    SpotifyNews::Refused {
        entry: entry(raw),
        track: format!("made-up-{raw}"),
    }
}

#[test]
fn two_different_refused_songs_before_any_song_played_mark_the_account_and_ask_for_setup() {
    let setup = setup("route-mark");
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    assert!(!route.view().refused && !route.view().needs_setup);
    route.from_addons(vec![failed(1)], vec![refusal(1)], Instant::now());
    // The same song tried again counts once, also after a restart.
    route.from_addons(vec![failed(1)], vec![refusal(1)], Instant::now());
    assert!(!route.view().refused);
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    route.from_addons(vec![failed(1)], vec![refusal(1)], Instant::now());
    assert!(!route.view().refused);
    let reports = route.from_addons(vec![failed(2)], vec![refusal(2)], Instant::now());
    // Nothing is set up, so the add-on's failure stands.
    assert_eq!(reports, [failed(2)]);
    let view = route.view();
    assert!(view.refused && view.needs_setup);
    assert_eq!(view.soloist.state, State::NotSetUp);
    let mark = std::fs::read_to_string(setup.dir.join(MARK_FILE)).unwrap();
    assert!(mark.starts_with(r#"{"refused":true,"played":false,"refusedSongs":["#));
    assert!(!mark.contains("made-up"), "no song is named");
    // "Not now" holds until the next start.
    route.close_guide();
    assert!(!route.view().needs_setup);
    let mut again = SpotifyRoute::new(&setup.dir, launcher(&setup));
    assert!(again.view().refused && again.view().needs_setup);
    // Off: no guide.
    again.soloist_mut().set_use(false);
    assert!(!again.view().needs_setup);
    again.soloist_mut().set_use(true);
    // Sign-out removes the mark.
    again.from_addons(Vec::new(), vec![SpotifyNews::SignedOut], Instant::now());
    assert!(!again.view().refused);
    assert!(!setup.dir.join(MARK_FILE).exists());
    assert_eq!(setup.runs.count(), 0, "nothing was started");
}

#[test]
fn an_account_that_played_before_is_marked_after_three_different_refused_songs_in_a_row() {
    let setup = setup("route-row");
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    let now = Instant::now();
    let refused = |raw| vec![refusal(raw)];
    route.from_addons(Vec::new(), vec![SpotifyNews::Played], now);
    route.from_addons(Vec::new(), refused(1), now);
    route.from_addons(Vec::new(), refused(2), now);
    route.from_addons(Vec::new(), vec![SpotifyNews::Played], now);
    route.from_addons(Vec::new(), refused(3), now);
    route.from_addons(Vec::new(), refused(4), now);
    route.from_addons(Vec::new(), refused(4), now);
    assert!(!route.view().refused);
    // The count and "has played" last across a restart.
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    route.from_addons(Vec::new(), refused(5), now);
    assert!(route.view().refused, "the third different song in a row");
    // A song that plays through the add-on clears the mark and the row.
    route.from_addons(Vec::new(), vec![SpotifyNews::Played], now);
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    assert!(!route.view().refused && !route.view().needs_setup);
    route.from_addons(Vec::new(), refused(6), now);
    route.from_addons(Vec::new(), refused(7), now);
    assert!(!route.view().refused);
    route.from_addons(Vec::new(), vec![SpotifyNews::SignedOut], now);
    assert!(!setup.dir.join(MARK_FILE).exists());
}

#[test]
fn nothing_is_written_before_a_song_plays_or_is_refused() {
    let setup = setup("route-quiet");
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    route.from_addons(Vec::new(), vec![SpotifyNews::SignedOut], Instant::now());
    route.poll(Instant::now());
    assert!(!setup.dir.join(MARK_FILE).exists());
}

#[test]
fn play_on_a_song_that_plays_already_sets_no_deadline() {
    let (mut player, mut sent, now) = playing_a();
    player.player(&PlayerCommand::Play, &mut sent, now, NOW_MS);
    player.tick(&mut sent, now + PLAY_TIMEOUT, NOW_MS);
    assert!(
        !player
            .take_reports()
            .iter()
            .any(|r| matches!(r, PlayerReport::Failed { .. }))
    );
}

#[test]
fn without_a_mark_spotify_songs_stay_with_the_add_on() {
    let setup = setup("route-addon");
    let _ = paired(&setup);
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    let mut addons = AddonSide::default();
    let now = Instant::now();
    route.poll(now);
    let command = load(window(1, 1, A, true));
    route.player(&command, &mut addons, now);
    route.player(&PlayerCommand::Pause, &mut addons, now);
    assert_eq!(addons.0, [command, PlayerCommand::Pause]);
    assert_eq!(route.take_reports(), []);
    assert_eq!(
        setup.runs.count(),
        3,
        "only the setup runs: Soloist was not started"
    );
}

/// Polls the route with real time until Soloist is ready.
fn route_ready(route: &mut SpotifyRoute) {
    let until = Instant::now() + Duration::from_secs(5);
    while route.view().soloist.state != State::Ready {
        assert!(Instant::now() < until, "still {:?}", route.view());
        route.poll(Instant::now());
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_song_through_the_add_on_stops_a_soloist_that_runs_for_nothing() {
    let setup = setup("route-unmark");
    let _ = paired(&setup);
    std::fs::write(setup.dir.join(MARK_FILE), r#"{"refused":true}"#).unwrap();
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    let fake = fake_soloist(true);
    route.soloist_mut().start(Instant::now()).unwrap();
    write_port(&setup, fake.port);
    route_ready(&mut route);
    route.from_addons(Vec::new(), vec![SpotifyNews::Played], Instant::now());
    assert_eq!(route.view().soloist.state, State::Stopped);
    route.poll(Instant::now());
    assert_eq!(route.view().soloist.state, State::Stopped);
}

#[test]
fn a_song_soloist_plays_is_not_cut_off_when_the_mark_clears() {
    let setup = setup("route-unmark-playing");
    let _ = paired(&setup);
    std::fs::write(setup.dir.join(MARK_FILE), r#"{"refused":true}"#).unwrap();
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    let fake = fake_soloist(true);
    route.soloist_mut().start(Instant::now()).unwrap();
    write_port(&setup, fake.port);
    route_ready(&mut route);
    let mut addons = AddonSide::default();
    let now = Instant::now();
    route.player(&load(window(1, 1, A, true)), &mut addons, now);
    route.from_addons(Vec::new(), vec![SpotifyNews::Played], now);
    assert_eq!(route.view().soloist.state, State::Ready);
    // The queue changes around the same song: it stays where it is.
    route.player(&load(window(2, 1, A, true)), &mut addons, now);
    assert_eq!(route.view().soloist.state, State::Ready);
    // The next song goes to the add-on, and Soloist stops.
    let next = load(window(3, 2, A, true));
    route.player(&next, &mut addons, now);
    assert_eq!(addons.0.last(), Some(&next));
    assert_eq!(route.view().soloist.state, State::Stopped);
}

#[test]
fn a_marked_account_gets_soloist_started_and_its_songs_played_there() {
    let setup = setup("route-soloist");
    let _ = paired(&setup);
    std::fs::write(setup.dir.join(MARK_FILE), r#"{"refused":true}"#).unwrap();
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    let fake = fake_soloist(true);
    // A marked account alone starts nothing: a song has to need it.
    route.poll(Instant::now());
    assert_eq!(route.view().soloist.state, State::Stopped);
    route.soloist_mut().start(Instant::now()).unwrap();
    write_port(&setup, fake.port);
    route_ready(&mut route);
    let mut addons = AddonSide::default();
    let now = Instant::now();
    route.player(
        &PlayerCommand::SetVolume {
            percent: 55,
            muted: false,
        },
        &mut addons,
        now,
    );
    route.player(&load(window(1, 1, A, true)), &mut addons, now);
    assert_eq!(
        addons.0,
        [
            PlayerCommand::SetVolume {
                percent: 55,
                muted: false
            },
            PlayerCommand::ResetSession
        ],
        "the add-on lets go of whatever it had"
    );
    let commands = heard(&fake, 3);
    assert!(commands[0].contains(r#""command":"activate""#));
    assert!(commands[1].contains(r#""volume":55"#));
    assert!(commands[2].contains(A));
    assert_eq!(
        route.take_reports(),
        [PlayerReport::Accepted {
            rev: WindowRev(1),
            entry: entry(1)
        }]
    );
    fake.out.send(Out::Text(track(A))).unwrap();
    fake.out.send(Out::Text(status("playing"))).unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    let mut reports = Vec::new();
    while !reports.contains(&PlayerReport::Started { entry: entry(1) }) {
        assert!(Instant::now() < until, "only {reports:?}");
        route.poll(Instant::now());
        reports.extend(route.take_reports());
        thread::sleep(Duration::from_millis(5));
    }
    // A song from another source goes to the add-on, and Soloist is paused.
    let other = load(window_with(2, 2, "s2", "track-1", true, 0));
    route.player(&other, &mut addons, now);
    assert_eq!(addons.0.last(), Some(&other));
    assert!(heard(&fake, 4)[3].contains(r#""command":"pause""#));
}

#[test]
fn a_ready_soloist_takes_over_the_song_spotify_refused() {
    let setup = setup("route-handover");
    let _ = paired(&setup);
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    let fake = fake_soloist(true);
    route.soloist_mut().start(Instant::now()).unwrap();
    write_port(&setup, fake.port);
    route_ready(&mut route);
    let mut addons = AddonSide::default();
    let now = Instant::now();
    // Not marked yet, with one other song refused: the add-on gets the song, and Spotify refuses its key too.
    route.from_addons(Vec::new(), vec![refusal(9)], now);
    route.player(&load(window(1, 1, A, true)), &mut addons, now);
    assert_eq!(addons.0.len(), 1);
    let reports = route.from_addons(
        vec![
            PlayerReport::Accepted {
                rev: WindowRev(1),
                entry: entry(1),
            },
            failed(1),
        ],
        vec![refusal(1)],
        now,
    );
    assert_eq!(
        reports,
        [PlayerReport::Accepted {
            rev: WindowRev(1),
            entry: entry(1)
        }],
        "the failure is dropped: Soloist plays the song"
    );
    assert!(heard(&fake, 3)[2].contains(A));
    assert_eq!(route.take_reports(), [], "no second Accepted");
    assert!(route.view().refused && !route.view().needs_setup);
}

#[test]
fn soloist_going_away_under_a_song_fails_it() {
    let setup = setup("route-gone");
    let _ = paired(&setup);
    std::fs::write(setup.dir.join(MARK_FILE), r#"{"refused":true}"#).unwrap();
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    let fake = fake_soloist(true);
    route.soloist_mut().start(Instant::now()).unwrap();
    write_port(&setup, fake.port);
    route_ready(&mut route);
    let mut addons = AddonSide::default();
    route.player(&load(window(1, 1, A, true)), &mut addons, Instant::now());
    route.take_reports();
    setup.runs.end_last(1);
    route.poll(Instant::now());
    assert_eq!(route.take_reports(), [failed(1)]);
    // It ended by itself, so it is not started again until the listener acts.
    route.poll(Instant::now());
    assert_eq!(route.view().soloist.state, State::Stopped);
}

#[test]
fn uninstalling_the_add_on_removes_soloist_and_keeps_the_switch_off() {
    let setup = setup("route-uninstall");
    let folder = setup.dir.join(super::FOLDER);
    let key = folder.join("data").join("made-up-key");
    std::fs::create_dir_all(key.parent().unwrap()).unwrap();
    std::fs::write(&key, "made up").unwrap();

    // Turning it off removes nothing.
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    route.soloist_mut().set_use(false);
    assert!(key.exists());
    route.from_addons(Vec::new(), vec![SpotifyNews::Uninstalled], Instant::now());
    assert!(!key.exists());
    assert!(!route.view().soloist.use_soloist);
    assert_eq!(route.view().soloist.problem, None);
}

#[cfg(windows)]
#[test]
fn a_removal_that_fails_says_so_and_is_tried_again_at_the_next_start() {
    use std::os::windows::fs::OpenOptionsExt;
    let setup = setup("route-uninstall-held");
    let key = setup
        .dir
        .join(super::FOLDER)
        .join("data")
        .join("made-up-key");
    std::fs::create_dir_all(key.parent().unwrap()).unwrap();
    std::fs::write(&key, "made up").unwrap();
    // No sharing, so the file can't be deleted while it is open.
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&key)
        .unwrap();

    ask_removal(&setup.dir);
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    assert_eq!(route.view().soloist.problem, Some(Problem::RemoveFailed));
    // A cancelled pairing does not hide it.
    route.soloist_mut().clear_problem();
    assert_eq!(route.view().soloist.problem, Some(Problem::RemoveFailed));
    assert!(setup.dir.join(REMOVAL_FILE).exists());
    drop(held);

    let again = SpotifyRoute::new(&setup.dir, launcher(&setup));
    assert_eq!(again.view().soloist.problem, None);
    assert!(!key.exists());
    assert!(!setup.dir.join(REMOVAL_FILE).exists());
}

#[test]
fn soloist_stops_after_half_an_hour_and_a_paused_song_goes_back_to_the_add_on_first() {
    let setup = setup("route-idle");
    let _ = paired(&setup);
    std::fs::write(setup.dir.join(MARK_FILE), r#"{"refused":true}"#).unwrap();
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    let fake = fake_soloist(true);
    route.soloist_mut().start(Instant::now()).unwrap();
    write_port(&setup, fake.port);
    route_ready(&mut route);
    let mut addons = AddonSide::default();
    let now = Instant::now();
    route.player(&load(window(1, 1, A, true)), &mut addons, now);
    fake.out.send(Out::Text(track(A))).unwrap();
    fake.out.send(Out::Text(status("playing"))).unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    while !route
        .take_reports()
        .iter()
        .any(|report| matches!(report, PlayerReport::Started { .. }))
    {
        assert!(Instant::now() < until);
        route.poll(Instant::now());
        thread::sleep(Duration::from_millis(5));
    }
    // A playing song keeps it, however long.
    route.poll(now + IDLE_LIMIT * 2);
    assert_eq!(route.view().soloist.state, State::Ready);
    let paused_at = now + IDLE_LIMIT * 2;
    route.player(&PlayerCommand::Pause, &mut addons, paused_at);
    route.player(
        &PlayerCommand::Seek {
            position_ms: 42_000,
        },
        &mut addons,
        paused_at,
    );
    route.poll(paused_at + IDLE_LIMIT - Duration::from_secs(1));
    assert_eq!(route.view().soloist.state, State::Ready);
    route.poll(paused_at + IDLE_LIMIT);
    assert_eq!(route.view().soloist.state, State::Stopped);
    // Play: the add-on gets the same song at the same place first.
    addons.0.clear();
    route.player(&PlayerCommand::Play, &mut addons, paused_at + IDLE_LIMIT);
    let [PlayerCommand::LoadWindow(loaded)] = addons.0.as_slice() else {
        panic!("{:?}", addons.0);
    };
    assert!(loaded.playing);
    assert_eq!(loaded.position_ms, 42_000);
    assert_eq!(
        loaded.current.as_ref().map(|slot| slot.entry),
        Some(entry(1))
    );
    // Refused again, Soloist starts and takes it.
    route.from_addons(Vec::new(), vec![refusal(1)], Instant::now());
    assert_eq!(route.view().soloist.state, State::Starting);
}

#[test]
fn codes_saved_without_a_salt_are_dropped_and_each_file_has_its_own() {
    let setup = setup("route-salt");
    std::fs::write(
        setup.dir.join(MARK_FILE),
        r#"{"played":false,"refusedSongs":["0000000000000000"]}"#,
    )
    .unwrap();
    let mut route = SpotifyRoute::new(&setup.dir, launcher(&setup));
    route.from_addons(Vec::new(), vec![refusal(1)], Instant::now());
    assert!(!route.view().refused);
    let read = || std::fs::read_to_string(setup.dir.join(MARK_FILE)).unwrap();
    let first = read();
    assert!(!first.contains("0000000000000000") && first.contains(r#""salt":""#));
    route.from_addons(Vec::new(), vec![SpotifyNews::SignedOut], Instant::now());
    route.from_addons(Vec::new(), vec![refusal(1)], Instant::now());
    assert_ne!(read(), first, "another salt, so another code");
}
