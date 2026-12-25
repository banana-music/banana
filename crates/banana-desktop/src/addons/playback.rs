//! Playing a track through the add-on that found it. The router's player commands become protocol messages, and the
//! add-on's playback events become [`PlayerReport`]s the router applies to the entry that asked.

use super::*;

/// The most playback events one add-on may send in a second. A position a few times a second is plenty, so a flood
/// this large is a broken add-on.
pub const MAX_EVENTS_PER_SECOND: u32 = 100;
/// How long a play that should be playing may go without saying so before it counts as failed.
pub const PLAY_TIMEOUT: Duration = Duration::from_secs(20);

/// The one track an add-on plays, or holds paused until the user presses play.
pub(super) struct Play {
    addon: String,
    track: String,
    entry: EntryId,
    rev: WindowRev,
    playing: bool,
    position_ms: u32,
    duration_ms: Option<u32>,
    /// The id the add-on knows this play by, once it was sent.
    id: Option<u32>,
    /// `Started` was reported and nothing paused or ended it since.
    started: bool,
    /// The track ran out. Playing it again starts it anew.
    ended: bool,
    /// A play that should be playing and has not said so by then failed. Unset while paused or ended.
    answer_by: Option<Instant>,
}

impl Addons {
    /// One player command for the add-on item the router routes here.
    pub fn player(&mut self, command: &PlayerCommand, now: Instant) {
        match command {
            PlayerCommand::LoadWindow(window) => self.load(window, now),
            PlayerCommand::Play => {
                let Some(play) = &mut self.play else {
                    return;
                };
                play.playing = true;
                if play.id.is_some() && !play.ended {
                    play.answer_by = Some(now + PLAY_TIMEOUT);
                    self.send_to_play(|id| HostMessage::Resume { id });
                } else {
                    self.begin(now);
                }
            }
            PlayerCommand::Pause => {
                if let Some(play) = &mut self.play {
                    play.playing = false;
                    play.started = false;
                    play.answer_by = None;
                    self.send_to_play(|id| HostMessage::Pause { id });
                }
            }
            &PlayerCommand::Seek { position_ms } => {
                if let Some(play) = &mut self.play {
                    play.position_ms = position_ms;
                    self.send_to_play(|id| HostMessage::Seek { id, position_ms });
                }
            }
            &PlayerCommand::SetVolume { percent, muted } => {
                self.volume = if muted { 0 } else { percent.min(100) };
                let percent = self.volume;
                self.send_to_play(|id| HostMessage::Volume { id, percent });
            }
            PlayerCommand::ResetSession => self.stop_play(),
        }
    }

    /// Where the add-ons that take it ([`takes_output`]) play from now on: the router's target for the web players. Each
    /// running one is told at once, even under a song, and one that starts later after its `hello`.
    pub fn set_output(&mut self, target: banana_playback::WebOutput) {
        // A device the add-on would refuse is sent as the default, which it plays on instead of stopping.
        let device = target
            .device
            .map(|device| OutputDevice {
                name: device.name,
                nth: device.nth,
            })
            .filter(OutputDevice::fits);
        self.output = Some(device);
        for running in self
            .slots
            .values_mut()
            .filter_map(|slot| slot.running.as_mut())
        {
            running.send_output(&self.output);
        }
    }

    /// What happened to the playing entry since the last call. Also notices an add-on that went away under it.
    pub fn take_reports(&mut self) -> Vec<PlayerReport> {
        if self
            .play
            .as_ref()
            .is_some_and(|play| !self.still_runs(play))
        {
            self.fail_play(UnavailableReason::AddonUnavailable);
        }
        std::mem::take(&mut self.reports)
    }

    /// Fails a play the add-on never said anything about.
    pub(super) fn tick_play(&mut self, now: Instant) {
        if self
            .play
            .as_ref()
            .is_some_and(|play| play.answer_by.is_some_and(|by| now >= by))
        {
            self.fail_play(UnavailableReason::AddonUnavailable);
        }
    }

