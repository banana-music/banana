#[cfg(target_os = "macos")]
use super::mac::WidgetView;
#[cfg(windows)]
use super::windows::WidgetView;
use super::{WidgetAccess, WidgetCommand, WidgetError, WidgetEvent, WidgetMember};
use banana_api::soundcloud::public_thumbnail;
use banana_core::sound::listener_level;
use banana_core::{
    ids::{EntryId, TrackIdentity},
    player::{PlayerCommand, PlayerReport, UnavailableReason, WindowRev},
    soundcloud::Permalink,
    track::PlainText,
};
use banana_host::{Access, FULL_GAIN, ListRequest, Listing, Member, SoundCloudFade};
use banana_playback::WebOutput;
use std::time::{Duration, Instant};

const BRIDGE_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a playlist may take to be read. The page gives up sooner; this only covers a page that goes silent.
const LIST_TIMEOUT: Duration = Duration::from_secs(25);
/// A player that should be playing reports several times a second. After this many [`WidgetTransport::tick`]s without a
/// word (they come every two seconds) it counts as lost. A quiet player is asked on every tick, and one that only waits
/// for the network answers. The page gives itself 12 seconds to load and 12 to start, and says so when it gives up, so
/// this only ends a player that no longer answers. Counting ticks and not time keeps a PC that slept from ending it.
const QUIET_TICKS: u8 = 10;
/// A player that answers but plays nothing for this many ticks, five minutes, counts as lost as well: its song may never
/// go on by itself.
const SILENT_TICKS: u8 = 150;
/// A player with nothing to do closes after this long, since it is a whole browser of its own. The next song or playlist
/// opens a new one.
const REST_TIME: Duration = Duration::from_secs(10 * 60);

/// A song that played and has had no new place for this many ticks, two to four seconds, stands still when its player answers
/// that it isn't paused. SoundCloud's player says nothing by itself when the network is gone. A playing song names a place
/// about five times a second, and the answer comes after every place that was on its way.
const STILL_TICKS: u8 = 2;

/// WebKit on a Mac starts no sound in a hidden page long after a click, and SoundCloud's player needs a second to load. It
/// then pauses by itself. A Play that comes from Banana itself counts as a click, so the player gets it again this many times
/// for each Play of the listener. After that the song counts as one that does not play.
const PLAYS_AGAIN: u8 = 3;

/// How long before the end of a song the player of the next one is loaded, until the host asks for more time. SoundCloud's
/// player takes one to three seconds.
const PREPARE_AHEAD_MS: u32 = 15_000;

/// The hidden view that plays, as far as the transport needs it.
pub trait Player {
    /// False when the view did not take the command.
    fn send(&self, command: &WidgetCommand) -> bool;
}

impl Player for WidgetView {
    fn send(&self, command: &WidgetCommand) -> bool {
        Self::send(self, command).is_ok()
    }
}

/// A playlist being read.
#[derive(Debug)]
struct ListLoad {
    id: u32,
    permalink: Permalink,
    sent: bool,
    deadline: Instant,
}

/// A song as the widget listed it, for the host: text cleaned, a picture only when it is a public SoundCloud one.
fn member(member: &WidgetMember) -> Member {
    Member {
        permalink: member.permalink.clone(),
        title: PlainText::sanitize(&member.title),
        uploader: PlainText::sanitize(&member.uploader),
        artwork: member.artwork.as_deref().and_then(public_thumbnail),
        access: match member.access {
            WidgetAccess::Playable => Access::Playable,
            WidgetAccess::Preview => Access::Preview,
            WidgetAccess::Blocked => Access::Blocked,
        },
    }
}

#[derive(Debug)]
struct Load {
    id: u32,
    entry: EntryId,
    rev: WindowRev,
    permalink: Permalink,
    position_ms: u32,
    playing: bool,
    sent: bool,
    /// Zero until the widget says how long the song is.
    duration_ms: u32,
    /// The song after this one, when SoundCloud plays it too, and the one whose player was loaded ahead.
    next: Option<Permalink>,
    prepared: Option<Permalink>,
    /// The song reached its end: silence is right until Play.
    ended: bool,
    /// The player was lost once during this song and started again. A second time ends the song.
    recovered: bool,
    /// The song has moved in the player that it has now, so it was heard.
    heard: bool,
    /// The song has moved since its player last said play. Before that it still starts, and silence is right.
    moved: bool,
    /// The host was told that the song stands still. Its next move starts it again.
    still: bool,
    /// The player got Play and has not said play since. A pause before that word is older than this Play.
    asked: bool,
    /// How often the player got Play again because it paused by itself before the song moved.
    plays_again: u8,
    /// It paused by itself after the last of those too.
    refused: bool,
}

impl Load {
    /// Nobody asked for this pause: the song should play, and it has not moved yet in this player.
    fn paused_by_itself(&self) -> bool {
        self.playing && !self.ended && !self.heard && !self.asked
    }

    /// The song should play and doesn't move. Says so once.
    fn stand_still(&mut self) -> Option<PlayerReport> {
        if !self.playing || self.ended || !self.moved || self.still {
            return None;
        }
        self.still = true;
        Some(PlayerReport::Loading { entry: self.entry })
    }
}

#[derive(Debug)]
pub struct WidgetTransport<V = WidgetView> {
    view: Option<V>,
    /// Numbers the views, so a late word from one that is gone is not taken for the new one's.
    view_id: u32,
    /// Ticks since the player's last word.
    quiet_ticks: u8,
    /// Ticks since its last word other than that it is there. A song that names the same place again says no more than that.
    silent_ticks: u8,
    /// First tick since the player last had work.
    idle_since: Option<Instant>,
    bridge_ready: bool,
    bridge_deadline: Option<Instant>,
    last_id: u32,
    current: Option<Load>,
    /// Whether a player that pauses by itself before its song moves gets Play again. Only WebKit does that.
    plays_again: bool,
    failed_entry: Option<EntryId>,
    /// The listener's volume in percent, zero when muted, and how much of it the player gets, in thousandths.
    volume: u8,
    gain: u16,
    /// The song before still plays behind the current one, with this much of the volume.
    tail: Option<u16>,
    prepare_ahead_ms: u32,
    /// The player to load once the view is up, for a song that follows one of another player. It stays here until that
    /// song plays or something else follows after all, so the view stays open for it.
    wanted: Option<Option<Permalink>>,
    /// The playlist being read, and the answer waiting to be taken ([`Self::take_listing`]).
    listing: Option<ListLoad>,
    listed: Option<Listing>,
    /// The output device to play on. A chosen device needs a view of another kind (see [`Self::wants_device`]).
    output: WebOutput,
    /// The player's answer about the output, waiting to be taken ([`Self::take_output_status`]).
    output_status: Option<(u32, bool)>,
}

impl<V: Player> WidgetTransport<V> {
    pub fn new(volume: u8, muted: bool) -> Self {
        Self {
            view: None,
            view_id: 0,
            quiet_ticks: 0,
            silent_ticks: 0,
            idle_since: None,
            bridge_ready: false,
            bridge_deadline: None,
            last_id: 0,
            current: None,
            plays_again: cfg!(target_os = "macos"),
            failed_entry: None,
            volume: if muted { 0 } else { volume.min(100) },
            gain: FULL_GAIN,
            tail: None,
            prepare_ahead_ms: PREPARE_AHEAD_MS,
            wanted: None,
            listing: None,
            listed: None,
            output: WebOutput::default(),
            output_status: None,
        }
    }

    /// There is a page: somebody listens to SoundCloud.
    pub fn is_open(&self) -> bool {
        self.view.is_some()
    }

    /// Whether [`Self::tick`] has something to look after now. On a Mac the loop sleeps on when it has not.
    pub fn needs_ticks(&self) -> bool {
        self.listing.is_some()
            || self.bridge_deadline.is_some()
            || self.should_sound()
            || self.current.as_ref().is_some_and(|load| load.refused)
    }

    /// How long a page with nothing to do may still wait for [`Self::tick`], which closes it after [`REST_TIME`]. That time
    /// begins with a tick, so until then this is zero. `None` while the page is needed, or when there is none.
    pub fn rest_wait(&self) -> Option<Duration> {
        (self.view.is_some() && !self.has_work())
            .then(|| self.idle_since.map_or(Duration::ZERO, |_| REST_TIME))
    }

    /// Whether the page has a song that was heard, also when it is paused now, or one that fades out. WebKit shows it in
    /// Control Center from its first sound until it leaves the page.
    pub fn has_heard_song(&self) -> bool {
        self.tail.is_some()
            || self
                .current
                .as_ref()
                .is_some_and(|load| load.sent && load.heard)
    }

