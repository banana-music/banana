//! Lyrics for the song playing. The router does no I/O: it queues a local song for the shell to read and passes the
//! answer to the page only while that queue entry is still the current one.

use super::{HostMode, Router};
use banana_core::ids::{EntryId, LocalId, TrackIdentity};
use banana_core::lyrics::Lyrics;
use banana_core::session::QueueSnapshot;
use banana_ipc::Outbound;

/// Lyrics the shell has to read for a queue entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricsRequest {
    pub entry: EntryId,
    pub song: LocalId,
}

impl Router {
    /// The page asked for the lyrics of `entry`. A request for an entry that is no longer current is dropped: the page
    /// asks again for the new one. Only local songs have lyrics so far.
    pub(super) fn request_lyrics(&mut self, entry: EntryId) -> Vec<Outbound> {
        match self.current_song() {
            Some((current, TrackIdentity::Local(song)))
                if current == entry && self.mode == HostMode::Local =>
            {
                self.lyrics_request = Some(LyricsRequest { entry, song });
                Vec::new()
            }
            Some((current, _)) if current == entry => vec![Outbound::Lyrics {
                entry,
                lyrics: None,
            }],
            _ => Vec::new(),
        }
    }

    /// The newest local song whose lyrics the page asked for, once.
    pub fn take_lyrics_request(&mut self) -> Option<LyricsRequest> {
        self.lyrics_request.take()
    }

    /// The shell read the lyrics of `entry`, or found none.
    pub fn finish_lyrics(&mut self, entry: EntryId, lyrics: Option<Lyrics>) -> Vec<Outbound> {
        if self
            .current_song()
            .is_some_and(|(current, _)| current == entry)
        {
            vec![Outbound::Lyrics { entry, lyrics }]
        } else {
            Vec::new()
        }
    }

    fn current_song(&self) -> Option<(EntryId, TrackIdentity)> {
        match self.session.snapshot() {
            QueueSnapshot::Open {
                current: Some(view),
                ..
            } => Some((view.entry.id, view.entry.track.identity)),
            _ => None,
        }
    }
}
