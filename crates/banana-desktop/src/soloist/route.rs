//! Which player gets a Spotify song: the add-on, or Soloist for an account whose songs Spotify refuses.
//!
//! The add-on plays. Only a refused key counts as a refusal. The account is marked as refused after
//! [`REFUSED_FIRST`] different songs are refused in a row when no song has ever played for it, or [`REFUSED_IN_ROW`]
//! when songs have played before. A song that plays through the add-on ends the row and clears the mark; a Soloist
//! song doesn't count. The mark names no account and goes away on sign-out. For a marked account with "Use Soloist"
//! on:
//! - Soloist ready: Soloist plays, the refused song included.
//! - Soloist set up but not running: it starts, and the refused song waits for it a little. Nothing else starts it.
//! - Not set up: the view says `needsSetup`, for the guide, until "Not now".
//!
//! Soloist stops after [`IDLE_LIMIT`] without a song playing on it, so that its open port doesn't stay. The add-on
//! then gets the next song first again. A song left paused goes back to the add-on with its position.

use super::player::SoloistPlayer;
use super::runner::{Launcher, Soloist, State, View};
use crate::addons::{Addons, PLAY_TIMEOUT, SpotifyNews};
use crate::core_thread::log_line;

/// The add-on side of playback: the supervisor, or a list in tests.
pub trait AddonPlayer {
    fn player(&mut self, command: &PlayerCommand, now: Instant);
}

impl AddonPlayer for Addons {
    fn player(&mut self, command: &PlayerCommand, now: Instant) {
        Self::player(self, command, now);
    }
}
use banana_core::ids::{EntryId, TrackIdentity};
use banana_core::player::{PlayerCommand, PlayerReport, PlayerWindow, UnavailableReason};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{fs, io};

/// The source of the Spotify add-on's tracks.
pub const SPOTIFY_SOURCE: &str = "spotify";
/// Banana's note that Spotify refuses the signed-in account, in Banana's data folder beside the Soloist folder.
pub const MARK_FILE: &str = "spotify-refused.json";
/// There from an uninstall of the Spotify add-on until Soloist is removed, so a removal that fails or is cut short by
/// Banana closing is tried again.
pub const REMOVAL_FILE: &str = "soloist-remove-pending";

/// Notes that the Spotify add-on was uninstalled, so Soloist has to go too.
pub fn ask_removal(data_dir: &Path) {
    let _ = fs::write(data_dir.join(REMOVAL_FILE), []);
}

/// Drops a removal that is still waiting: the Spotify add-on was installed again.
pub fn cancel_removal(data_dir: &Path) {
    let _ = fs::remove_file(data_dir.join(REMOVAL_FILE));
}
/// Different songs refused in a row that mark an account that has played songs before.
pub const REFUSED_IN_ROW: usize = 3;
/// The same for an account no song has ever played for.
pub const REFUSED_FIRST: usize = 2;
/// How long Soloist stays running with no song playing on it.
pub const IDLE_LIMIT: Duration = Duration::from_secs(30 * 60);

/// What Banana knows about the signed-in Spotify account's refusals. No account name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Mark {
    refused: bool,
    /// A song has played through the add-on.
    played: bool,
    /// A code for each of the different songs refused in a row, at most [`REFUSED_IN_ROW`]. See [`song_code`].
    refused_songs: Vec<String>,
    /// Random, so that the codes can't be matched against a list of songs.
    #[serde(skip_serializing_if = "Option::is_none")]
    salt: Option<String>,
}

