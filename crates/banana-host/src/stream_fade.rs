//! Crossfade for changes that Banana's own engine does not mix. Where the two songs have a player each, they play at the same
//! time: the queue moves on to the next song before the old one ends, and the old one fades out behind it as the tail. Apple
//! Music has one player with one song, so from one of its songs to the next the first fades out and the second fades in.
//!
//! This only works out how much of the listener's volume each player gets, and when a blend starts. The volume itself is never
//! changed here, so it is always there to go back to. The song's own position drives its fade, so a pause holds it and a song
//! that waits for the network does not run through it in silence. A tail is never paused: whatever interrupts it ends it.

use banana_core::{
    ids::{CatalogId, EntryId, TrackIdentity},
    player::{PlayerCommand, PlayerReport, PlayerWindow},
    queue::Entry,
    soundcloud::Permalink,
};
use std::f32::consts::FRAC_PI_2;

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

/// A blend shorter than this is not worth starting.
const MIN_BLEND_MS: u32 = 1_000;
/// How long before the end of a song the player of a SoundCloud song after it is loaded, without a blend.
const PREPARE_AHEAD_MS: u32 = 15_000;
/// How long before the end of an Apple song its player gets the Apple song after it.
const APPLE_AHEAD_MS: u32 = 30_000;
/// What a SoundCloud player needs to load, in front of a blend.
const LOAD_MS: u32 = 8_000;

/// How long before the end of a song the SoundCloud player of the next one is loaded, with this crossfade.
pub fn prepare_ahead_ms(length_ms: u32) -> u32 {
    PREPARE_AHEAD_MS.max(length_ms + LOAD_MS)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Service {
    /// Banana's own engine, for songs on this PC.
    Pc,
    Apple,
    SoundCloud,
}

impl Service {
    /// Both songs can sound at once. The engine blends two songs from this PC by itself.
    fn blends_into(self, next: Self) -> bool {
        self != next || self == Self::SoundCloud
    }

    /// About how long a player needs from Play to the first sound. The queue moves on this much before the fade.
    fn start_ms(self) -> u32 {
        match self {
            Self::Pc => 300,
            Self::Apple => 2_500,
            Self::SoundCloud => 800,
        }
    }
}

/// The song that follows the current one by itself.
pub(super) struct Next<'a> {
    entry: EntryId,
    track: &'a TrackIdentity,
    duration_ms: Option<u32>,
}

impl<'a> From<&'a Entry> for Next<'a> {
    fn from(entry: &'a Entry) -> Self {
        Self {
            entry: entry.id,
            track: &entry.track.identity,
            duration_ms: entry.track.duration_ms,
        }
    }
}

/// The two songs start to play together: the queue has to move on to `next`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Blend {
    pub(super) from: Service,
    pub(super) to: Service,
    pub(super) next: EntryId,
    pub(super) length_ms: u32,
}

/// The end of the song before, which plays on behind the current one.
#[derive(Clone, Copy, Debug)]
struct Tail {
    service: Service,
    /// Its level when the blend began.
    level: f32,
    fades_at_ms: u64,
    ends_at_ms: u64,
}

impl Tail {
    fn gain(&self, now_ms: u64) -> f32 {
        let length = self.ends_at_ms.saturating_sub(self.fades_at_ms).max(1);
        let done = now_ms.saturating_sub(self.fades_at_ms) as f32 / length as f32;
        self.level * (done.min(1.0) * FRAC_PI_2).cos().max(0.0)
    }
}

/// A fade that runs from this position. `gain` only ever moves one way, whatever a late position says.
#[derive(Clone, Copy, Debug)]
struct Ramp {
    from_ms: u32,
    gain: f32,
    /// The length of a fade in that belongs to a blend.
    blend_ms: Option<u32>,
}

#[derive(Debug)]
struct Song {
    entry: EntryId,
    service: Service,
    /// A playlist behind one link. Its player gives the length of each song in it, so its end is not known.
    set: bool,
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
    /// The gain the players were last given, by [`Service`], and the one of a SoundCloud tail.
    sent: [u16; 3],
    sent_tail: u16,
    tail: Option<Tail>,
    /// The player that has a tail, until the router was told that it is over.
    tail_of: Option<Service>,
    /// The song a blend moves on to, until its window comes, and the length.
    blending: Option<(EntryId, u32)>,
    /// The song that fades in over a tail, until the router was told that the blend is over.
    mixing: Option<EntryId>,
    /// The entry whose SoundCloud player was loaded early.
    prepared: Option<EntryId>,
    /// The Apple song that plays, and the one its player was given to follow it.
    apple_ahead: Option<(EntryId, EntryId)>,
    /// During Listen together a listener hears one service at a time: no blend from a song of one into a song of another.
    one_service: bool,
}

