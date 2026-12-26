//! When the player may rest: nobody has a use for it, so it is closed and its memory is free until somebody does.
//!
//! It never rests with an Apple song current, paused too, or among the next two, nor while a sign-in or a sign-out is under way.
//! Apart from that it rests after a while in which nothing was asked of it, and only
//!
//! * when nobody is signed in, or
//! * when Banana's window has been minimized or in the tray all that time. It starts again as soon as the window is back.
//!
//! The account, its lists and the state in Settings stay as they are meanwhile.

use super::*;

/// Nobody is signed in: the player is only there for the next Sign in. Without one Banana would not even have started it.
const SIGNED_OUT: Duration = Duration::from_secs(30);
/// Nobody has seen Banana for this long. A shorter time would close it for a quick look at another program.
const UNSEEN: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub(super) struct Rest {
    unseen: bool,
    /// What the supervisor was told last.
    told: Option<Duration>,
}

impl<P: HelperPort> Worker<P> {
    pub(super) fn page_seen(&mut self, seen: bool) {
        self.rest.unseen = !seen;
    }

    pub(super) fn drive_rest(&mut self) {
        let after = if self.engine.in_use(self.now()) {
            None
        } else if self.engine.signed_in() == Some(false) {
            Some(SIGNED_OUT)
        } else {
            (self.rest.unseen && self.signed_in).then_some(UNSEEN)
        };
        if after != self.rest.told {
            self.rest.told = after;
            self.port.rest_after(after);
        }
    }
}