/// Tells two refused songs apart without keeping which songs they were.
fn song_code(salt: &str, track: &str) -> String {
    Sha256::digest([salt.as_bytes(), track.as_bytes()].concat())[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// 16 bytes from the keys the standard library seeds its hash maps with, which come from Windows' random numbers.
fn new_salt() -> String {
    let random = |n: u8| RandomState::new().hash_one(n);
    format!("{:016x}{:016x}", random(0), random(1))
}

/// Soloist's view for Settings and the guide, with what the route adds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteView {
    #[serde(flatten)]
    pub soloist: View,
    /// Spotify refuses this account's songs through the add-on.
    pub refused: bool,
    /// Refused, "Use Soloist" on and Soloist not set up: show the guide, unless it was closed since Banana started.
    pub needs_setup: bool,
}

/// Sends Spotify songs to the add-on or to Soloist, and keeps the refusal mark.
pub struct SpotifyRoute {
    soloist: Soloist,
    player: SoloistPlayer,
    /// [`REMOVAL_FILE`] in Banana's data folder.
    removal_path: PathBuf,
    mark_path: PathBuf,
    mark: Mark,
    /// "Not now" in the guide, until Banana starts again.
    guide_closed: bool,
    /// When a song last played on Soloist, or it last wasn't running.
    used_at: Instant,
    /// Soloist was stopped under a paused song: the next Play loads it into the add-on again.
    parked: bool,
    /// The last window with a Spotify song now, as the router sent it, kept up with play, pause and seek.
    window: Option<PlayerWindow>,
    /// Soloist has the current song.
    on_soloist: bool,
    /// A refused song that waits for Soloist to get ready, until then.
    waiting: Option<(EntryId, Instant)>,
    reports: Vec<PlayerReport>,
    shown: Option<RouteView>,
}

impl std::fmt::Debug for SpotifyRoute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpotifyRoute")
            .field("soloist", &self.soloist)
            .field("on_soloist", &self.on_soloist)
            .finish_non_exhaustive()
    }
}

