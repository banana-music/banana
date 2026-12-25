//! Listen together, first step: two Bananas on one network play the same song at the same moment.
//!
//! No audio ever goes across. The host sends which song plays (title, artist, album, length), whether it plays, and where
//! it is; the guest plays its own copy and keeps it in step. The design is in `LISTEN-TOGETHER-DESIGN.md` next to the
//! orchestration notes; the short version:
//!
//! - [`code`]: the one-time code the host shows and the guest types.
//! - [`crypt`]: SPAKE2 on that code, then ChaCha20-Poly1305 in both directions. A wrong code fails the first sealed frame.
//! - [`wire`]: the few messages, each checked and bounded before use. Nothing from the other side is trusted.
//! - [`net`]: the host's discovery answer and listening port, open only while a session waits for its guest, and the link
//!   threads.
//! - [`relay`] and [`ws`]: the same session over the internet, through Banana's server only. The server passes the sealed
//!   frames on and can't open them.
//! - [`clock`]: the clock offset between the two PCs and the guest's decisions (load, play, pause, seek).
//! - [`matching`]: finding the host's song among the guest's own songs by its tags.
//!
//! Nothing here touches the router or the page; `banana-desktop` wires it in behind the `listen-together` feature.

pub mod clock;
pub mod code;
pub mod crypt;
pub mod invite;
pub mod matching;
pub mod net;
pub mod relay;
pub mod wire;
pub mod ws;