    /// An `error` for a play id. False when `request` never named a play.
    pub(super) fn play_error(&mut self, addon: &str, request: u32) -> bool {
        let played = self
            .slots
            .get(addon)
            .and_then(|slot| slot.running.as_ref())
            .is_some_and(|running| running.plays.contains(&request));
        if played && self.is_current(addon, request) {
            self.fail_play(UnavailableReason::AddonUnavailable);
        }
        played
    }

    /// A `playback` event. One for an earlier play is ignored.
    pub(super) fn playback(
        &mut self,
        addon: &str,
        request: u32,
        state: PlaybackState,
        (position_ms, duration_ms): (u32, Option<u32>),
        reason: Option<FailReason>,
        now: Instant,
    ) -> Vec<Outbound> {
        let Some(running) = self.slots.get_mut(addon).and_then(|s| s.running.as_mut()) else {
            return Vec::new();
        };
        let (since, count) = &mut running.events;
        if now.saturating_duration_since(*since) >= Duration::from_secs(1) {
            (*since, *count) = (now, 0);
        }
        *count += 1;
        if *count > MAX_EVENTS_PER_SECOND || !running.plays.contains(&request) {
            return self.stop_failed(addon, STOPPED, now);
        }
        if !self.is_current(addon, request) {
            return Vec::new();
        }
        let Some(play) = &mut self.play else {
            return Vec::new();
        };
        let entry = play.entry;
        if let Some(duration_ms) = duration_ms
            && play.duration_ms != Some(duration_ms)
        {
            play.duration_ms = Some(duration_ms);
            self.reports
                .push(PlayerReport::Duration { entry, duration_ms });
        }
        match state {
            PlaybackState::Playing => {
                play.answer_by = play.playing.then(|| now + PLAY_TIMEOUT);
                // Sound that started before a pause reached the add-on is not playing as far as the queue goes.
                if play.playing {
                    play.position_ms = position_ms;
                    if !std::mem::replace(&mut play.started, true) {
                        self.reports.push(PlayerReport::Started { entry });
                        if addon == SPOTIFY_ADDON {
                            self.spotify_news.push(SpotifyNews::Played);
                        }
                    }
                    self.reports
                        .push(PlayerReport::Position { entry, position_ms });
                }
            }
            PlaybackState::Paused => {
                // While the queue wants sound, a pause is not progress and the deadline stands.
                if !play.playing {
                    play.answer_by = None;
                    play.position_ms = position_ms;
                    self.reports
                        .push(PlayerReport::Paused { entry, position_ms });
                }
            }
            PlaybackState::Ended => {
                if !std::mem::replace(&mut play.ended, true) {
                    play.started = false;
                    play.position_ms = 0;
                    play.answer_by = None;
                    self.reports.push(PlayerReport::Ended { entry });
                }
            }
            PlaybackState::Failed => {
                // Only a refused key is a refusal: an output problem never opens Soloist's guide.
                if addon == SPOTIFY_ADDON && reason == Some(FailReason::KeyRefused) {
                    let track = play.track.clone();
                    self.spotify_news
                        .push(SpotifyNews::Refused { entry, track });
                }
                self.fail_play(match reason {
                    Some(FailReason::OutputBusy) => UnavailableReason::OutputBusy,
                    Some(FailReason::NoOutput) => UnavailableReason::OutputUnavailable,
                    _ => UnavailableReason::AddonUnavailable,
                });
            }
        }
        Vec::new()
    }

    /// Whether the Spotify add-on runs and is not signed out, for the Spotify route.
    pub fn spotify_on(&self) -> bool {
        self.slots
            .get(SPOTIFY_ADDON)
            .and_then(|slot| slot.running.as_ref())
            .is_some_and(|running| {
                running.ready()
                    && running.account.as_ref().is_none_or(|account| {
                        matches!(
                            account.view.state,
                            AccountState::SignedIn | AccountState::Checking
                        )
                    })
            })
    }