impl Default for StreamFade {
    fn default() -> Self {
        Self {
            song: None,
            handover: false,
            next_streams: false,
            now_ms: 0,
            sent: [FULL_GAIN; 3],
            sent_tail: FULL_GAIN,
            tail: None,
            tail_of: None,
            blending: None,
            mixing: None,
            prepared: None,
            apple_ahead: None,
            one_service: false,
        }
    }
}

/// What the players have to be told, where it changed.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Step {
    /// The tail in this player is over and has to stop. This comes before the gains.
    pub(super) stop: Option<Service>,
    /// By [`Service`].
    pub(super) gains: [Option<u16>; 3],
    pub(super) soundcloud_tail: Option<u16>,
    /// The blend into this song is over.
    pub(super) mixed: Option<EntryId>,
}

fn service(track: &TrackIdentity) -> Option<Service> {
    match track {
        TrackIdentity::Local(_) => Some(Service::Pc),
        TrackIdentity::Catalog(_) => Some(Service::Apple),
        TrackIdentity::SoundCloud(_) => Some(Service::SoundCloud),
        _ => None,
    }
}

fn thousandths(gain: f32) -> u16 {
    (gain * f32::from(FULL_GAIN)).round() as u16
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

    fn resume(&mut self) {
        self.playing = true;
        // The other players say again that they play. Banana's own does not.
        self.started |= self.service == Service::Pc;
    }

    fn move_to(&mut self, position_ms: u32) {
        self.position_ms = position_ms;
        self.at_ms = None;
    }
}

impl StreamFade {
    /// Whether only songs of the same service may blend, as during Listen together.
    pub(super) fn set_one_service(&mut self, on: bool) {
        self.one_service = on;
    }

    /// A command on its way to the players.
    pub(super) fn command(&mut self, command: &PlayerCommand) {
        match command {
            PlayerCommand::LoadWindow(window) => self.window(window),
            PlayerCommand::Play => {
                if let Some(song) = &mut self.song {
                    song.resume();
                }
            }
            PlayerCommand::Pause => self.stop(),
            PlayerCommand::Seek { position_ms } => {
                self.tail = None;
                if let Some(song) = &mut self.song {
                    let again = std::mem::take(&mut song.ended) && self.handover;
                    self.handover = false;
                    song.move_to(*position_ms);
                    song.moved = false;
                    song.fade_out = None;
                    // Repeat one starts the song again with a seek. Any other seek is the listener's, who wants to hear it.
                    song.fade_in = (again && song.service != Service::Pc).then_some(Ramp {
                        from_ms: *position_ms,
                        gain: 0.0,
                        blend_ms: None,
                    });
                }
            }
            PlayerCommand::ResetSession => {
                self.tail = None;
                self.song = None;
                self.handover = false;
            }
            PlayerCommand::SetVolume { .. } => {}
        }
    }

    fn window(&mut self, window: &PlayerWindow) {
        self.next_streams = window.next[0]
            .as_ref()
            .and_then(|slot| service(&slot.track.identity))
            .is_some_and(|service| service != Service::Pc);
        let Some(slot) = &window.current else {
            self.tail = None;
            self.song = None;
            self.handover = false;
            return;
        };
        if let Some(song) = &mut self.song
            && song.entry == slot.entry
        {
            song.duration_ms = slot.track.duration_ms.or(song.duration_ms);
            if window.playing {
                song.resume();
            } else {
                self.stop();
            }
            return;
        }
        let handover = std::mem::take(&mut self.handover);
        let blend_ms = self
            .blending
            .take()
            .and_then(|(entry, length_ms)| (entry == slot.entry).then_some(length_ms));
        // Another song than the one that was to follow. One that takes the place of a song that failed may keep the tail.
        if blend_ms.is_none() && !handover {
            self.tail = None;
        }
        self.song = service(&slot.track.identity).map(|service| Song {
            entry: slot.entry,
            service,
            set: matches!(&slot.track.identity, TrackIdentity::SoundCloud(link) if link.is_playlist()),
            duration_ms: slot.track.duration_ms,
            position_ms: window.position_ms,
            at_ms: None,
            playing: window.playing,
            started: false,
            heard: false,
            moved: false,
            ended: false,
            fade_in: (blend_ms.is_some() || handover && service != Service::Pc).then_some(Ramp {
                from_ms: window.position_ms,
                gain: 0.0,
                blend_ms,
            }),
            fade_out: None,
        });
    }

