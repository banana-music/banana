//! banana-account: the parts of a Banana account in the app that need no network, no Windows call and no clock of their
//! own. When a play counts, what a song may tell the website, the plays and like changes waiting to be sent, how likes
//! from both sides come together, and the one kind of "Listen on Banana" link the app accepts.
//!
//! Nothing here sends anything. A later change wires it into `banana-desktop`, behind a build switch that is off in
//! public builds, for a signed-in listener with sync on.

mod likes;
mod link;
mod outbox;
mod play;
mod song;

#[cfg(test)]
mod tests;

pub use likes::{LikeBook, LikeChange, LikeMark, MAX_MARKS};
pub use link::{LINK_SCHEME, SongLink, parse_link};
pub use outbox::{BATCH, MAX_LIKES_WAITING, MAX_PLAYS_WAITING, Outbox};
pub use play::{
    ENOUGH_HEARD_MS, MIN_HEARD_MS, NO_LENGTH_HEARD_MS, Play, PlayRecord, SHORT_SONG_MS, counts,
};
pub use song::{MAX_TEXT_CHARS, Song, Source, fold};