    /// The player has a song that should be heard now.
    fn should_sound(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|load| load.sent && load.playing && !load.ended)
    }

    /// `open` makes the hidden view with the number it is given.
    pub fn command(
        &mut self,
        command: PlayerCommand,
        open: impl FnOnce(u32) -> Option<V>,
    ) -> Option<PlayerReport> {
        let widget_command = match command {
            PlayerCommand::LoadWindow(window) => {
                let [next, _] = window.next;
                let next = next.and_then(|slot| match slot.track.identity {
                    TrackIdentity::SoundCloud(permalink) => Some(permalink),
                    _ => None,
                });
                let slot = window.current?;
                // A window that was on its way when the song failed still wants it to play. Retry asks for it paused.
                if self.failed_entry == Some(slot.entry) && window.playing {
                    return None;
                }
                let TrackIdentity::SoundCloud(permalink) = slot.track.identity else {
                    return None;
                };
                if let Some(load) = self
                    .current
                    .as_mut()
                    .filter(|load| load.entry == slot.entry)
                {
                    load.rev = window.rev;
                    load.next = next;
                    self.prepare_next();
                    return None;
                }
                self.failed_entry = None;
                // A brief load and reset can both happen between ticks.
                self.idle_since = None;
                self.wanted = None;
                if let Some(id) = self.last_id.checked_add(1) {
                    self.last_id = id;
                } else {
                    self.drop_view();
                    self.last_id = 1;
                }
                self.current = Some(Load {
                    id: self.last_id,
                    entry: slot.entry,
                    rev: window.rev,
                    permalink,
                    position_ms: window.position_ms,
                    playing: window.playing,
                    sent: false,
                    duration_ms: 0,
                    next,
                    prepared: None,
                    ended: false,
                    recovered: false,
                    heard: false,
                    moved: false,
                    still: false,
                    asked: false,
                    plays_again: 0,
                    refused: false,
                });
                if self.view.is_none() {
                    return self.open_view(open);
                }
                return if self.send_load() {
                    None
                } else {
                    self.start_again(open)
                };
            }
            PlayerCommand::ResetSession => {
                self.current = None;
                self.failed_entry = None;
                if self.bridge_ready && !self.send(&WidgetCommand::Clear) {
                    self.drop_view();
                }
                return None;
            }
            PlayerCommand::SetVolume { percent, muted } => {
                self.volume = if muted { 0 } else { percent.min(100) };
                self.send_tail();
                WidgetCommand::Volume {
                    permille: self.permille(self.gain),
                }
            }
            PlayerCommand::Play => {
                let load = self.current.as_mut()?;
                load.playing = true;
                load.ended = false;
                load.moved = false;
                load.still = false;
                load.asked = true;
                load.plays_again = 0;
                load.refused = false;
                self.quiet_ticks = 0;
                self.silent_ticks = 0;
                WidgetCommand::Play
            }
            PlayerCommand::Pause => {
                let load = self.current.as_mut()?;
                load.playing = false;
                load.still = false;
                load.refused = false;
                WidgetCommand::Pause
            }
            PlayerCommand::Seek { position_ms } => {
                self.current.as_mut()?.position_ms = position_ms.min(super::MAX_TIME_MS);
                WidgetCommand::Seek {
                    position_ms: position_ms.min(super::MAX_TIME_MS),
                }
            }
        };
        if self.current.as_ref().is_some_and(|load| load.sent) && !self.send(&widget_command) {
            return self.start_again(open);
        }
        None
    }

    /// A step of a crossfade. A player that does not take it is noticed by the next command or [`Self::tick`]; one that is
    /// not there yet gets its volume with its song.
    pub fn fade(
        &mut self,
        step: SoundCloudFade,
        open: impl FnOnce(u32) -> Option<V>,
    ) -> Option<PlayerReport> {
        match step {
            SoundCloudFade::PrepareAhead(ms) => self.prepare_ahead_ms = ms,
            SoundCloudFade::Prepare(permalink) => {
                let load = permalink.is_some();
                if load {
                    self.idle_since = None;
                }
                self.wanted = Some(permalink);
                if self.view.is_none() {
                    // Without a view there is nothing to drop.
                    return if load { self.open_view(open) } else { None };
                }
                self.send_wanted();
            }
            SoundCloudFade::Tail => {
                if self.current.take_if(|load| load.sent).is_some()
                    && self.send(&WidgetCommand::Tail)
                {
                    self.tail = Some(self.gain);
                }
            }
            SoundCloudFade::Gain(gain) => {
                self.gain = gain.min(FULL_GAIN);
                if self.current.as_ref().is_some_and(|load| load.sent) {
                    let _ = self.send(&WidgetCommand::Volume {
                        permille: self.permille(self.gain),
                    });
                }
            }
            SoundCloudFade::TailGain(gain) => {
                if let Some(tail) = &mut self.tail {
                    *tail = gain.min(FULL_GAIN);
                    self.send_tail();
                }
            }
            SoundCloudFade::TailEnd => {
                if self.tail.take().is_some() {
                    let _ = self.send(&WidgetCommand::TailEnd);
                }
            }
        }
        None
    }

    /// True while a device other than the Windows default is chosen. The view opened then is the one that may use it.
    pub fn wants_device(&self) -> bool {
        self.output.device.is_some()
    }

    /// Takes the output to play on. A song goes on where it was. Going between the Windows default and a chosen device
    /// needs a new view; between two devices the running one switches by itself.
    pub fn set_output(
        &mut self,
        output: WebOutput,
        open: impl FnOnce(u32) -> Option<V>,
    ) -> Option<PlayerReport> {
        let new_view = output.device.is_some() != self.wants_device();
        self.output = output;
        self.view.as_ref()?;
        if new_view {
            self.drop_view_keeping_listing();
            if let Some(load) = &mut self.current {
                load.sent = false;
                // The player loaded ahead went with the old view.
                load.prepared = None;
            }
            if self.current.is_none() && self.listing.is_none() {
                return None;
            }
            return self.open_view(open);
        }
        if self.bridge_ready {
            self.send_output();
        }
        None
    }

    fn send_tail(&self) {
        if let Some(gain) = self.tail {
            let _ = self.send(&WidgetCommand::TailVolume {
                permille: self.permille(gain),
            });
        }
    }

    /// The player's answer about the output of that number.
    pub fn take_output_status(&mut self) -> Option<(u32, bool)> {
        self.output_status.take()
    }

    fn send_output(&self) {
        if self.output.seq != 0 {
            self.send(&WidgetCommand::Output {
                seq: self.output.seq,
                device: self.output.device.clone(),
            });
        }
    }

    fn send_wanted(&self) {
        if self.bridge_ready
            && let Some(permalink) = self.wanted.clone()
        {
            let _ = self.send(&WidgetCommand::Prepare { permalink });
        }
    }

    /// The volume a player with this gain plays at, in thousandths: the listener's level on the shared curve, times the
    /// gain. A setting above zero never counts as less than one thousandth, or the lowest ones would be silent.
    fn permille(&self, gain: u16) -> u16 {
        // Muted is kept as zero here, which the curve leaves at zero.
        let mut level = listener_level(self.volume, false) * 1_000.0;
        if self.volume > 0 {
            level = level.max(1.0);
        }
        (level * f32::from(gain) / f32::from(FULL_GAIN)).round() as u16
    }

    /// Starts reading a playlist's songs. The answer comes from [`Self::take_listing`], exactly once for each request.
    pub fn list(&mut self, request: ListRequest, open: impl FnOnce(u32) -> Option<V>) {
        // The router asks for one playlist at a time. An older one that is somehow still open is given up.
        self.give_up_listing();
        self.listing = Some(ListLoad {
            id: request.id,
            permalink: request.permalink,
            sent: false,
            deadline: Instant::now() + LIST_TIMEOUT,
        });
        // The answer can be there before a tick sees that there was something to do.
        self.idle_since = None;
        if self.view.is_none() {
            // Without a view no song is loaded either, so there is no report to pass on.
            let _ = self.open_view(open);
            return;
        }
        self.send_list();
    }

    /// The answer to the playlist being read, once it is in.
    pub fn take_listing(&mut self) -> Option<Listing> {
        self.listed.take()
    }

    /// The view `view_id` lost a process it needs.
    pub fn lost(
        &mut self,
        view_id: u32,
        open: impl FnOnce(u32) -> Option<V>,
    ) -> Option<PlayerReport> {
        if view_id != self.view_id || self.view.is_none() {
            return None;
        }
        self.start_again(open)
    }

    pub fn event(&mut self, view_id: u32, event: WidgetEvent) -> Option<PlayerReport> {
        if view_id != self.view_id || self.view.is_none() {
            return None;
        }
        self.quiet_ticks = 0;
        let same_place = matches!(event, WidgetEvent::Progress { load_id, position_ms }
            if self.current.as_ref().is_some_and(|load| load.id == load_id && load.position_ms == position_ms));
        if !same_place
            && !matches!(
                event,
                WidgetEvent::Alive { .. } | WidgetEvent::Seeked { .. }
            )
        {
            self.silent_ticks = 0;
        }
        if event == (WidgetEvent::BridgeReady {}) {
            self.bridge_ready = true;
            self.bridge_deadline = None;
            self.send_output();
            self.send_list();
            self.send_wanted();
            return if self.send_load() { None } else { self.fail() };
        }
        if let WidgetEvent::Output { seq, ok } = event {
            self.output_status = Some((seq, ok));
            return None;
        }
        match &event {
            WidgetEvent::Members {
                list_id,
                total,
                members,
            } if self
                .listing
                .as_ref()
                .is_some_and(|list| list.id == *list_id) =>
            {
                self.listing = None;
                self.listed = Some(Listing::Members {
                    id: *list_id,
                    total: *total,
                    members: members.iter().map(member).collect(),
                });
                return None;
            }
            WidgetEvent::ListFailed { list_id }
                if self
                    .listing
                    .as_ref()
                    .is_some_and(|list| list.id == *list_id) =>
            {
                self.give_up_listing();
                return None;
            }
            _ => {}
        }
        let load = self.current.as_mut()?;
        if event.load_id() != Some(load.id) {
            return None;
        }
        let entry = load.entry;
        if let WidgetEvent::Duration { duration_ms, .. } = event {
            load.duration_ms = duration_ms;
        }
        if let WidgetEvent::Seeked { position_ms, .. } = event {
            load.position_ms = position_ms;
        }
        if let WidgetEvent::Progress { position_ms, .. } = event {
            let moves = load.position_ms != position_ms;
            let goes_forward = position_ms > load.position_ms;
            load.position_ms = position_ms;
            load.moved |= moves;
            // The bar also moves in a song that is paused. And a song that should play can name a place without a sound: where it
            // starts, or zero before a new player has jumped to its place.
            load.heard |= load.playing && goes_forward;
            load.refused &= !goes_forward;
            let goes_on = moves && std::mem::take(&mut load.still);
            self.prepare_next();
            if goes_on {
                // The place itself comes with the next report, a fifth of a second later.
                return Some(PlayerReport::Started { entry });
            }
        }
        let silent = self.silent_ticks >= STILL_TICKS;
        let load = self.current.as_mut()?;
        if let WidgetEvent::Play { .. } = event {
            load.asked = false;
            load.refused = false;
        }
        Some(match event {
            WidgetEvent::BridgeReady {} | WidgetEvent::Output { .. } => return None,
            WidgetEvent::Ready { .. } => PlayerReport::Accepted {
                rev: load.rev,
                entry,
            },
            WidgetEvent::Duration { duration_ms, .. } => {
                PlayerReport::Duration { entry, duration_ms }
            }
            // Only a place that it named before leaves the song silent for so long.
            WidgetEvent::Progress { position_ms, .. } if silent => load
                .stand_still()
                .unwrap_or(PlayerReport::Position { entry, position_ms }),
            WidgetEvent::Progress { position_ms, .. } | WidgetEvent::Seeked { position_ms, .. } => {
                PlayerReport::Position { entry, position_ms }
            }
            WidgetEvent::Alive { .. } if silent => return load.stand_still(),
            // Play comes before the sound, so a song that stands still waits on for its next move.
            WidgetEvent::Play { .. } if load.playing && !load.still => {
                load.moved = false;
                PlayerReport::Started { entry }
            }
            WidgetEvent::Pause { .. } if !load.playing => PlayerReport::Paused {
                entry,
                position_ms: load.position_ms,
            },
            // The player says each of its own pauses twice. One Play answers both: a second one would stop the first.
            WidgetEvent::Pause { .. } if self.plays_again && load.paused_by_itself() => {
                if load.plays_again == PLAYS_AGAIN {
                    load.refused = true;
                } else {
                    load.plays_again += 1;
                    load.asked = true;
                    self.send(&WidgetCommand::Play);
                }
                return None;
            }
            WidgetEvent::Finish { .. } => {
                load.ended = true;
                load.still = false;
                PlayerReport::Ended { entry }
            }
            WidgetEvent::Sound {
                title,
                uploader,
                permalink,
                ..
            } => PlayerReport::Sound {
                entry,
                title: PlainText::sanitize(&title),
                uploader: PlainText::sanitize(&uploader),
                permalink,
            },
            WidgetEvent::Error { reason, .. } => {
                return self.clear_failed(match reason {
                    WidgetError::Preview => UnavailableReason::SoundCloudPreview,
                    WidgetError::WidgetUnavailable
                    | WidgetError::WidgetTimeout
                    | WidgetError::WidgetError
                    | WidgetError::IncompletePlayback => UnavailableReason::SoundCloudUnavailable,
                });
            }
            _ => return None,
        })
    }

    pub fn tick(
        &mut self,
        now: Instant,
        open: impl FnOnce(u32) -> Option<V>,
    ) -> Option<PlayerReport> {
        if self
            .listing
            .as_ref()
            .is_some_and(|list| now >= list.deadline)
        {
            self.give_up_listing();
        }
        if self.bridge_deadline.is_some_and(|deadline| now >= deadline) {
            return self.fail();
        }
        if let Some(load) = self.current.as_mut().filter(|load| load.refused) {
            // The song stops first and fails on the next tick. One that fails while it should play makes way for the next one,
            // and WebKit would refuse that one just the same.
            if !std::mem::take(&mut load.playing) {
                return self.clear_failed(UnavailableReason::SoundCloudUnavailable);
            }
            let report = PlayerReport::PausedElsewhere {
                entry: load.entry,
                position_ms: load.position_ms,
            };
            self.send(&WidgetCommand::Pause);
            return Some(report);
        }
        if self.view.is_none() || self.has_work() {
            self.idle_since = None;
        } else if now.saturating_duration_since(*self.idle_since.get_or_insert(now)) >= REST_TIME {
            self.drop_view();
        }
        if self.should_sound() {
            self.quiet_ticks = self.quiet_ticks.saturating_add(1);
            self.silent_ticks = self.silent_ticks.saturating_add(1);
            // A playing song spoke since the last tick, so only from the second one is there something to ask.
            if self.quiet_ticks >= QUIET_TICKS
                || self.silent_ticks >= SILENT_TICKS
                || (self.quiet_ticks > 1 && !self.send(&WidgetCommand::Check))
            {
                return self.start_again(open);
            }
        }
        None
    }

    /// Paused songs, fading tails, preloaded songs and pending playlists all need the view.
    fn has_work(&self) -> bool {
        self.current.is_some()
            || self.tail.is_some()
            || matches!(self.wanted, Some(Some(_)))
            || self.listing.is_some()
    }

    /// The player is gone. The song goes on in a new one from where it was, once: a song whose player is lost again ends
    /// with a message, so a player that keeps failing is never started over and over.
    fn start_again(&mut self, open: impl FnOnce(u32) -> Option<V>) -> Option<PlayerReport> {
        self.drop_view();
        let load = self.current.as_mut()?;
        if load.recovered {
            return self.fail();
        }
        load.recovered = true;
        load.sent = false;
        load.refused = false;
        load.prepared = None;
        if load.ended {
            load.ended = false;
            load.playing = false;
            load.position_ms = 0;
        }
        // Until the new player plays, the song stands still where it was. It is a new start there.
        let still = load.stand_still();
        load.still = false;
        load.moved = false;
        self.open_view(open).or(still)
    }

    fn open_view(&mut self, open: impl FnOnce(u32) -> Option<V>) -> Option<PlayerReport> {
        self.view_id = self.view_id.wrapping_add(1);
        self.view = open(self.view_id);
        if self.view.is_none() {
            return self.fail();
        }
        self.bridge_deadline = Some(Instant::now() + BRIDGE_TIMEOUT);
        None
    }

    /// Ends the playlist reading as failed, so the router is told and its one-link slot frees.
    fn give_up_listing(&mut self) {
        if let Some(list) = self.listing.take() {
            self.listed = Some(Listing::Failed { id: list.id });
        }
    }

    fn send_list(&mut self) {
        let Some(list) = self.listing.as_ref() else {
            return;
        };
        if !self.bridge_ready || list.sent {
            return;
        }
        let sent = self.send(&WidgetCommand::List {
            list_id: list.id,
            permalink: list.permalink.clone(),
        });
        if sent {
            if let Some(list) = self.listing.as_mut() {
                list.sent = true;
            }
        } else {
            self.give_up_listing();
        }
    }

    /// False when the player did not take the song. True as well when there is nothing to send yet.
    fn send_load(&mut self) -> bool {
        let Some(load) = self.current.as_ref() else {
            return true;
        };
        if !self.bridge_ready || load.sent {
            return true;
        }
        let loaded = self.send(&WidgetCommand::Load {
            load_id: load.id,
            permalink: load.permalink.clone(),
            volume: self.permille(self.gain),
        }) && (load.position_ms == 0
            || self.send(&WidgetCommand::Seek {
                position_ms: load.position_ms,
            }))
            && (!load.playing || self.send(&WidgetCommand::Play));
        if loaded && let Some(load) = &mut self.current {
            load.sent = true;
            load.heard = false;
            load.asked = load.playing;
            load.plays_again = 0;
            load.refused = false;
            self.quiet_ticks = 0;
            self.silent_ticks = 0;
        }
        loaded
    }

    /// Near the end of a song, loads the player of the next one. When the queue changes after that, the new next song's
    /// takes its place, or none when SoundCloud does not play what comes next.
    fn prepare_next(&mut self) {
        let Some(load) = self.current.as_mut() else {
            return;
        };
        let near_end = load.sent
            && load.playing
            && load.duration_ms > 0
            && load.position_ms.saturating_add(self.prepare_ahead_ms) >= load.duration_ms;
        let wanted = load
            .next
            .clone()
            .filter(|next| near_end || load.prepared.as_ref() == Some(next));
        if wanted == load.prepared {
            return;
        }
        load.prepared.clone_from(&wanted);
        // A player that takes nothing any more is noticed by its silence.
        self.send(&WidgetCommand::Prepare { permalink: wanted });
    }

    fn send(&self, command: &WidgetCommand) -> bool {
        self.view.as_ref().is_some_and(|view| view.send(command))
    }

    fn drop_view(&mut self) {
        // A playlist being read lives in the page that is going away.
        self.give_up_listing();
        self.drop_view_keeping_listing();
    }

    /// For a new view that takes over: a playlist being read is asked for again.
    fn drop_view_keeping_listing(&mut self) {
        if let Some(list) = &mut self.listing {
            list.sent = false;
        }
        self.view = None;
        self.idle_since = None;
        self.bridge_deadline = None;
        self.bridge_ready = false;
        self.tail = None;
        self.wanted = None;
    }

    /// The song can't play. The page stays, with the song that fades out behind it.
    fn clear_failed(&mut self, reason: UnavailableReason) -> Option<PlayerReport> {
        let entry = self.current.take()?.entry;
        self.failed_entry = Some(entry);
        if !self.send(&WidgetCommand::Clear) {
            self.drop_view();
        }
        Some(PlayerReport::Failed { entry, reason })
    }

    fn fail(&mut self) -> Option<PlayerReport> {
        self.drop_view();
        let entry = self.current.take()?.entry;
        self.failed_entry = Some(entry);
        Some(PlayerReport::Failed {
            entry,
            reason: UnavailableReason::SoundCloudUnavailable,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use banana_core::{
        player::{PlayerWindow, WindowSlot},
        track::TrackMeta,
    };
    use std::{cell::RefCell, rc::Rc};

    /// Every view opened, with what it was sent. A dead view takes nothing.
    #[derive(Clone, Default)]
    struct Views(Rc<RefCell<Vec<Vec<WidgetCommand>>>>, Rc<RefCell<bool>>);
    struct FakeView(Views, usize);

    impl Player for FakeView {
        fn send(&self, command: &WidgetCommand) -> bool {
            self.0.0.borrow_mut()[self.1].push(command.clone());
            !*self.0.1.borrow()
        }
    }

    impl Views {
        fn open(&self, id: u32) -> Option<FakeView> {
            self.0.borrow_mut().push(Vec::new());
            assert_eq!(self.0.borrow().len(), id as usize);
            Some(FakeView(self.clone(), id as usize - 1))
        }
        fn count(&self) -> u32 {
            u32::try_from(self.0.borrow().len()).unwrap()
        }
        fn last(&self) -> Vec<WidgetCommand> {
            self.0.borrow().last().unwrap().clone()
        }
    }

    fn window(entry: u64, playing: bool) -> PlayerCommand {
        PlayerCommand::LoadWindow(PlayerWindow {
            rev: WindowRev(1),
            current: Some(WindowSlot {
                entry: EntryId::from_raw(entry),
                track: TrackMeta {
                    identity: TrackIdentity::SoundCloud(link()),
                    library_id: None,
                    title: PlainText::sanitize("Song"),
                    artist: PlainText::sanitize("Uploader"),
                    album: None,
                    duration_ms: None,
                },
            }),
            next: [None, None],
            playing,
            position_ms: 0,
        })
    }

    #[test]
    fn a_chosen_device_gets_a_new_view_that_goes_on_where_the_song_was() {
        let (mut t, views) = playing();
        let device = |name: &str| banana_playback::WebDevice {
            name: name.into(),
            nth: 0,
            of: 1,
        };
        let output = |seq, device| WebOutput { seq, device };
        assert_eq!(
            t.set_output(output(1, Some(device("Speakers"))), |id| views.open(id)),
            None
        );
        assert!(t.wants_device());
        assert_eq!(views.count(), 2);
        assert_eq!(t.event(2, WidgetEvent::BridgeReady {}), None);
        let sent = views.last();
        assert!(matches!(sent[0], WidgetCommand::Output { seq: 1, .. }));
        assert!(matches!(sent[1], WidgetCommand::Load { .. }));
        assert_eq!(
            sent[2],
            WidgetCommand::Seek {
                position_ms: 60_000
            }
        );
        assert_eq!(sent[3], WidgetCommand::Play);
        // Between two devices the same view switches.
        t.set_output(output(2, Some(device("Monitor"))), |id| views.open(id));
        assert_eq!(views.count(), 2);
        assert!(matches!(
            views.last().last(),
            Some(WidgetCommand::Output { seq: 2, .. })
        ));
        assert_eq!(t.event(2, WidgetEvent::Output { seq: 2, ok: false }), None);
        assert_eq!(t.take_output_status(), Some((2, false)));
        // Back to the Windows default is the private view again.
        t.set_output(output(3, None), |id| views.open(id));
        assert!(!t.wants_device());
        assert_eq!(views.count(), 3);
    }

    #[test]
    fn another_output_during_a_blend_ends_the_song_before_with_its_view() {
        let (mut t, views) = playing();
        t.fade(SoundCloudFade::Tail, |id| views.open(id));
        t.command(window(2, true), |id| views.open(id));
        // From the Windows default to a device: a new view, with the current song only.
        let device = Some(banana_playback::WebDevice {
            name: "Speakers".into(),
            nth: 0,
            of: 1,
        });
        t.set_output(WebOutput { seq: 1, device }, |id| views.open(id));
        assert_eq!(views.count(), 2);
        t.event(2, WidgetEvent::BridgeReady {});
        t.fade(SoundCloudFade::TailGain(500), |id| views.open(id));
        t.fade(SoundCloudFade::TailEnd, |id| views.open(id));
        let sent = views.last();
        assert!(
            matches!(sent[0], WidgetCommand::Output { seq: 1, .. }),
            "{sent:?}"
        );
        assert!(
            sent.iter()
                .any(|sent| matches!(sent, WidgetCommand::Load { load_id: 2, .. }))
        );
        let tail = |sent: &WidgetCommand| {
            matches!(
                sent,
                WidgetCommand::TailVolume { .. } | WidgetCommand::TailEnd
            )
        };
        assert!(!sent.iter().any(tail), "{sent:?}");
    }

    /// `window(entry, true)` with the song after it.
    fn followed_by(entry: u64, next: &str) -> PlayerCommand {
        let PlayerCommand::LoadWindow(mut window) = window(entry, true) else {
            unreachable!()
        };
        let mut slot = window.current.clone().unwrap();
        slot.track.identity = TrackIdentity::SoundCloud(Permalink::parse(next).unwrap());
        window.next[0] = Some(slot);
        PlayerCommand::LoadWindow(window)
    }

    #[test]
    fn the_player_of_the_next_song_is_loaded_near_the_end_and_once() {
        let prepared = |views: &Views| -> Vec<Option<String>> {
            let sent = views.last();
            let links = sent.iter().filter_map(|command| match command {
                WidgetCommand::Prepare { permalink } => {
                    Some(permalink.as_ref().map(|link| link.as_str().to_owned()))
                }
                _ => None,
            });
            links.collect()
        };
        let (link_one, link_two) = (
            "https://soundcloud.com/artist/one",
            "https://soundcloud.com/artist/two",
        );
        let (mut t, views) = playing();
        let open = |id| views.open(id);
        assert_eq!(t.command(followed_by(1, link_one), open), None);
        t.event(1, progress(1, 199_000));
        assert!(prepared(&views).is_empty(), "the length is not known yet");
        t.event(
            1,
            WidgetEvent::Duration {
                load_id: 1,
                duration_ms: 200_000,
            },
        );
        t.event(1, progress(1, 184_000));
        assert!(prepared(&views).is_empty(), "too early");
        t.event(1, progress(1, 185_000));
        t.event(1, progress(1, 186_000));
        let (one, two) = (Some(link_one.to_owned()), Some(link_two.to_owned()));
        assert_eq!(prepared(&views), std::slice::from_ref(&one));
        // Another song is next now, then none: the player loaded ahead goes at once, and only once.
        assert_eq!(t.command(followed_by(1, link_two), open), None);
        assert_eq!(prepared(&views), [one.clone(), two.clone()]);
        assert_eq!(t.command(window(1, true), open), None);
        t.event(1, progress(1, 188_000));
        assert_eq!(prepared(&views), [one.clone(), two.clone(), None]);
        // Back to an earlier place: the one that is loaded stays, but another next song waits for the end again.
        assert_eq!(t.command(followed_by(1, link_one), open), None);
        t.event(1, progress(1, 60_000));
        assert_eq!(prepared(&views).len(), 4);
        assert_eq!(t.command(followed_by(1, link_two), open), None);
        assert_eq!(prepared(&views), [one.clone(), two, None, one, None]);
    }

    fn link() -> Permalink {
        Permalink::parse("https://soundcloud.com/artist/track").unwrap()
    }

    type Transport = WidgetTransport<FakeView>;

    /// Song 1 plays in the first view and is at one minute.
    fn playing() -> (Transport, Views) {
        let (mut t, views) = (Transport::new(40, false), Views::default());
        assert_eq!(t.command(window(1, true), |id| views.open(id)), None);
        start(&mut t, &views, 1);
        (t, views)
    }

    /// The newest view answers, loads song `load_id` and plays it to one minute.
    fn start(t: &mut Transport, views: &Views, load_id: u32) {
        let view = views.count();
        assert_eq!(t.event(view, WidgetEvent::BridgeReady {}), None);
        t.event(view, WidgetEvent::Ready { load_id });
        assert!(matches!(
            t.event(view, WidgetEvent::Play { load_id }),
            Some(PlayerReport::Started { .. })
        ));
        t.event(view, progress(load_id, 60_000));
    }

    fn progress(load_id: u32, position_ms: u32) -> WidgetEvent {
        WidgetEvent::Progress {
            load_id,
            position_ms,
        }
    }

    fn loading(entry: u64) -> Option<PlayerReport> {
        Some(PlayerReport::Loading {
            entry: EntryId::from_raw(entry),
        })
    }

    fn failed(entry: u64) -> Option<PlayerReport> {
        Some(PlayerReport::Failed {
            entry: EntryId::from_raw(entry),
            reason: UnavailableReason::SoundCloudUnavailable,
        })
    }

    #[test]
    fn a_lost_player_goes_on_once_from_where_it_was_and_then_fails() {
        let (mut t, views) = playing();
        assert_eq!(t.lost(1, |id| views.open(id)), loading(1));
        assert_eq!(views.count(), 2);
        // The old view's last words change nothing.
        assert_eq!(t.event(1, progress(1, 90_000)), None);
        assert_eq!(t.lost(1, |id| views.open(id)), None);
        start(&mut t, &views, 1);
        assert_eq!(
            views.last(),
            [
                WidgetCommand::Load {
                    load_id: 1,
                    permalink: link(),
                    volume: 64
                },
                WidgetCommand::Seek {
                    position_ms: 60_000
                },
                WidgetCommand::Play,
            ]
        );
        assert_eq!(t.lost(2, |id| views.open(id)), failed(1));
        assert_eq!(views.count(), 2, "no third player");
        // The next song starts with a new player and has its own second chance.
        assert_eq!(t.command(window(2, true), |id| views.open(id)), None);
        start(&mut t, &views, 2);
        assert_eq!(t.lost(3, |id| views.open(id)), loading(2));
        assert_eq!(views.count(), 4);
    }

    #[test]
    fn a_player_that_says_nothing_while_it_should_play_counts_as_lost() {
        let (mut t, views) = playing();
        let now = Instant::now();
        let ticks = |t: &mut Transport, n: u8| {
            (0..n)
                .filter_map(|_| t.tick(now, |id| views.open(id)))
                .last()
        };
        ticks(&mut t, QUIET_TICKS - 1);
        t.event(1, progress(1, 61_000));
        ticks(&mut t, QUIET_TICKS - 1);
        assert_eq!(views.count(), 1, "a word in time is enough");
        t.command(PlayerCommand::Pause, |id| views.open(id));
        ticks(&mut t, 50);
        assert_eq!(views.count(), 1, "a paused player may be quiet");
        t.command(PlayerCommand::Play, |id| views.open(id));
        ticks(&mut t, QUIET_TICKS);
        assert_eq!(views.count(), 2);
        start(&mut t, &views, 1);
        assert_eq!(ticks(&mut t, QUIET_TICKS), failed(1));
        assert_eq!(views.count(), 2);
    }

    #[test]
    fn a_player_with_nothing_to_do_closes_after_ten_minutes_and_the_next_song_opens_one() {
        let (mut t, views) = playing();
        let now = Instant::now();
        let tick = |t: &mut Transport, minute: u64| {
            let report = t.tick(now + Duration::from_secs(60 * minute), |id| views.open(id));
            assert_eq!(report, None);
            t.view.is_some()
        };
        t.command(PlayerCommand::Pause, |id| views.open(id));
        assert!(tick(&mut t, 0) && tick(&mut t, 60), "a paused song stays");
        // The song leaves and still fades out behind one of another player.
        t.fade(SoundCloudFade::Tail, |id| views.open(id));
        assert!(tick(&mut t, 120), "until its end is over");
        t.fade(SoundCloudFade::TailEnd, |id| views.open(id));
        assert!(tick(&mut t, 121) && tick(&mut t, 130), "nine minutes");
        assert!(!tick(&mut t, 131), "ten");
        // Its going is no loss, and nothing opens until there is a song again.
        assert_eq!(t.lost(1, |id| views.open(id)), None);
        assert!(!tick(&mut t, 200));
        assert_eq!(views.count(), 1);
        assert_eq!(t.command(window(2, true), |id| views.open(id)), None);
        start(&mut t, &views, 2);
        assert_eq!(views.count(), 2);
    }

    #[test]
    fn a_song_loaded_and_cleared_between_ticks_restarts_the_wait() {
        let (mut t, views) = playing();
        let now = Instant::now();
        let open = |id| views.open(id);
        t.command(PlayerCommand::ResetSession, open);
        t.tick(now, open);
        t.command(window(2, true), open);
        t.command(PlayerCommand::ResetSession, open);
        t.tick(now + REST_TIME, open);
        assert!(t.view.is_some());
        t.tick(now + REST_TIME * 2, open);
        assert!(t.view.is_none());
    }

    #[test]
    fn a_playlist_that_is_read_in_between_gives_an_idle_player_ten_more_minutes() {
        let (mut t, views) = playing();
        let now = Instant::now();
        let second = |seconds| now + Duration::from_secs(seconds);
        t.command(PlayerCommand::ResetSession, |id| views.open(id));
        t.tick(second(0), |id| views.open(id));
        let request = |id| ListRequest {
            id,
            permalink: Permalink::parse("https://soundcloud.com/artist/sets/list").unwrap(),
        };
        t.list(request(7), |id| views.open(id));
        t.listing.as_mut().unwrap().deadline = second(610);
        t.tick(second(600), |id| views.open(id));
        assert!(t.view.is_some(), "it reads");
        t.event(1, WidgetEvent::ListFailed { list_id: 7 });
        assert!(matches!(t.take_listing(), Some(Listing::Failed { id: 7 })));
        t.tick(second(602), |id| views.open(id));
        t.tick(second(1_200), |id| views.open(id));
        assert!(t.view.is_some());
        // Asked and answered between two ticks.
        t.list(request(8), |id| views.open(id));
        t.event(
            1,
            WidgetEvent::Members {
                list_id: 8,
                total: 0,
                members: vec![],
            },
        );
        t.tick(second(1_202), |id| views.open(id));
        t.tick(second(1_800), |id| views.open(id));
        assert!(t.view.is_some());
        t.tick(second(1_802), |id| views.open(id));
        assert!(t.view.is_none());
        // A completed answer survives closing the view.
        assert!(matches!(
            t.take_listing(),
            Some(Listing::Members { id: 8, .. })
        ));
        assert!(t.take_listing().is_none());
    }

    #[test]
    fn a_song_loaded_early_keeps_an_idle_player_until_it_plays_or_something_else_follows() {
        let (mut t, views) = playing();
        let now = Instant::now();
        let tick = |t: &mut Transport, second: u64| {
            let report = t.tick(now + Duration::from_secs(second), |id| views.open(id));
            assert_eq!(report, None);
            t.view.is_some()
        };
        let prepare = |t: &mut Transport, song| {
            assert_eq!(
                t.fade(SoundCloudFade::Prepare(song), |id| views.open(id)),
                None
            );
        };
        t.command(PlayerCommand::ResetSession, |id| views.open(id));
        assert!(tick(&mut t, 0) && tick(&mut t, 598));
        // A song from the PC is near its end, and the listener pauses it there for an hour.
        prepare(&mut t, Some(link()));
        assert!(tick(&mut t, 600) && tick(&mut t, 4_200));
        prepare(&mut t, None);
        assert!(tick(&mut t, 4_202) && tick(&mut t, 4_800));
        prepare(&mut t, Some(link()));
        t.command(window(2, true), |id| views.open(id));
        assert!(tick(&mut t, 4_802));
        t.command(PlayerCommand::ResetSession, |id| views.open(id));
        assert!(tick(&mut t, 4_804) && tick(&mut t, 5_402));
        assert!(!tick(&mut t, 5_404), "it has played and is not wanted");
        assert_eq!(views.count(), 1);
    }

    #[test]
    fn a_player_that_waits_for_the_network_keeps_its_song_and_its_second_chance() {
        let (mut t, views) = playing();
        let now = Instant::now();
        assert_eq!(t.tick(now, |id| views.open(id)), None);
        t.event(1, progress(1, 62_000));
        assert_eq!(t.tick(now, |id| views.open(id)), None);
        assert_eq!(
            views.last().last(),
            Some(&WidgetCommand::Play),
            "a song that goes on is not asked"
        );
        // Three minutes without sound. The player answers each time, and that it stands still is said once.
        let mut told = Vec::new();
        for _ in 0..90 {
            assert_eq!(t.tick(now, |id| views.open(id)), None);
            if views.last().last() == Some(&WidgetCommand::Check) {
                told.extend(t.event(1, WidgetEvent::Alive { load_id: 1 }));
            }
        }
        assert_eq!(told, Vec::from_iter(loading(1)));
        assert_eq!(views.count(), 1);
        // An answer from another player does not count for this one.
        for _ in 0..QUIET_TICKS {
            t.event(0, WidgetEvent::Alive { load_id: 1 });
            assert_eq!(t.tick(now, |id| views.open(id)), None);
        }
        assert_eq!(views.count(), 2, "it stopped answering");
        start(&mut t, &views, 1);
    }

    /// Two ticks without a word, and the answer to the question that follows.
    fn asked(t: &mut Transport, views: &Views) -> Option<PlayerReport> {
        for _ in 0..STILL_TICKS {
            assert_eq!(t.tick(Instant::now(), |id| views.open(id)), None);
        }
        assert_eq!(views.last().last(), Some(&WidgetCommand::Check));
        t.event(1, WidgetEvent::Alive { load_id: 1 })
    }

    #[test]
    fn a_song_that_stops_in_the_middle_stands_still_until_it_moves() {
        let (mut t, views) = playing();
        let entry = EntryId::from_raw(1);
        let started = Some(PlayerReport::Started { entry });
        let at = |position_ms| Some(PlayerReport::Position { entry, position_ms });
        assert_eq!(asked(&mut t, &views), loading(1));
        assert_eq!(asked(&mut t, &views), None, "said once");
        // A seek is answered with its own place, and Play comes before the sound. Neither is a move.
        t.command(
            PlayerCommand::Seek {
                position_ms: 90_000,
            },
            |id| views.open(id),
        );
        let actual = 90_020;
        assert_eq!(
            t.event(
                1,
                WidgetEvent::Seeked {
                    load_id: 1,
                    position_ms: actual,
                },
            ),
            at(actual),
            "the widget can land at a slightly different position without playing"
        );
        assert_eq!(t.event(1, WidgetEvent::Play { load_id: 1 }), None);
        assert_eq!(t.event(1, progress(1, actual)), at(actual));
        assert_eq!(t.event(1, progress(1, 90_210)), started);
        assert_eq!(t.event(1, progress(1, 90_420)), at(90_420));
        // It can stop again.
        assert_eq!(asked(&mut t, &views), loading(1));
        // Paused and played while it stands still: a start like any other.
        t.command(PlayerCommand::Pause, |id| views.open(id));
        t.command(PlayerCommand::Play, |id| views.open(id));
        assert_eq!(t.event(1, WidgetEvent::Play { load_id: 1 }), started);
        assert_eq!(t.event(1, progress(1, 90_630)), at(90_630));
        assert_eq!(views.count(), 1);
    }

    #[test]
    fn a_song_that_starts_plays_pauses_or_ends_does_not_stand_still() {
        let (mut t, views) = (Transport::new(40, false), Views::default());
        t.command(window(1, true), |id| views.open(id));
        t.event(1, WidgetEvent::BridgeReady {});
        assert_eq!(asked(&mut t, &views), None, "it loads");
        t.event(1, WidgetEvent::Ready { load_id: 1 });
        t.event(1, WidgetEvent::Play { load_id: 1 });
        t.event(1, progress(1, 0));
        assert_eq!(
            asked(&mut t, &views),
            None,
            "its sound comes after its Play"
        );
        // One place between two questions is enough, however late.
        for second in 1..20 {
            t.event(1, progress(1, second * 1_000));
            t.tick(Instant::now(), |id| views.open(id));
            assert_eq!(t.event(1, WidgetEvent::Alive { load_id: 1 }), None);
        }
        t.command(PlayerCommand::Pause, |id| views.open(id));
        for _ in 0..10 {
            t.tick(Instant::now(), |id| views.open(id));
            // An answer from before the pause.
            assert_eq!(t.event(1, WidgetEvent::Alive { load_id: 1 }), None);
        }
        t.command(PlayerCommand::Play, |id| views.open(id));
        t.event(1, WidgetEvent::Play { load_id: 1 });
        assert_eq!(asked(&mut t, &views), None, "Play after a pause");
        t.event(1, progress(1, 21_000));
        t.event(1, WidgetEvent::Finish { load_id: 1 });
        for _ in 0..10 {
            t.tick(Instant::now(), |id| views.open(id));
            assert_eq!(t.event(1, WidgetEvent::Alive { load_id: 1 }), None);
        }
        // The next song starts on its own.
        t.command(window(2, true), |id| views.open(id));
        for _ in 0..STILL_TICKS {
            t.tick(Instant::now(), |id| views.open(id));
        }
        assert_eq!(t.event(1, WidgetEvent::Alive { load_id: 2 }), None);
    }

    /// A song whose player is up and got Play, on a Mac.
    fn starting() -> (Transport, Views) {
        let (mut t, views) = (Transport::new(40, false), Views::default());
        t.plays_again = true;
        t.command(window(1, true), |id| views.open(id));
        t.event(1, WidgetEvent::BridgeReady {});
        t.event(1, WidgetEvent::Ready { load_id: 1 });
        (t, views)
    }

    /// WebKit refuses the sound: the player says play, and a moment later pauses, which it says twice.
    fn refuse(t: &mut Transport, load_id: u32) {
        assert!(matches!(
            t.event(1, WidgetEvent::Play { load_id }),
            Some(PlayerReport::Started { .. })
        ));
        for _ in 0..2 {
            assert_eq!(t.event(1, WidgetEvent::Pause { load_id }), None);
        }
    }

    fn plays(views: &Views) -> usize {
        let last = views.last();
        let plays = last.iter().filter(|sent| **sent == WidgetCommand::Play);
        plays.count()
    }

    fn stopped(entry: u64, position_ms: u32) -> Option<PlayerReport> {
        Some(PlayerReport::PausedElsewhere {
            entry: EntryId::from_raw(entry),
            position_ms,
        })
    }

    #[test]
    fn a_song_that_pauses_by_itself_before_it_moves_gets_play_once_more() {
        let (mut t, views) = starting();
        assert_eq!(plays(&views), 1);
        refuse(&mut t, 1);
        assert_eq!(plays(&views), 2, "one Play for both words");
        assert_eq!(views.last().last(), Some(&WidgetCommand::Play));
        t.event(1, WidgetEvent::Play { load_id: 1 });
        t.event(1, progress(1, 250));
        // From here on the song is its own: a pause that comes now is left alone.
        t.event(1, WidgetEvent::Play { load_id: 1 });
        assert_eq!(t.event(1, WidgetEvent::Pause { load_id: 1 }), None);
        t.event(1, progress(1, 1_000));
        assert_eq!(t.event(1, WidgetEvent::Pause { load_id: 1 }), None);
        assert_eq!(plays(&views), 2);
        assert_eq!(t.tick(Instant::now(), |id| views.open(id)), None);
        assert_eq!(views.count(), 1);
    }

    #[test]
    fn a_place_that_stands_still_is_no_sound_at_the_start_of_a_song() {
        let (mut t, views) = starting();
        for again in 1..=PLAYS_AGAIN {
            t.event(1, WidgetEvent::Play { load_id: 1 });
            t.event(1, progress(1, 0));
            assert!(!t.has_heard_song());
            for _ in 0..2 {
                assert_eq!(t.event(1, WidgetEvent::Pause { load_id: 1 }), None);
            }
            assert_eq!(plays(&views), 1 + usize::from(again));
        }
        // Nor does it take back that the last one was refused.
        refuse(&mut t, 1);
        t.event(1, progress(1, 0));
        assert_eq!(t.tick(Instant::now(), |id| views.open(id)), stopped(1, 0));
    }

    #[test]
    fn a_place_that_stands_still_is_no_sound_in_the_middle_of_a_song() {
        // The new player may name its start before it has jumped to the place of the song.
        for before_the_jump in [false, true] {
            let (mut t, views) = playing();
            t.plays_again = true;
            t.lost(1, |id| views.open(id));
            t.event(2, WidgetEvent::BridgeReady {});
            t.event(2, WidgetEvent::Ready { load_id: 1 });
            t.event(2, WidgetEvent::Play { load_id: 1 });
            if before_the_jump {
                t.event(2, progress(1, 0));
            }
            let seeked = WidgetEvent::Seeked {
                load_id: 1,
                position_ms: 60_020,
            };
            t.event(2, seeked);
            t.event(2, progress(1, 60_020));
            assert!(!t.has_heard_song());
            for _ in 0..2 {
                assert_eq!(t.event(2, WidgetEvent::Pause { load_id: 1 }), None);
            }
            assert_eq!(plays(&views), 2, "{before_the_jump}");
            t.event(2, WidgetEvent::Play { load_id: 1 });
            t.event(2, progress(1, 60_250));
            assert!(t.has_heard_song());
            t.event(2, WidgetEvent::Pause { load_id: 1 });
            assert_eq!(plays(&views), 2, "it was heard");
        }
    }

    #[test]
    fn a_song_that_never_starts_stops_and_fails_after_a_few_plays() {
        let (mut t, views) = starting();
        for again in 1..=PLAYS_AGAIN {
            refuse(&mut t, 1);
            assert_eq!(plays(&views), 1 + usize::from(again));
        }
        refuse(&mut t, 1);
        assert_eq!(plays(&views), 1 + usize::from(PLAYS_AGAIN), "no more");
        // First it stops, so the queue does not take the next song, and then it says why.
        assert!(t.needs_ticks());
        assert_eq!(t.tick(Instant::now(), |id| views.open(id)), stopped(1, 0));
        assert_eq!(views.last().last(), Some(&WidgetCommand::Pause));
        assert!(t.needs_ticks());
        assert_eq!(t.tick(Instant::now(), |id| views.open(id)), failed(1));
        assert_eq!(views.last().last(), Some(&WidgetCommand::Clear));
        assert!(!t.needs_ticks());
        assert_eq!(views.count(), 1);
    }

    #[test]
    fn a_song_that_starts_after_all_does_not_fail() {
        let last_refusal = || {
            let (mut t, views) = starting();
            for _ in 0..=PLAYS_AGAIN {
                refuse(&mut t, 1);
            }
            (t, views)
        };
        let (mut t, views) = last_refusal();
        t.event(1, WidgetEvent::Play { load_id: 1 });
        t.event(1, progress(1, 250));
        assert_eq!(t.tick(Instant::now(), |id| views.open(id)), None);

        // Play in between starts anew, with as many tries.
        let (mut t, views) = last_refusal();
        assert_eq!(t.tick(Instant::now(), |id| views.open(id)), stopped(1, 0));
        t.command(PlayerCommand::Play, |id| views.open(id));
        let before = plays(&views);
        refuse(&mut t, 1);
        assert_eq!(plays(&views), before + 1);
        assert_eq!(t.tick(Instant::now(), |id| views.open(id)), None);

        // The next song does not take over the end of this one.
        let (mut t, views) = last_refusal();
        t.command(window(2, true), |id| views.open(id));
        assert_eq!(t.tick(Instant::now(), |id| views.open(id)), None);
        refuse(&mut t, 2);
        assert_eq!(views.last().last(), Some(&WidgetCommand::Play));
    }

    /// The button, a media key, Control Center and Mash all end in the same command.
    #[test]
    fn a_pause_that_was_asked_for_stays() {
        // While the song loads, and after its player was refused.
        for refused in [false, true] {
            let (mut t, views) = starting();
            if refused {
                refuse(&mut t, 1);
            }
            t.event(1, WidgetEvent::Play { load_id: 1 });
            t.command(PlayerCommand::Pause, |id| views.open(id));
            let before = plays(&views);
            for _ in 0..2 {
                assert!(matches!(
                    t.event(1, WidgetEvent::Pause { load_id: 1 }),
                    Some(PlayerReport::Paused { .. })
                ));
            }
            assert_eq!(plays(&views), before);
            // Play again at once: the late word of that pause is not one of its own.
            t.command(PlayerCommand::Play, |id| views.open(id));
            assert_eq!(t.event(1, WidgetEvent::Pause { load_id: 1 }), None);
            assert_eq!(plays(&views), before + 1);
        }
        // After the last try as well: it is paused, and no failure.
        let (mut t, views) = starting();
        for _ in 0..=PLAYS_AGAIN {
            refuse(&mut t, 1);
        }
        t.command(PlayerCommand::Pause, |id| views.open(id));
        assert!(!t.needs_ticks());
        assert_eq!(t.tick(Instant::now(), |id| views.open(id)), None);
        // A song that is put there paused has nothing to start.
        let (mut t, views) = (Transport::new(40, false), Views::default());
        t.plays_again = true;
        t.command(window(1, false), |id| views.open(id));
        t.event(1, WidgetEvent::BridgeReady {});
        t.event(1, WidgetEvent::Ready { load_id: 1 });
        t.event(1, WidgetEvent::Pause { load_id: 1 });
        assert_eq!(plays(&views), 0);
    }

    /// Headphones that are pulled out, the end of a song and one that is only a preview.
    #[test]
    fn a_song_that_was_heard_ended_or_failed_gets_no_play() {
        let (mut t, views) = playing();
        t.plays_again = true;
        let before = plays(&views);
        for _ in 0..2 {
            assert_eq!(t.event(1, WidgetEvent::Pause { load_id: 1 }), None);
        }
        assert_eq!(plays(&views), before, "in the middle");
        // It goes on after a pause: its player was heard before, so WebKit has nothing to refuse.
        t.command(PlayerCommand::Pause, |id| views.open(id));
        t.command(PlayerCommand::Play, |id| views.open(id));
        t.event(1, WidgetEvent::Play { load_id: 1 });
        t.event(1, WidgetEvent::Pause { load_id: 1 });
        assert_eq!(plays(&views), before + 1);

        let (mut t, views) = starting();
        t.event(1, WidgetEvent::Play { load_id: 1 });
        t.event(1, WidgetEvent::Finish { load_id: 1 });
        t.event(1, WidgetEvent::Pause { load_id: 1 });
        assert_eq!(plays(&views), 1, "at the end");

        let (mut t, views) = starting();
        let preview = WidgetEvent::Error {
            load_id: 1,
            reason: WidgetError::Preview,
        };
        assert!(t.event(1, preview).is_some());
        t.event(1, WidgetEvent::Pause { load_id: 1 });
        assert_eq!(
            views.last().last(),
            Some(&WidgetCommand::Clear),
            "a preview"
        );
    }

    #[test]
    fn a_new_player_and_a_song_behind_a_blend_may_be_refused_too() {
        // In the middle of a song, when its player was lost.
        let (mut t, views) = playing();
        t.plays_again = true;
        t.lost(1, |id| views.open(id));
        t.event(2, WidgetEvent::BridgeReady {});
        t.event(2, WidgetEvent::Ready { load_id: 1 });
        t.event(2, WidgetEvent::Play { load_id: 1 });
        t.event(2, WidgetEvent::Pause { load_id: 1 });
        t.event(2, WidgetEvent::Pause { load_id: 1 });
        assert_eq!(plays(&views), 2);

        // The song before fades out. Its own words do nothing, and it goes on when the next one never starts.
        let (mut t, views) = playing();
        t.plays_again = true;
        t.fade(SoundCloudFade::Tail, |id| views.open(id));
        t.command(window(2, true), |id| views.open(id));
        t.event(1, WidgetEvent::Ready { load_id: 2 });
        let before = plays(&views);
        t.event(1, WidgetEvent::Play { load_id: 2 });
        t.event(1, WidgetEvent::Pause { load_id: 1 });
        assert_eq!(plays(&views), before);
        for _ in 0..=PLAYS_AGAIN {
            refuse(&mut t, 2);
        }
        assert_eq!(plays(&views), before + usize::from(PLAYS_AGAIN));
        assert_eq!(t.tick(Instant::now(), |id| views.open(id)), stopped(2, 0));
        assert_eq!(t.tick(Instant::now(), |id| views.open(id)), failed(2));
        assert_eq!(views.count(), 1, "the page stays for the end of the blend");
        assert!(t.tail.is_some());
    }

    /// The first place after a jump may be the old one, or a little before the new one. Once the song goes on from there it
    /// was heard, and a pause is no longer one of WebKit's.
    fn heard_within(t: &mut Transport, views: &Views, load_id: u32, places: &[u32], most: usize) {
        let view = views.count();
        let needed = places.iter().position(|place| {
            t.event(view, progress(load_id, *place));
            t.current.as_ref().unwrap().heard
        });
        assert!(needed.is_some_and(|at| at < most), "{places:?}: {needed:?}");
        assert!(t.has_heard_song());
        let before = plays(views);
        for _ in 0..2 {
            t.event(view, WidgetEvent::Pause { load_id });
        }
        assert_eq!(plays(views), before, "{places:?}");
        assert!(!t.current.as_ref().unwrap().refused);
    }

    #[test]
    fn a_song_that_really_plays_counts_as_heard_at_its_first_or_second_place() {
        let started = || {
            let (mut t, views) = starting();
            t.event(1, WidgetEvent::Play { load_id: 1 });
            (t, views)
        };
        for (places, most) in [(&[180][..], 1), (&[0, 180], 2)] {
            let (mut t, views) = started();
            heard_within(&mut t, &views, 1, places, most);
        }
        // A jump right after the start, with the player's word for it or without.
        for to in [0, 500, 90_000] {
            for told in [false, true] {
                let (mut t, views) = started();
                t.current.as_mut().unwrap().position_ms = 60_000;
                t.command(PlayerCommand::Seek { position_ms: to }, |id| views.open(id));
                if told {
                    let position_ms = to + 20;
                    let seeked = WidgetEvent::Seeked {
                        load_id: 1,
                        position_ms,
                    };
                    t.event(1, seeked);
                }
                heard_within(&mut t, &views, 1, &[to + 20, to + 220, to + 420], 2);
            }
        }
        // The place from before the jump still comes after it.
        let (mut t, views) = started();
        t.current.as_mut().unwrap().position_ms = 60_000;
        t.command(PlayerCommand::Seek { position_ms: 500 }, |id| {
            views.open(id)
        });
        t.event(1, progress(1, 400));
        heard_within(&mut t, &views, 1, &[520, 720], 2);
        // A new player in the middle of a song starts a little before the saved place.
        let (mut t, views) = playing();
        t.plays_again = true;
        t.lost(1, |id| views.open(id));
        t.event(2, WidgetEvent::BridgeReady {});
        t.event(2, WidgetEvent::Ready { load_id: 1 });
        t.event(2, WidgetEvent::Play { load_id: 1 });
        heard_within(&mut t, &views, 1, &[59_100, 59_300], 2);
        // The next song of a blend. The last words of the one before do not count for it.
        let (mut t, views) = playing();
        t.plays_again = true;
        t.fade(SoundCloudFade::Tail, |id| views.open(id));
        t.command(window(2, true), |id| views.open(id));
        t.event(1, WidgetEvent::Ready { load_id: 2 });
        t.event(1, WidgetEvent::Play { load_id: 2 });
        t.event(1, progress(1, 190_000));
        assert!(!t.current.as_ref().unwrap().heard);
        heard_within(&mut t, &views, 2, &[150], 1);
    }

    #[test]
    fn a_jump_does_not_take_back_that_a_song_was_heard() {
        let (mut t, views) = starting();
        t.event(1, WidgetEvent::Play { load_id: 1 });
        t.event(1, progress(1, 5_000));
        t.command(PlayerCommand::Seek { position_ms: 0 }, |id| views.open(id));
        t.event(1, progress(1, 0));
        let before = plays(&views);
        t.event(1, WidgetEvent::Pause { load_id: 1 });
        assert_eq!(plays(&views), before);
    }

    #[test]
    fn only_a_place_further_on_takes_back_that_the_last_play_was_refused() {
        for (place, stops) in [(59_000, true), (60_300, false)] {
            let (mut t, views) = starting();
            t.current.as_mut().unwrap().position_ms = 60_000;
            for _ in 0..=PLAYS_AGAIN {
                refuse(&mut t, 1);
            }
            t.event(1, progress(1, place));
            let report = t.tick(Instant::now(), |id| views.open(id));
            assert_eq!(report.is_some(), stops, "{place}");
        }
    }

    /// WebView2 starts a hidden song. A pause there is what it was before.
    #[test]
    fn windows_sends_no_second_play() {
        let mac = cfg!(target_os = "macos");
        assert_eq!(Transport::new(40, false).plays_again, mac);
        let (mut t, views) = starting();
        t.plays_again = false;
        for _ in 0..5 {
            refuse(&mut t, 1);
        }
        assert_eq!(plays(&views), 1);
        assert_eq!(t.tick(Instant::now(), |id| views.open(id)), None);
    }

    #[test]
    fn a_player_that_answers_but_never_plays_on_is_replaced_once_and_then_fails() {
        let (mut t, views) = playing();
        // The player says each time that it is there. Returns the first report, or None when a new player was opened.
        let wait = |t: &mut Transport, ticks: u8| {
            let view = views.count();
            (0..ticks).find_map(|_| {
                let report = t.tick(Instant::now(), |id| views.open(id));
                t.event(view, WidgetEvent::Alive { load_id: 1 });
                report
            })
        };
        assert_eq!(wait(&mut t, SILENT_TICKS - 1), None);
        t.event(1, progress(1, 61_000));
        assert_eq!(wait(&mut t, SILENT_TICKS - 1), None);
        assert_eq!(views.count(), 1, "a song that goes on starts the wait anew");
        assert_eq!(wait(&mut t, 1), None);
        assert_eq!(views.count(), 2);
        start(&mut t, &views, 1);
        assert_eq!(wait(&mut t, SILENT_TICKS), failed(1));
        assert_eq!(views.count(), 2);
    }

    /// Ticks at which the player names the same place twice, as it would many times. Returns what the host was told other
    /// than that place, and stops at a new player.
    fn repeat(t: &mut Transport, views: &Views, at: u32, ticks: u8) -> Vec<PlayerReport> {
        let view = views.count();
        let mut told = Vec::new();
        for _ in 0..ticks {
            told.extend(t.tick(Instant::now(), |id| views.open(id)));
            if views.count() != view {
                break;
            }
            for _ in 0..2 {
                told.extend(t.event(view, progress(1, at)));
            }
        }
        told.retain(|report| !matches!(report, PlayerReport::Position { .. }));
        told
    }

    #[test]
    fn a_song_that_names_one_place_and_never_starts_is_replaced_once_and_then_fails() {
        let (mut t, views) = (Transport::new(40, false), Views::default());
        t.command(window(1, true), |id| views.open(id));
        for view in 1..=2 {
            t.event(view, WidgetEvent::BridgeReady {});
            t.event(view, WidgetEvent::Ready { load_id: 1 });
            t.event(view, WidgetEvent::Play { load_id: 1 });
            assert_eq!(repeat(&mut t, &views, 0, SILENT_TICKS - 1), []);
            assert_eq!(views.count(), view, "it still has its time");
            let told = repeat(&mut t, &views, 0, 1);
            assert_eq!(
                told,
                Vec::from_iter((view == 2).then(|| failed(1)).flatten())
            );
        }
        assert_eq!(views.count(), 2, "no third player");
    }

    #[test]
    fn a_song_that_names_one_place_in_the_middle_stands_still_until_it_moves() {
        let (mut t, views) = playing();
        let entry = EntryId::from_raw(1);
        let stands = Vec::from_iter(loading(1));
        assert_eq!(repeat(&mut t, &views, 60_000, STILL_TICKS - 1), []);
        assert_eq!(repeat(&mut t, &views, 60_000, SILENT_TICKS - 2), stands);
        // A move gives it all of its time back.
        assert_eq!(
            t.event(1, progress(1, 60_200)),
            Some(PlayerReport::Started { entry })
        );
        assert_eq!(repeat(&mut t, &views, 60_200, SILENT_TICKS - 1), stands);
        // So does a pause, after which it starts at the same place.
        t.command(PlayerCommand::Pause, |id| views.open(id));
        assert_eq!(repeat(&mut t, &views, 60_200, SILENT_TICKS), []);
        t.command(PlayerCommand::Play, |id| views.open(id));
        t.event(1, WidgetEvent::Play { load_id: 1 });
        assert_eq!(repeat(&mut t, &views, 60_200, SILENT_TICKS - 1), []);
        // And the song that is played again from its beginning.
        t.event(1, WidgetEvent::Finish { load_id: 1 });
        t.command(PlayerCommand::Seek { position_ms: 0 }, |id| views.open(id));
        t.command(PlayerCommand::Play, |id| views.open(id));
        t.event(1, WidgetEvent::Play { load_id: 1 });
        assert_eq!(repeat(&mut t, &views, 0, SILENT_TICKS - 1), []);
        assert_eq!(views.count(), 1);
        // A song that goes on, and a jump back to where it is, are no silence.
        for second in 1..=u32::from(SILENT_TICKS) * 2 {
            t.event(1, progress(1, second * 1_000));
            let back = PlayerCommand::Seek {
                position_ms: second * 1_000,
            };
            t.command(back, |id| views.open(id));
            assert_eq!(repeat(&mut t, &views, second * 1_000, 1), []);
        }
        assert_eq!(views.count(), 1);
    }

    #[test]
    fn a_song_that_ended_is_not_played_again_by_a_lost_player() {
        let (mut t, views) = playing();
        t.event(1, WidgetEvent::Finish { load_id: 1 });
        for _ in 0..50 {
            assert_eq!(t.tick(Instant::now(), |id| views.open(id)), None);
        }
        assert_eq!(views.count(), 1);
        assert_eq!(t.lost(1, |id| views.open(id)), None);
        t.event(2, WidgetEvent::BridgeReady {});
        assert!(matches!(views.last()[..], [WidgetCommand::Load { .. }]));
        t.command(PlayerCommand::Play, |id| views.open(id));
        assert_eq!(views.last().last(), Some(&WidgetCommand::Play));
    }

    #[test]
    fn a_view_that_takes_no_command_is_replaced_and_an_idle_one_is_only_dropped() {
        let (mut t, views) = playing();
        *views.1.borrow_mut() = true;
        assert_eq!(t.command(PlayerCommand::Pause, |id| views.open(id)), None);
        *views.1.borrow_mut() = false;
        assert_eq!(views.count(), 2);
        t.event(2, WidgetEvent::BridgeReady {});
        assert_eq!(views.last().len(), 2, "it stays paused where it was");
        t.command(PlayerCommand::ResetSession, |id| views.open(id));
        assert_eq!(t.lost(2, |id| views.open(id)), None);
        assert_eq!(views.count(), 2);
        t.command(window(2, true), |id| views.open(id));
        assert_eq!(views.count(), 3);
    }

    #[test]
    fn a_playlist_being_read_fails_with_its_player_and_the_song_goes_on() {
        let (mut t, views) = playing();
        let request = |id| ListRequest {
            id,
            permalink: Permalink::parse("https://soundcloud.com/artist/sets/list").unwrap(),
        };
        t.list(request(7), |id| views.open(id));
        assert!(t.take_listing().is_none());
        assert_eq!(t.lost(1, |id| views.open(id)), loading(1));
        assert!(matches!(t.take_listing(), Some(Listing::Failed { id: 7 })));
        start(&mut t, &views, 1);
        // Read again in the new player, also when no song is loaded.
        t.list(request(8), |id| views.open(id));
        assert!(matches!(
            views.last().last(),
            Some(WidgetCommand::List { list_id: 8, .. })
        ));
        t.event(2, WidgetEvent::ListFailed { list_id: 8 });
        assert!(matches!(t.take_listing(), Some(Listing::Failed { id: 8 })));
    }

    #[test]
    fn a_fade_takes_its_share_of_the_listeners_volume_and_gives_it_back_exactly() {
        let (mut t, views) = playing();
        let last = |views: &Views| match views.last().last() {
            Some(WidgetCommand::Volume { permille }) => *permille,
            other => panic!("{other:?}"),
        };
        t.fade(SoundCloudFade::Gain(500), |id| views.open(id));
        assert_eq!(last(&views), 32);
        t.fade(SoundCloudFade::Gain(20), |id| views.open(id));
        assert_eq!(last(&views), 1, "fine enough for the quiet end");
        // The listener turns it up, mutes and unmutes while the song fades.
        let set = |t: &mut Transport, percent, muted| {
            t.command(PlayerCommand::SetVolume { percent, muted }, |id| {
                views.open(id)
            });
        };
        t.fade(SoundCloudFade::Gain(250), |id| views.open(id));
        set(&mut t, 80, false);
        assert_eq!(last(&views), 128);
        set(&mut t, 80, true);
        assert_eq!(last(&views), 0);
        t.fade(SoundCloudFade::Gain(1_000), |id| views.open(id));
        assert_eq!(last(&views), 0);
        for percent in 0..=100 {
            set(&mut t, percent, false);
            // The cube of the setting, as for a song from the PC, and never silent above zero.
            let cube = (u32::from(percent).pow(3) + 500) / 1_000;
            let expected = if percent == 0 { 0 } else { cube.max(1) };
            assert_eq!(u32::from(last(&views)), expected, "{percent}%");
        }
        // The next song is loaded silent, and so is a player that had to be started again.
        t.fade(SoundCloudFade::Gain(0), |id| views.open(id));
        t.command(window(2, true), |id| views.open(id));
        assert!(matches!(
            views.last()[..],
            [
                ..,
                WidgetCommand::Load { volume: 0, .. },
                WidgetCommand::Play
            ]
        ));
        assert_eq!(t.lost(1, |id| views.open(id)), None);
        t.event(2, WidgetEvent::BridgeReady {});
        assert!(matches!(
            views.last()[0],
            WidgetCommand::Load { volume: 0, .. }
        ));
        // Without a song there is nothing to send, only something to remember.
        t.command(PlayerCommand::ResetSession, |id| views.open(id));
        let sent = views.last().len();
        t.fade(SoundCloudFade::Gain(1_000), |id| views.open(id));
        assert_eq!(views.last().len(), sent);
    }

    #[test]
    fn a_tail_has_its_own_share_of_the_listeners_volume_and_reports_nothing() {
        let (mut t, views) = playing();
        let step = |t: &mut Transport, step| {
            assert_eq!(t.fade(step, |id| views.open(id)), None);
        };
        step(&mut t, SoundCloudFade::Tail);
        step(&mut t, SoundCloudFade::Gain(0));
        t.command(window(2, true), |id| views.open(id));
        let sent = views.last();
        let tail = sent.iter().position(|sent| *sent == WidgetCommand::Tail);
        let load = sent.iter().position(|sent| {
            matches!(
                sent,
                WidgetCommand::Load {
                    load_id: 2,
                    volume: 0,
                    ..
                }
            )
        });
        assert!(tail.is_some() && tail < load, "{sent:?}");
        assert_eq!(t.event(1, progress(1, 190_000)), None);
        step(&mut t, SoundCloudFade::TailGain(500));
        assert_eq!(
            views.last().last(),
            Some(&WidgetCommand::TailVolume { permille: 32 })
        );
        // The listener turns it up: both players follow.
        t.command(
            PlayerCommand::SetVolume {
                percent: 80,
                muted: false,
            },
            |id| views.open(id),
        );
        assert!(
            views
                .last()
                .contains(&WidgetCommand::TailVolume { permille: 256 })
        );
        step(&mut t, SoundCloudFade::TailEnd);
        step(&mut t, SoundCloudFade::TailEnd);
        step(&mut t, SoundCloudFade::TailGain(100));
        let sent = views.last();
        let ends = sent.iter().filter(|sent| **sent == WidgetCommand::TailEnd);
        assert_eq!(ends.count(), 1);
        assert_eq!(sent.last(), Some(&WidgetCommand::TailEnd));
    }

    /// Control Center on a Mac has the song of the page for that long, and Banana's own before and after it.
    #[test]
    fn a_song_counts_as_heard_from_its_first_sound_until_it_leaves_the_page() {
        let (mut t, views) = (Transport::new(40, false), Views::default());
        let load = |t: &mut Transport, entry, playing| {
            t.command(window(entry, playing), |id| views.open(id));
        };
        let says = |t: &mut Transport, event| t.event(views.count(), event);
        load(&mut t, 1, true);
        for event in [
            WidgetEvent::BridgeReady {},
            WidgetEvent::Ready { load_id: 1 },
            WidgetEvent::Play { load_id: 1 },
        ] {
            assert!(!t.has_heard_song(), "{event:?}");
            says(&mut t, event);
        }
        assert!(!t.has_heard_song(), "it plays, still without a sound");
        says(&mut t, progress(1, 300));
        assert!(t.has_heard_song());
        t.command(PlayerCommand::Pause, |id| views.open(id));
        says(&mut t, WidgetEvent::Pause { load_id: 1 });
        assert!(t.has_heard_song(), "it is still in the page");
        t.command(PlayerCommand::Play, |id| views.open(id));
        says(&mut t, WidgetEvent::Finish { load_id: 1 });
        assert!(t.has_heard_song());

        // The next one is silent at first, and the last words of this one do not count for it.
        load(&mut t, 2, true);
        says(&mut t, progress(1, 188_000));
        assert!(!t.has_heard_song());
        says(&mut t, progress(2, 300));
        assert!(t.has_heard_song());
        // In a blend this one is heard until the next one is, and longer.
        t.fade(SoundCloudFade::Tail, |id| views.open(id));
        load(&mut t, 3, true);
        assert!(t.has_heard_song());
        t.fade(SoundCloudFade::TailEnd, |id| views.open(id));
        assert!(!t.has_heard_song(), "the next one is late");
        says(&mut t, progress(3, 300));

        // A new player starts in silence, also in the middle of a song.
        t.lost(1, |id| views.open(id));
        assert!(!t.has_heard_song());
        says(&mut t, WidgetEvent::BridgeReady {});
        assert!(!t.has_heard_song());
        says(&mut t, progress(3, 600));
        assert!(t.has_heard_song());
        t.command(PlayerCommand::ResetSession, |id| views.open(id));
        assert!(!t.has_heard_song());

        // The bar of a paused song moves without a sound.
        load(&mut t, 4, false);
        says(&mut t, progress(4, 90_000));
        assert!(!t.has_heard_song());
        t.command(PlayerCommand::Play, |id| views.open(id));
        // Nor does a seek make one, also when the song should play.
        says(
            &mut t,
            WidgetEvent::Seeked {
                load_id: 4,
                position_ms: 90_020,
            },
        );
        assert!(!t.has_heard_song());
        says(&mut t, progress(4, 90_300));
        assert!(t.has_heard_song());
        let error = WidgetEvent::Error {
            load_id: 4,
            reason: WidgetError::WidgetError,
        };
        assert_eq!(says(&mut t, error), failed(4));
        assert!(!t.has_heard_song());
    }

    #[test]
    fn a_player_for_a_song_behind_one_from_the_pc_is_loaded_in_a_view_opened_for_it() {
        let views = Views::default();
        let mut t = Transport::new(40, false);
        let open = |id| views.open(id);
        t.fade(SoundCloudFade::Prepare(None), open);
        assert_eq!(views.count(), 0, "nothing to drop");
        t.fade(SoundCloudFade::Prepare(Some(link())), open);
        assert!(views.last().is_empty());
        t.event(1, WidgetEvent::BridgeReady {});
        let prepared = |permalink| WidgetCommand::Prepare { permalink };
        assert_eq!(views.last(), [prepared(Some(link()))]);
        t.fade(SoundCloudFade::Prepare(None), open);
        assert_eq!(views.last().last(), Some(&prepared(None)));
    }

    #[test]
    fn a_song_that_is_only_a_preview_says_so() {
        let (mut t, _) = playing();
        let body = r#"{"type":"error","loadId":1,"reason":"preview"}"#;
        let event = WidgetEvent::decode(super::super::PLAYER_URL, body).unwrap();
        let Some(PlayerReport::Failed { reason, .. }) = t.event(1, event) else {
            panic!("a failure");
        };
        assert_eq!(reason, UnavailableReason::SoundCloudPreview);
    }

    #[test]
    fn retry_loads_a_failed_song_again_but_a_late_window_does_not() {
        let (mut t, views) = playing();
        t.event(
            1,
            WidgetEvent::Error {
                load_id: 1,
                reason: super::super::WidgetError::WidgetError,
            },
        );
        t.command(window(1, true), |id| views.open(id));
        assert_eq!(views.last().last(), Some(&WidgetCommand::Clear));
        t.command(window(1, false), |id| views.open(id));
        t.command(PlayerCommand::Play, |id| views.open(id));
        assert!(matches!(
            views.last()[..],
            [
                ..,
                WidgetCommand::Load { load_id: 2, .. },
                WidgetCommand::Play
            ]
        ));
    }
}