    /// The song stands still where it is, and so does its fade. A tail does not come back after a pause.
    fn stop(&mut self) {
        self.tail = None;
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
            self.tail = None;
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
                // The first position can still be the end of the song before. The fade then goes on from the real one, or
                // this song would be silent until it got that far.
                if let Some(ramp) = &mut song.fade_in {
                    ramp.from_ms = ramp.from_ms.min(*position_ms);
                }
                song.move_to(*position_ms);
            }
            PlayerReport::Duration { entry, duration_ms } if *entry == song.entry => {
                song.duration_ms = Some(*duration_ms);
            }
            PlayerReport::Paused { entry, position_ms }
            | PlayerReport::PausedElsewhere { entry, position_ms }
                if *entry == song.entry =>
            {
                self.tail = None;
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

    /// Behind a song of another player: the SoundCloud song that follows soon, so its player can be loaded, once for each
    /// entry. `Some(None)` drops that player when something else follows after all. After a SoundCloud song its transport does
    /// this itself.
    pub(super) fn prepare(
        &mut self,
        now_ms: u64,
        length_ms: u32,
        next: Option<&Next>,
    ) -> Option<Option<Permalink>> {
        let Some(song) = &self.song else {
            // Nothing plays any more, after a sign-out for example.
            return self.prepared.take().map(|_| None);
        };
        if song.service == Service::SoundCloud {
            self.prepared = None;
            return None;
        }
        let next = next.and_then(|next| match next.track {
            TrackIdentity::SoundCloud(link) => Some((next.entry, link)),
            _ => None,
        });
        if self.prepared.is_some() && self.prepared == next.map(|(entry, _)| entry) {
            return None;
        }
        let near = song
            .position(now_ms)
            .saturating_add(prepare_ahead_ms(length_ms))
            >= song.duration_ms.unwrap_or(u32::MAX);
        let due = next.filter(|_| length_ms > 0 && song.playing && song.started && near);
        let dropped = self.prepared.take().is_some();
        self.prepared = due.map(|(entry, _)| entry);
        (due.is_some() || dropped).then(|| due.map(|(_, link)| link.clone()))
    }

    /// Behind an Apple song: the Apple song that follows it by itself, for the same player to load early, once for each entry.
    /// `Some(None)` takes it back, because something else follows after all. Any other song in the player clears it anyway.
    pub(super) fn prepare_apple(
        &mut self,
        now_ms: u64,
        next: Option<&Next>,
    ) -> Option<Option<(EntryId, CatalogId)>> {
        let song = self
            .song
            .as_ref()
            .filter(|song| song.service == Service::Apple);
        let Some(song) = song else {
            self.apple_ahead = None;
            return None;
        };
        let given = self
            .apple_ahead
            .take_if(|(playing, _)| *playing == song.entry)
            .map(|(_, given)| given);
        let next = next.and_then(|next| match next.track {
            TrackIdentity::Catalog(id) => Some((next.entry, id)),
            _ => None,
        });
        if given.is_some() && given == next.map(|(entry, _)| entry) {
            self.apple_ahead = given.map(|given| (song.entry, given));
            return None;
        }
        let near = song.position(now_ms).saturating_add(APPLE_AHEAD_MS)
            >= song.duration_ms.unwrap_or(u32::MAX);
        let due = next.filter(|_| near && song.playing && song.started && !song.ended);
        self.apple_ahead = due.map(|(entry, _)| (song.entry, entry));
        (due.is_some() || given.is_some()).then(|| due.map(|(entry, id)| (entry, id.clone())))
    }

    /// Starts the blend into `next` when its time has come. The router then moves the queue on, and the window with `next`
    /// comes back here through [`Self::command`].
    pub(super) fn begin(
        &mut self,
        now_ms: u64,
        length_ms: u32,
        next: Option<&Next>,
    ) -> Option<Blend> {
        let song = self.song.as_ref()?;
        let next = next?;
        let to = service(next.track)?;
        let ready = length_ms > 0
            // Also not before the router heard that the last tail is over.
            && self.tail_of.is_none()
            && song.playing
            && song.started
            && song.moved
            && !song.ended
            && !song.set
            && song.service.blends_into(to)
            && (!self.one_service || song.service == to);
        let end = song.duration_ms.filter(|_| ready)?;
        // A short song is not faded over its whole length.
        let wanted = length_ms
            .min(end / 2)
            .min(next.duration_ms.map_or(u32::MAX, |length| length / 2));
        let left = end
            .saturating_sub(END_MARGIN_MS)
            .saturating_sub(song.position(now_ms));
        if left > wanted.saturating_add(to.start_ms()) || left.min(wanted) < MIN_BLEND_MS {
            return None;
        }
        let length_ms = left.min(wanted);
        let ends_at_ms = now_ms + u64::from(left);
        let from = song.service;
        let level = f32::from(self.sent[from as usize]) / f32::from(FULL_GAIN);
        self.tail = Some(Tail {
            service: from,
            level,
            fades_at_ms: ends_at_ms - u64::from(length_ms),
            ends_at_ms,
        });
        self.tail_of = Some(from);
        self.sent_tail = self.sent[from as usize];
        self.blending = Some((next.entry, length_ms));
        self.mixing = Some(next.entry);
        // The player of the next song is silent before it gets its song.
        self.sent[to as usize] = 0;
        Some(Blend {
            from,
            to,
            next: next.entry,
            length_ms,
        })
    }

    /// The song before plays on in this player until its fade is over.
    pub(super) fn tail(&self) -> Option<Service> {
        self.tail.map(|tail| tail.service)
    }

    /// The time is `now_ms`. `length_ms` is the listener's crossfade, zero when it is off.
    pub(super) fn advance(&mut self, now_ms: u64, length_ms: u32, continues: bool) -> Step {
        self.now_ms = now_ms;
        if length_ms == 0 || self.tail.is_some_and(|tail| now_ms >= tail.ends_at_ms) {
            self.tail = None;
        }
        let (own, others) = self.gain(length_ms, continues);
        let (own, others) = (thousandths(own), thousandths(others));
        let mut step = Step::default();
        if self.tail.is_none() {
            step.stop = self.tail_of.take();
        }
        let plays = self.song.as_ref().map(|song| song.service);
        for player in [Service::Pc, Service::Apple, Service::SoundCloud] {
            let tail = self
                .tail
                .filter(|tail| tail.service == player && player != Service::SoundCloud);
            let sent = &mut self.sent[player as usize];
            let gain = if plays == Some(player) {
                own
            } else if let Some(tail) = tail {
                thousandths(tail.gain(now_ms))
            } else if player == Service::Pc {
                FULL_GAIN
            } else if others == 0 || others == FULL_GAIN {
                others
            } else {
                // The player that does not play needs only the ends of a fade, not the steps.
                *sent
            };
            if *sent != gain {
                *sent = gain;
                step.gains[player as usize] = Some(gain);
            }
        }
        if let Some(tail) = self.tail.filter(|tail| tail.service == Service::SoundCloud) {
            let gain = thousandths(tail.gain(now_ms));
            step.soundcloud_tail = (self.sent_tail != gain).then_some(gain);
            self.sent_tail = gain;
        }
        // A pause ends the blend for good, so the page must not wait for the rest of it.
        let fades_in = |entry| {
            self.song
                .as_ref()
                .is_some_and(|song| song.entry == entry && song.playing && song.fade_in.is_some())
        };
        step.mixed = self.mixing.take_if(|entry| !fades_in(*entry));
        step
    }

    /// The gain of the player that has the song, and of the other streaming players.
    fn gain(&mut self, length_ms: u32, continues: bool) -> (f32, f32) {
        let now_ms = self.now_ms;
        if length_ms == 0 {
            self.handover = false;
        }
        // A song from the PC ended. A streaming one that follows has to start silent.
        let others = if self.handover && self.next_streams {
            0.0
        } else {
            1.0
        };
        let Some(song) = &mut self.song else {
            return (others, others);
        };
        let since = now_ms.saturating_sub(*song.at_ms.get_or_insert(now_ms));
        if length_ms == 0 {
            song.fade_in = None;
            song.fade_out = None;
            return (1.0, 1.0);
        }
        let streams = song.service != Service::Pc;
        if song.ended {
            return if streams && self.handover {
                (0.0, 0.0)
            } else {
                (1.0, others)
            };
        }
        // Without a blend each side takes half of the length, and at most a quarter of a short song.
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
            let done = position.saturating_sub(ramp.from_ms) as f32
                / ramp.blend_ms.unwrap_or(side).max(1) as f32;
            if done >= 1.0 {
                song.fade_in = None;
            } else {
                ramp.gain = ramp.gain.max(if ramp.blend_ms.is_some() {
                    // Equal power with the tail, like two songs from the PC.
                    (done * FRAC_PI_2).sin()
                } else {
                    // Quick at first, so the start of the song is not lost.
                    1.0 - (1.0 - done).powi(2)
                });
                gain = ramp.gain;
            }
        }
        let Some(end) = song
            .duration_ms
            .map(|duration| duration.saturating_sub(END_MARGIN_MS))
            .filter(|_| continues && streams && !song.set)
        else {
            song.fade_out = None;
            return (gain, others);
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
                blend_ms: None,
            });
        }
        if let Some(ramp) = &mut song.fade_out {
            let length = end.saturating_sub(ramp.from_ms).max(1);
            let left = end.saturating_sub(position) as f32 / length as f32;
            ramp.gain = ramp.gain.min(left.min(1.0).powi(2));
            gain *= ramp.gain;
        }
        (gain, gain)
    }

    /// A fade is on its way, so the volume has to move before the next slow tick.
    pub(super) fn moving(&self) -> bool {
        self.tail.is_some()
            || self.song.as_ref().is_some_and(|song| {
                song.playing && song.started && (song.fade_in.is_some() || song.fade_out.is_some())
            })
    }
}

#[cfg(test)]
mod tests;
