//! Tests for the Apple engine: a fake helper port that records commands, and synthetic supervisor notices.

use super::*;
use banana_apple::protocol::{
    AuthReason, AuthStatus, HelperError, PlayerState, Received, Time, TrackInfo,
};
use banana_core::ids::CatalogId;
use banana_core::player::WindowSlot;
use banana_core::track::{PlainText, TrackMeta};

mod ahead;
mod commands;
mod failures;
mod items;
mod lookups;
mod sign_in;
mod sign_out;
mod starts;

/// Records what the engine asks of the helper, in order: commands by short name and restore targets.
#[derive(Default)]
struct FakeHelper {
    log: Vec<String>,
    retries: u32,
    /// The id of the last command sent.
    last_id: u32,
}

impl HelperPort for FakeHelper {
    fn send(&mut self, command: &HelperCommand) -> Result<u32, CommandError> {
        self.log.push(match command {
            HelperCommand::SetQueue { ids, .. } => format!("setQueue {}", ids.join(",")),
            HelperCommand::Seek { seconds } => format!("seek {seconds}"),
            HelperCommand::Play => "play".into(),
            HelperCommand::Pause => "pause".into(),
            HelperCommand::Volume { level } => format!("volume {level}"),
            HelperCommand::Equalizer { bands } => format!("equalizer {bands:?}"),
            HelperCommand::PrepareNext { id } => format!("prepareNext {id:?}"),
            HelperCommand::Next | HelperCommand::Previous => "never".into(),
            _ => "other".into(),
        });
        self.last_id += 1;
        Ok(self.last_id)
    }
    fn set_restore_target(&mut self, target: Option<RestoreTarget>) -> Result<(), CommandError> {
        self.log.push(match target {
            Some(t) => format!(
                "target {} {} {}",
                t.id,
                t.position_s,
                if t.playing { "playing" } else { "stopped" }
            ),
            None => "target none".into(),
        });
        Ok(())
    }
    fn retry(&mut self) {
        self.retries += 1;
    }
    fn rest_after(&mut self, _: Option<Duration>) {}
}

impl FakeHelper {
    fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn slot(entry: u64, id: &str) -> WindowSlot {
    WindowSlot {
        entry: EntryId::from_raw(entry),
        track: TrackMeta {
            identity: TrackIdentity::Catalog(CatalogId::new(id).unwrap()),
            library_id: None,
            title: PlainText::sanitize("t"),
            artist: PlainText::sanitize("a"),
            album: None,
            duration_ms: Some(180_000),
        },
    }
}

fn window(
    rev: u64,
    current: Option<WindowSlot>,
    next: [Option<WindowSlot>; 2],
    playing: bool,
    position_ms: u32,
) -> PlayerCommand {
    PlayerCommand::LoadWindow(PlayerWindow {
        rev: WindowRev(rev),
        current,
        next,
        playing,
        position_ms,
    })
}

fn event(event: Event) -> Notice {
    Notice::Event(Received {
        event,
        reply_to: None,
    })
}

/// The level the player is told for a setting, with this much of it in thousandths.
fn level_at(percent: u8, gain: u16) -> f64 {
    let level = f64::from(banana_core::sound::listener_level(percent, false));
    level * (f64::from(gain) / 1_000.0)
}

fn volume_at(percent: u8, gain: u16) -> String {
    format!("volume {}", level_at(percent, gain))
}

fn state(playback: Playback) -> Notice {
    state_volume(playback, 1.0)
}

fn state_volume(playback: Playback, volume: f64) -> Notice {
    event(Event::State(PlayerState {
        playback,
        volume,
        index: 0,
    }))
}

fn now_playing(id: &str) -> Notice {
    event(Event::NowPlaying(NowPlaying::Item(TrackInfo {
        id: id.into(),
        title: PlainText::sanitize("t"),
        artist: PlainText::sanitize("a"),
        album: PlainText::sanitize("b"),
        duration_ms: 180_000,
        artwork: None,
    })))
}

fn time(seconds: f64) -> Notice {
    event(Event::Time(Time {
        seconds,
        duration_seconds: Some(180.0),
    }))
}

fn failed(message: &str) -> Notice {
    event(Event::Error(HelperError {
        code: ErrorCode::PlaybackFailed,
        message: message.into(),
    }))
}

fn reports(out: &[EngineOut]) -> Vec<PlayerReport> {
    out.iter()
        .filter_map(|out| match out {
            EngineOut::Event(AppleEvent::Report(report)) => Some(report.clone()),
            _ => None,
        })
        .collect()
}

fn entry(n: u64) -> EntryId {
    EntryId::from_raw(n)
}

/// An engine playing item 1 ("a1"), confirmed by the helper and reported playing at `t`.
fn playing(t: u64) -> (AppleEngine, FakeHelper) {
    let mut engine = AppleEngine::default();
    let mut helper = FakeHelper::default();
    engine.player(
        ms(t),
        window(1, Some(slot(1, "a1")), [None, None], true, 0),
        &mut helper,
    );
    engine.notice(ms(t), now_playing("a1"), &mut helper);
    engine.notice(ms(t), state(Playback::Playing), &mut helper);
    helper.take();
    (engine, helper)
}

fn dropped(id: u32, reason: DropReason) -> Notice {
    Notice::Dropped { id, reason }
}

fn failed_commands(out: &[EngineOut]) -> Vec<bool> {
    out.iter()
        .filter_map(|out| match out {
            EngineOut::Event(AppleEvent::CommandFailed { busy }) => Some(*busy),
            _ => None,
        })
        .collect()
}
