//! When the player may rest: nobody has a use for it, so it is closed and its memory is free until somebody does.
//!
//! It never rests with an Apple song current, paused too, or among the next two, nor while a sign-in or a sign-out is under way.
//! It rests after ten minutes without listener activity or helper work. It wakes on activity.
//!
//! The account, its lists and the state in Settings stay as they are meanwhile.

use super::*;

const IDLE: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub(super) struct Rest {
    /// What the supervisor was told last.
    told: Option<Duration>,
    pub(super) awaiting_auth: bool,
}

impl<P: HelperPort> Worker<P> {
    pub(super) fn listener_active(&mut self) {
        if self.engine.signed_in() != Some(false) && self.rest.told.take().is_some() {
            self.port.rest_after(None);
        }
    }

    pub(super) fn drive_rest(&mut self) {
        let after = if self.engine.in_use(self.now()) {
            None
        } else {
            self.engine.signed_in().map(|_| IDLE)
        };
        if after != self.rest.told {
            self.rest.told = after;
            self.port.rest_after(after);
        }
    }
}
