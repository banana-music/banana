//! Lyrics for the song playing. The router does no I/O: it queues a local song for the shell to read and passes the
//! answer to the page only while that queue entry is still the current one.

use super::{HostMode, Router};
use banana_core::ids::{EntryId, LocalId, TrackIdentity};
use banana_core::lyrics::{Lyrics, LyricsText};
use banana_core::session::QueueSnapshot;
use banana_ipc::{MAX_FRAME_BYTES, Outbound};
use serde::Serialize;

/// Room the message around the lines takes, generously.
const ENVELOPE_BYTES: usize = 256;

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
            let lyrics = lyrics.map(fit);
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

/// A very long file is cut after the last line that still fits in one message to the page.
fn fit(mut lyrics: Lyrics) -> Lyrics {
    match &mut lyrics.text {
        LyricsText::Synced(lines) => cut(lines),
        LyricsText::Plain(lines) => cut(lines),
    }
    lyrics
}

fn cut<T: Serialize>(lines: &mut Vec<T>) {
    let mut left = MAX_FRAME_BYTES - ENVELOPE_BYTES;
    let fitting = lines
        .iter()
        .take_while(|line| {
            // The comma after the line counts too.
            let size = serde_json::to_vec(line).map_or(usize::MAX, |json| json.len() + 1);
            left.checked_sub(size).map(|rest| left = rest).is_some()
        })
        .count();
    lines.truncate(fitting);
}