    /// What the Spotify add-on said since the last call, for the Spotify route.
    pub fn take_spotify_news(&mut self) -> Vec<SpotifyNews> {
        std::mem::take(&mut self.spotify_news)
    }

    fn load(&mut self, window: &PlayerWindow, now: Instant) {
        let slot = window
            .current
            .as_ref()
            .and_then(|slot| match &slot.track.identity {
                TrackIdentity::Addon(track) => Some((slot.entry, track)),
                _ => None,
            });
        let Some((entry, track)) = slot else {
            self.stop_play();
            return;
        };
        // The same entry again is a queue change around it: playing and position follow their own commands.
        if let Some(play) = &mut self.play
            && play.entry == entry
            && !play.ended
        {
            play.rev = window.rev;
            return;
        }
        self.stop_play();
        let Some(addon) = self.player_of(track.source()) else {
            self.reports.push(PlayerReport::Failed {
                entry,
                reason: UnavailableReason::AddonUnavailable,
            });
            return;
        };
        self.play = Some(Play {
            addon,
            track: track.id().to_owned(),
            entry,
            rev: window.rev,
            playing: window.playing,
            position_ms: window.position_ms,
            duration_ms: None,
            id: None,
            started: false,
            ended: false,
            answer_by: None,
        });
        self.reports.push(PlayerReport::Accepted {
            rev: window.rev,
            entry,
        });
        if window.playing {
            self.begin(now);
        }
    }

    /// The running add-on that plays `source`.
    fn player_of(&self, source: &str) -> Option<String> {
        self.slots.iter().find_map(|(id, slot)| {
            let running = slot.running.as_ref()?;
            (running.ready()
                && running.source == source
                && running.capabilities.contains(&Capability::Play))
            .then(|| id.clone())
        })
    }

    fn still_runs(&self, play: &Play) -> bool {
        self.slots
            .get(&play.addon)
            .is_some_and(|slot| slot.running.is_some())
    }

    fn is_current(&self, addon: &str, request: u32) -> bool {
        self.play
            .as_ref()
            .is_some_and(|play| play.addon == addon && play.id == Some(request))
    }

    /// Sends the output device when the add-on has not had it, then the volume and the track under a new play id.
    fn begin(&mut self, now: Instant) {
        let percent = self.volume;
        let Some(play) = &mut self.play else {
            return;
        };
        let Some(running) = self
            .slots
            .get_mut(&play.addon)
            .and_then(|s| s.running.as_mut())
        else {
            self.fail_play(UnavailableReason::AddonUnavailable);
            return;
        };
        running.send_output(&self.output);
        let id = running.new_play_id();
        play.id = Some(id);
        play.ended = false;
        play.started = false;
        play.answer_by = Some(now + PLAY_TIMEOUT);
        let load = HostMessage::Play {
            id,
            track: play.track.clone(),
            position_ms: play.position_ms,
        };
        let sent = running
            .writer
            .send(HostMessage::Volume { id, percent })
            .is_ok()
            && running.writer.send(load).is_ok();
        if !sent {
            self.fail_play(UnavailableReason::AddonUnavailable);
        }
    }

    /// Sends a control for the play the add-on has, if it has one.
    fn send_to_play(&mut self, message: impl FnOnce(u32) -> HostMessage) {
        let Some(play) = &self.play else {
            return;
        };
        let Some(id) = play.id.filter(|_| !play.ended) else {
            return;
        };
        if let Some(running) = self.slots.get(&play.addon).and_then(|s| s.running.as_ref()) {
            // A closed pipe shows up as the add-on ending.
            let _ = running.writer.send(message(id));
        }
    }

    fn stop_play(&mut self) {
        self.send_to_play(|id| HostMessage::Stop { id });
        self.play = None;
    }

    fn fail_play(&mut self, reason: UnavailableReason) {
        let Some(entry) = self.play.as_ref().map(|play| play.entry) else {
            return;
        };
        self.stop_play();
        self.reports.push(PlayerReport::Failed { entry, reason });
    }
}
