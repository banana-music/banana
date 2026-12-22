//! Crossfade for songs that Banana does not play itself. Apple Music and SoundCloud each have one player, so two of their
//! songs cannot overlap: the song that ends fades out, and the one after it fades in, with the player's own volume.
//!
//! This only works out how much of the listener's volume the players get. The volume itself is never changed here, so it is
//! always there to go back to. The song's own position drives a fade, so a pause holds it and a song that waits for the
//! network does not run through it in silence.

use banana_core::{
    ids::{EntryId, TrackIdentity},
    player::{PlayerCommand, PlayerReport, PlayerWindow},
};

/// The whole of the listener's volume, in thousandths.
pub const FULL_GAIN: u16 = 1_000;
/// How often the volume moves during a fade.
pub const FADE_STEP_MS: u64 = 50;
/// A song is silent this long before its end, because its position and the volume both reach us a little late.
const END_MARGIN_MS: u32 = 150;
/// How far a position may be carried on by the clock without a word from the player.
const MAX_CARRY_MS: u64 = 1_500;
/// A song that plays this long without giving a position gets its volume back.
const NO_POSITION_MS: u64 = 3_000;
/// A position this far before the start of a fade out is a jump back, not a late report.
const JUMP_MS: u32 = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Service {
    Apple,
    SoundCloud,
}

/// A fade that runs from this position. `gain` only ever moves one way, whatever a late position says.
#[derive(Clone, Copy, Debug)]
struct Ramp {
    from_ms: u32,
    gain: f32,
}

#[derive(Debug)]
struct Song {
    entry: EntryId,
    service: Service,
    duration_ms: Option<u32>,
    position_ms: u32,
    /// When `position_ms` was true. `None` until the next [`StreamFade::advance`].
    at_ms: Option<u64>,
    /// The core wants it to play, and the player said that it does.
    playing: bool,
    started: bool,
    /// The player gave a position since it started.
    heard: bool,
    /// Its position changed since then. A player says that it plays before the first sound is there, so until this the clock
    /// does not carry the position on, or a fade in would be over before anything is heard.
    moved: bool,
    ended: bool,
    fade_in: Option<Ramp>,
    fade_out: Option<Ramp>,
}

#[derive(Debug)]
pub(super) struct StreamFade {
    song: Option<Song>,
    /// The song before ended by itself, so the next one fades in. Nothing plays until then.
    handover: bool,
    /// The song after the current one is a streaming one.
    next_streams: bool,
    now_ms: u64,
    /// The gain the players were last given: Apple Music, SoundCloud.
    sent: [u16; 2],
}

impl Default for StreamFade {
    fn default() -> Self {
        Self {
            song: None,
            handover: false,
            next_streams: false,
            now_ms: 0,
            sent: [FULL_GAIN; 2],
        }
    }
}

/// New gains for the two players, where they changed.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Gains {
    pub(super) apple: Option<u16>,
    pub(super) soundcloud: Option<u16>,
}

fn service(track: &TrackIdentity) -> Option<Service> {
    match track {
        TrackIdentity::Catalog(_) => Some(Service::Apple),
        TrackIdentity::SoundCloud(_) => Some(Service::SoundCloud),
        _ => None,
    }
}

impl Song {
    fn position(&self, now_ms: u64) -> u32 {
        let carried = match self.at_ms {
            Some(at) if self.playing && self.moved => now_ms.saturating_sub(at).min(MAX_CARRY_MS),
            _ => 0,
        };
        self.position_ms
            .saturating_add(u32::try_from(carried).unwrap_or(0))
    }

    fn move_to(&mut self, position_ms: u32) {
        self.position_ms = position_ms;
        self.at_ms = None;
    }
}

