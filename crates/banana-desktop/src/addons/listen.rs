//! Telling an add-on with `listen` what plays. Only a signed official release that Banana installed hears anything, and
//! only while its account is signed in. A send goes to the add-on's writer thread, so playback never waits for it.

use super::*;
use banana_host::{ListenEvent, ListenSong};
use std::time::{SystemTime, UNIX_EPOCH};

fn started_at(ago_ms: u64) -> u64 {
    SystemTime::now()
        .checked_sub(Duration::from_millis(ago_ms))
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_secs())
}

impl Addons {
    /// Test builds let a hand-copied folder under an official id listen, so that an add-on can be tried before it has a
    /// signed release.
    #[must_use]
    pub fn trusting_test_copies(mut self, trust: bool) -> Self {
        self.trust_test_copies = trust;
        self
    }

    /// One thing that happened to the song playing.
    pub fn listen(&mut self, event: &ListenEvent) {
        let trust_copies = self.trust_test_copies;
        for (id, slot) in &mut self.slots {
            let Some(running) = slot.running.as_mut() else {
                continue;
            };
            let trusted = running.verified || (trust_copies && official(id).is_some());
            let signed_in = (running.account.as_ref())
                .is_some_and(|account| account.view.state == AccountState::SignedIn);
            if !trusted || !signed_in || !running.capabilities.contains(&Capability::Listen) {
                running.hearing = None;
                continue;
            }
            let message = match event {
                ListenEvent::Start {
                    id,
                    song,
                    position_ms,
                    ago_ms,
                    now_playing,
                } => {
                    running.hearing = Some(*id);
                    start(*id, song, *position_ms, started_at(*ago_ms), *now_playing)
                }
                // Only a play whose start this add-on heard: one that signed in halfway waits for the next song.
                &ListenEvent::Pause { id, position_ms } if running.hearing == Some(id) => {
                    HostMessage::ListenPause { id, position_ms }
                }
                &ListenEvent::Resume { id, position_ms } if running.hearing == Some(id) => {
                    HostMessage::ListenResume { id, position_ms }
                }
                &ListenEvent::Seek {
                    id,
                    from_ms,
                    position_ms,
                } if running.hearing == Some(id) => HostMessage::ListenSeek {
                    id,
                    from_ms,
                    position_ms,
                },
                &ListenEvent::End { id, position_ms } if running.hearing == Some(id) => {
                    running.hearing = None;
                    HostMessage::ListenEnd { id, position_ms }
                }
                _ => continue,
            };
            // A closed pipe shows up as the add-on ending.
            let _ = running.writer.send(message);
        }
    }
}

fn start(
    id: u32,
    song: &ListenSong,
    position_ms: u32,
    started_at: u64,
    now_playing: bool,
) -> HostMessage {
    HostMessage::ListenStart {
        id,
        title: song.title.clone(),
        artist: song.artist.clone(),
        album: song.album.clone(),
        duration_ms: song.duration_ms,
        position_ms,
        started_at,
        now_playing,
    }
}