impl SpotifyRoute {
    /// `data_dir` is Banana's data folder. Reads the mark and Soloist's settings; starts nothing.
    pub fn new(data_dir: &Path, launcher: Box<dyn Launcher>) -> Self {
        let removal_path = data_dir.join(REMOVAL_FILE);
        let mark_path = data_dir.join(MARK_FILE);
        let mark = fs::read(&mark_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut route = Self {
            removal_path,
            soloist: Soloist::new(data_dir.join(super::FOLDER), launcher),
            player: SoloistPlayer::new(100),
            mark_path,
            mark,
            guide_closed: false,
            used_at: Instant::now(),
            parked: false,
            window: None,
            on_soloist: false,
            waiting: None,
            reports: Vec::new(),
            shown: None,
        };
        if route.removal_path.exists() {
            route.remove_after_uninstall();
        }
        route
    }

    /// Stops Soloist and deletes everything of it but the "Use Soloist" choice: Remove in Settings, and an uninstall of
    /// the Spotify add-on. When a file stays, the view's `problem` says so.
    pub fn remove_soloist(&mut self) -> io::Result<()> {
        if std::mem::take(&mut self.on_soloist) {
            self.player.fail(&mut self.soloist);
        }
        self.waiting = None;
        self.soloist.remove()?;
        self.player.soloist_stopped();
        let _ = fs::remove_file(&self.removal_path);
        Ok(())
    }

    fn remove_after_uninstall(&mut self) {
        if let Err(error) = self.remove_soloist() {
            log_line(&format!("soloist removal failed kind={:?}", error.kind()));
        }
    }

    /// The listener's Soloist, for the setup steps in Settings and the guide.
    pub fn soloist_mut(&mut self) -> &mut Soloist {
        &mut self.soloist
    }

    /// "Not now" in the guide.
    pub fn close_guide(&mut self) {
        self.guide_closed = true;
    }

    pub fn view(&self) -> RouteView {
        let refused = self.mark.refused;
        RouteView {
            soloist: self.soloist.view(),
            refused,
            needs_setup: refused
                && self.soloist.wanted()
                && !self.soloist.is_set_up()
                && !self.guide_closed,
        }
    }

    /// Makes the next [`SpotifyRoute::take_view`] give the view even when nothing changed, for a page that asks.
    pub fn show_again(&mut self) {
        self.shown = None;
    }

    /// The view, when it changed since the last call.
    pub fn take_view(&mut self) -> Option<RouteView> {
        let view = self.view();
        (self.shown.as_ref() != Some(&view)).then(|| {
            self.shown = Some(view.clone());
            view
        })
    }

    /// Whether Soloist plays the Spotify songs now.
    fn soloist_plays(&self) -> bool {
        self.mark.refused && self.soloist.wanted() && self.soloist.is_ready()
    }

    /// One of the router's add-on player commands, for the add-on or for Soloist.
    pub fn player(&mut self, command: &PlayerCommand, addons: &mut dyn AddonPlayer, now: Instant) {
        let now_ms = unix_ms();
        match command {
            PlayerCommand::LoadWindow(window) => {
                self.parked = false;
                let entry = window.current.as_ref().map(|slot| slot.entry);
                if self
                    .waiting
                    .is_some_and(|(waiting, _)| Some(waiting) != entry)
                {
                    self.waiting = None;
                }
                let spotify = is_spotify(window);
                // A song Soloist already plays stays with it, also when the mark has just been cleared.
                let kept = self.on_soloist
                    && self.soloist.is_ready()
                    && self
                        .window
                        .as_ref()
                        .and_then(|old| old.current.as_ref())
                        .map(|slot| slot.entry)
                        == entry;
                self.window = spotify.then(|| window.clone());
                if spotify && (self.soloist_plays() || kept) {
                    if !self.on_soloist {
                        addons.player(&PlayerCommand::ResetSession, now);
                        self.on_soloist = true;
                    }
                    self.player.player(command, &mut self.soloist, now, now_ms);
                } else {
                    if std::mem::take(&mut self.on_soloist) {
                        self.player.stop(&mut self.soloist);
                        if !self.mark.refused {
                            self.soloist.stop();
                            self.player.soloist_stopped();
                        }
                    }
                    addons.player(command, now);
                }
            }
            PlayerCommand::SetVolume { .. } => {
                addons.player(command, now);
                self.player.player(command, &mut self.soloist, now, now_ms);
                self.soloist.set_start_volume(self.player.volume());
            }
            PlayerCommand::ResetSession => {
                self.parked = false;
                addons.player(command, now);
                self.player.player(command, &mut self.soloist, now, now_ms);
                self.on_soloist = false;
                self.waiting = None;
                self.window = None;
            }
            _ => {
                if let Some(window) = &mut self.window {
                    match *command {
                        PlayerCommand::Play => window.playing = true,
                        PlayerCommand::Pause => window.playing = false,
                        PlayerCommand::Seek { position_ms } => window.position_ms = position_ms,
                        _ => {}
                    }
                }
                if *command == PlayerCommand::Play
                    && std::mem::take(&mut self.parked)
                    && let Some(window) = &self.window
                {
                    addons.player(&PlayerCommand::LoadWindow(window.clone()), now);
                } else if self.on_soloist {
                    self.player.player(command, &mut self.soloist, now, now_ms);
                } else {
                    addons.player(command, now);
                }
            }
        }
    }

    /// The add-on's reports, less the failure of a song Soloist takes over, and what the add-on said about the account.
    pub fn from_addons(
        &mut self,
        mut reports: Vec<PlayerReport>,
        news: Vec<SpotifyNews>,
        now: Instant,
    ) -> Vec<PlayerReport> {
        for news in news {
            match news {
                SpotifyNews::Played => self.played(),
                SpotifyNews::Refused { entry, track } => {
                    let mut mark = self.mark.clone();
                    // Codes saved without a salt can't be compared with salted ones: the row starts again.
                    if mark.salt.is_none() {
                        mark.refused_songs.clear();
                    }
                    let code = song_code(mark.salt.get_or_insert_with(new_salt), &track);
                    if mark.refused_songs.len() < REFUSED_IN_ROW
                        && !mark.refused_songs.contains(&code)
                    {
                        mark.refused_songs.push(code);
                    }
                    let needed = if mark.played {
                        REFUSED_IN_ROW
                    } else {
                        REFUSED_FIRST
                    };
                    mark.refused |= mark.refused_songs.len() >= needed;
                    self.set_mark(mark);
                    if self.hand_over_later(entry, now) {
                        reports.retain(|report| {
                            !matches!(report, PlayerReport::Failed { entry: failed, .. } if *failed == entry)
                        });
                    }
                }
                SpotifyNews::Uninstalled => self.remove_after_uninstall(),
                SpotifyNews::SignedOut => {
                    self.set_mark(Mark::default());
                    let _ = fs::remove_file(&self.mark_path);
                    if std::mem::take(&mut self.on_soloist) {
                        self.player.fail(&mut self.soloist);
                    }
                    self.waiting = None;
                    self.soloist.stop();
                    self.player.soloist_stopped();
                }
            }
        }
        reports
    }

    /// A song played through the add-on, so the account is not refused after all. A Soloist that now runs for nothing
    /// is stopped, but not one that is playing a song or pairing.
    fn played(&mut self) {
        let was_refused = self.mark.refused;
        self.set_mark(Mark {
            played: true,
            ..Mark::default()
        });
        if !was_refused {
            return;
        }
        self.waiting = None;
        let running = matches!(
            self.soloist.state(),
            State::Starting | State::Ready | State::NoWebSocket
        );
        if running && !self.on_soloist {
            self.soloist.stop();
            self.player.soloist_stopped();
        }
    }

    /// Soloist takes the refused song `entry` when it is ready or getting there. False when the add-on's failure
    /// stands.
    fn hand_over_later(&mut self, entry: EntryId, now: Instant) -> bool {
        let current = self
            .window
            .as_ref()
            .and_then(|window| window.current.as_ref())
            .is_some_and(|slot| slot.entry == entry);
        if !current || !self.mark.refused || !self.soloist.wanted() || !self.soloist.is_set_up() {
            return false;
        }
        if self.soloist.is_ready() {
            self.hand_over(now);
            return true;
        }
        if self.soloist.state() == State::Stopped {
            let _ = self.soloist.start(now);
        }
        if self.soloist.state() == State::Starting {
            self.waiting = Some((entry, now + PLAY_TIMEOUT));
            return true;
        }
        false
    }

    fn hand_over(&mut self, now: Instant) {
        if let Some(window) = &self.window {
            self.on_soloist = true;
            self.player.take_over(window, &mut self.soloist, now);
        }
    }

    fn set_mark(&mut self, mark: Mark) {
        if mark == self.mark {
            return;
        }
        self.mark = mark.clone();
        // "Played" has to last: after a restart, one refused key must not mark an account that has played before.
        if mark == Mark::default() {
            let _ = fs::remove_file(&self.mark_path);
            return;
        }
        if let Ok(bytes) = serde_json::to_vec(&mark) {
            let temp = self.mark_path.with_extension("json.tmp");
            if fs::write(&temp, bytes).is_ok() {
                let _ = fs::rename(&temp, &self.mark_path);
            }
        }
    }

    /// Moves Soloist and its song on. Call it often: every pass of the core loop.
    pub fn poll(&mut self, now: Instant) {
        self.soloist.poll(now);
        let now_ms = unix_ms();
        let events = self.soloist.take_events();
        let ready = self.soloist.is_ready();
        if !ready {
            self.player.soloist_stopped();
        }
        if self.on_soloist {
            if ready {
                self.player.heard(events, &mut self.soloist, now, now_ms);
                self.player.tick(&mut self.soloist, now, now_ms);
            } else {
                // Soloist went away under the song.
                self.on_soloist = false;
                self.player.fail(&mut self.soloist);
            }
        }
        if let Some((entry, until)) = self.waiting {
            if ready {
                self.waiting = None;
                self.hand_over(now);
            } else if now >= until || self.soloist.state() != State::Starting {
                self.waiting = None;
                self.reports.push(PlayerReport::Failed {
                    entry,
                    reason: UnavailableReason::AddonUnavailable,
                });
            }
        }
        let running = matches!(
            self.soloist.state(),
            State::Starting | State::Ready | State::NoWebSocket
        );
        if !running || self.waiting.is_some() || (self.on_soloist && self.player.is_playing()) {
            self.used_at = now;
        } else if now.saturating_duration_since(self.used_at) >= IDLE_LIMIT {
            self.stop_idle();
        }
    }

    /// Stops a Soloist that nothing plays on. A paused song keeps its place for the add-on.
    fn stop_idle(&mut self) {
        if std::mem::take(&mut self.on_soloist)
            && let Some(window) = &mut self.window
        {
            window.playing = false;
            window.position_ms = self.player.position_ms();
            self.parked = true;
        }
        self.player.stop(&mut self.soloist);
        self.soloist.stop();
        self.player.soloist_stopped();
    }

    /// Soloist's reports and the failure of a song that waited in vain.
    pub fn take_reports(&mut self) -> Vec<PlayerReport> {
        let mut reports = std::mem::take(&mut self.reports);
        reports.extend(self.player.take_reports());
        reports
    }

    /// Stops Soloist, for when Banana ends.
    pub fn shutdown(&mut self) {
        self.player.stop(&mut self.soloist);
        self.soloist.stop();
    }
}

/// Whether the window's current song is one of the Spotify add-on's.
fn is_spotify(window: &PlayerWindow) -> bool {
    window.current.as_ref().is_some_and(|slot| {
        matches!(&slot.track.identity, TrackIdentity::Addon(track) if track.source() == SPOTIFY_SOURCE)
    })
}

fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}