impl StreamFade {
    /// A command on its way to the players.
    pub(super) fn command(&mut self, command: &PlayerCommand) {
        match command {
            PlayerCommand::LoadWindow(window) => self.window(window),
            PlayerCommand::Play => {
                if let Some(song) = &mut self.song {
                    song.playing = true;
                }
            }
            PlayerCommand::Pause => self.stop(),
            PlayerCommand::Seek { position_ms } => {
                if let Some(song) = &mut self.song {
                    let again = std::mem::take(&mut song.ended) && self.handover;
                    self.handover = false;
                    song.move_to(*position_ms);
                    song.moved = false;
                    song.fade_out = None;
                    // Repeat one starts the song again with a seek. Any other seek is the listener's, who wants to hear it.
                    song.fade_in = again.then_some(Ramp {
                        from_ms: *position_ms,
                        gain: 0.0,
                    });
                }
            }
            PlayerCommand::ResetSession => {
                self.song = None;
                self.handover = false;
            }
            PlayerCommand::SetVolume { .. } => {}
        }
    }

    fn window(&mut self, window: &PlayerWindow) {
        self.next_streams = window.next[0]
            .as_ref()
            .is_some_and(|slot| service(&slot.track.identity).is_some());
        let Some(slot) = &window.current else {
            self.song = None;
            self.handover = false;
            return;
        };
        if let Some(song) = &mut self.song
            && song.entry == slot.entry
        {
            song.duration_ms = slot.track.duration_ms.or(song.duration_ms);
            if window.playing {
                song.playing = true;
            } else {
                self.stop();
            }
            return;
        }
        let handover = std::mem::take(&mut self.handover);
        self.song = service(&slot.track.identity).map(|service| Song {
            entry: slot.entry,
            service,
            duration_ms: slot.track.duration_ms,
            position_ms: window.position_ms,
            at_ms: None,
            playing: window.playing,
            started: false,
            heard: false,
            moved: false,
            ended: false,
            fade_in: handover.then_some(Ramp {
                from_ms: window.position_ms,
                gain: 0.0,
            }),
            fade_out: None,
        });
    }

    /// The song stands still where it is, and so does its fade.
    fn stop(&mut self) {
        let now_ms = self.now_ms;
        if let Some(song) = &mut self.song {
            song.position_ms = song.position(now_ms);
            song.at_ms = Some(now_ms);
            song.playing = false;
            song.started = false;
            song.moved = false;
        }
    }

    /// A report that the session is about to get. `current` says it is about the current song, and `continues` that another
    /// one follows by itself.
    pub(super) fn report(&mut self, report: &PlayerReport, current: bool, continues: bool) {
        if let PlayerReport::EngineRestarted = report {
            self.song = None;
            self.handover = false;
            return;
        }
        if let PlayerReport::Ended { .. } = report
            && current
        {
            // Also after a song from the PC: the streaming song that follows it fades in.
            self.handover = continues;
        }
        let Some(song) = &mut self.song else { return };
        match report {
            PlayerReport::Started { entry } if *entry == song.entry => {
                if !song.started {
                    song.started = true;
                    song.heard = false;
                    song.moved = false;
                    song.at_ms = None;
                }
            }
            PlayerReport::Position { entry, position_ms } if *entry == song.entry => {
                song.heard = true;
                if song.started && !song.moved && *position_ms != song.position_ms {
                    song.moved = true;
                    // The first sound was a moment ago. The fade starts here, so it does not begin with a jump.
                    if let Some(ramp) = song.fade_in.as_mut().filter(|ramp| ramp.gain == 0.0) {
                        ramp.from_ms = *position_ms;
                    }
                }
                song.move_to(*position_ms);
            }
            PlayerReport::Duration { entry, duration_ms } if *entry == song.entry => {
                song.duration_ms = Some(*duration_ms);
            }
            PlayerReport::Paused { entry, position_ms } if *entry == song.entry => {
                song.move_to(*position_ms);
                song.playing = false;
                song.started = false;
                song.moved = false;
            }
            PlayerReport::Ended { entry } if *entry == song.entry => {
                song.ended = true;
                song.started = false;
                song.moved = false;
                song.fade_in = None;
                song.fade_out = None;
            }
            PlayerReport::Failed { entry, .. } if *entry == song.entry => {
                // The song that takes its place fades in instead.
                self.handover = song.fade_in.is_some();
                self.song = None;
            }
            _ => {}
        }
    }

    /// The time is `now_ms`. `length_ms` is the listener's crossfade, zero when it is off. Gives the gains that changed.
    pub(super) fn advance(&mut self, now_ms: u64, length_ms: u32, continues: bool) -> Gains {
        self.now_ms = now_ms;
        let gain = (self.gain(length_ms, continues) * f32::from(FULL_GAIN)).round() as u16;
        let service = self.song.as_ref().map(|song| song.service);
        let end = gain == 0 || gain == FULL_GAIN;
        let mut change = |index: usize, plays: bool| {
            // The player that does not play needs only the ends of a fade, not the steps.
            let new = (end || plays) && self.sent[index] != gain;
            new.then(|| {
                self.sent[index] = gain;
                gain
            })
        };
        Gains {
            apple: change(0, service == Some(Service::Apple)),
            soundcloud: change(1, service == Some(Service::SoundCloud)),
        }
    }

    fn gain(&mut self, length_ms: u32, continues: bool) -> f32 {
        let now_ms = self.now_ms;
        if length_ms == 0 {
            self.handover = false;
        }
        let Some(song) = &mut self.song else {
            // A song from the PC ended. A streaming one that follows has to start silent.
            return if self.handover && self.next_streams {
                0.0
            } else {
                1.0
            };
        };
        let since = now_ms.saturating_sub(*song.at_ms.get_or_insert(now_ms));
        if length_ms == 0 {
            song.fade_in = None;
            song.fade_out = None;
            return 1.0;
        }
        if song.ended {
            return if self.handover { 0.0 } else { 1.0 };
        }
        // Each side takes half of the length, and at most a quarter of a short song.
        let side = song
            .duration_ms
            .map_or(length_ms / 2, |duration| (length_ms / 2).min(duration / 4))
            .max(1);
        let position = song.position(now_ms);
        if song.started && song.playing && !song.heard && since > NO_POSITION_MS {
            song.fade_in = None;
        }
        let mut gain = 1.0;
        if let Some(ramp) = &mut song.fade_in {
            let done = position.saturating_sub(ramp.from_ms) as f32 / side as f32;
            if done >= 1.0 {
                song.fade_in = None;
            } else {
                // Quick at first, so the start of the song is not lost.
                ramp.gain = ramp.gain.max(1.0 - (1.0 - done).powi(2));
                gain = ramp.gain;
            }
        }
        let Some(end) = song
            .duration_ms
            .map(|duration| duration.saturating_sub(END_MARGIN_MS))
            .filter(|_| continues)
        else {
            song.fade_out = None;
            return gain;
        };
        if song
            .fade_out
            .is_some_and(|ramp| position + JUMP_MS < ramp.from_ms)
        {
            song.fade_out = None;
        }
        // It starts where the song is, so a seek into the last seconds fades from the full volume and does not jump down.
        if song.fade_out.is_none() && position >= end.saturating_sub(side) {
            song.fade_out = Some(Ramp {
                from_ms: position,
                gain: 1.0,
            });
        }
        if let Some(ramp) = &mut song.fade_out {
            let length = end.saturating_sub(ramp.from_ms).max(1);
            let left = end.saturating_sub(position) as f32 / length as f32;
            ramp.gain = ramp.gain.min(left.min(1.0).powi(2));
            gain *= ramp.gain;
        }
        gain
    }

    /// A fade is on its way, so the volume has to move before the next slow tick.
    pub(super) fn moving(&self) -> bool {
        self.song.as_ref().is_some_and(|song| {
            song.playing && song.started && (song.fade_in.is_some() || song.fade_out.is_some())
        })
    }
}

#[cfg(test)]
mod tests;
