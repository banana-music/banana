//! The notice about a newer Banana. The desktop shell does the asking; the router decides when, keeps the answer of this
//! run and remembers the version the listener dismissed.

use crate::Router;
use banana_ipc::{Outbound, UpdateState};

/// What one question about the newest release found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateOutcome {
    /// A later version is released. The shell has checked that this is a version number.
    Newer(String),
    Current,
    NoRelease,
    /// Offline, rate limited or an answer that does not read.
    Failed,
}

#[derive(Debug, Default)]
pub(crate) struct Updates {
    /// The shell can ask. Without it the switch stays locked and nothing is ever queued.
    enabled: bool,
    /// The check at launch has been queued. It happens once in a run.
    launched: bool,
    /// The shell has not taken the queued question yet.
    queued: bool,
    /// The question out now was nobody's click: a failure changes nothing.
    quiet: bool,
    state: UpdateState,
    version: Option<String>,
    /// The version whose release page the listener asked to open, until the shell takes it.
    open: Option<String>,
}

impl Router {
    /// The desktop can ask GitHub about new releases.
    pub fn enable_update_check(&mut self) {
        self.updates.enabled = true;
    }

    pub(crate) fn update_check_enabled(&self) -> bool {
        self.updates.enabled
    }

    /// True when the shell should ask now: once at launch while the switch is on (or when it is first turned on), when a
    /// quiet check was queued, and each time the listener presses Check now.
    pub fn take_update_check(&mut self) -> bool {
        let updates = &mut self.updates;
        if updates.enabled && !updates.launched && self.prefs.auto_update {
            updates.launched = true;
            updates.queued = true;
            updates.state = UpdateState::Checking;
        }
        std::mem::take(&mut updates.queued)
    }

    /// The daily question of a Banana that stays open, after the one at launch and only while the switch is on. It shows
    /// nothing until it has an answer, and no answer is no news.
    pub fn queue_quiet_update_check(&mut self) {
        let updates = &mut self.updates;
        if updates.enabled
            && updates.launched
            && self.prefs.auto_update
            && updates.state != UpdateState::Checking
        {
            updates.queued = true;
            updates.quiet = true;
        }
    }

    pub fn finish_update_check(&mut self, outcome: UpdateOutcome) -> Vec<Outbound> {
        if std::mem::take(&mut self.updates.quiet) && outcome == UpdateOutcome::Failed {
            return Vec::new();
        }
        let (state, version) = match outcome {
            UpdateOutcome::Newer(version) => (UpdateState::Available, Some(version)),
            UpdateOutcome::Current => (UpdateState::Current, None),
            UpdateOutcome::NoRelease => (UpdateState::NoRelease, None),
            UpdateOutcome::Failed => (UpdateState::Failed, None),
        };
        self.updates.state = state;
        self.updates.version = version;
        vec![self.update_status()]
    }

    /// The release page to open, by version.
    pub fn take_release_page(&mut self) -> Option<String> {
        self.updates.open.take()
    }

    /// What the page shows. Empty without a shell that can ask.
    pub(crate) fn update_status_if_enabled(&self) -> Option<Outbound> {
        self.updates.enabled.then(|| self.update_status())
    }

    fn update_status(&self) -> Outbound {
        let version = self.updates.version.clone();
        Outbound::UpdateStatus {
            state: self.updates.state,
            dismissed: version.is_some() && version == self.prefs.dismissed_update,
            version,
        }
    }

    pub(crate) fn check_for_update(&mut self) -> Vec<Outbound> {
        if !self.updates.enabled || self.updates.state == UpdateState::Checking {
            return self.update_status_if_enabled().into_iter().collect();
        }
        // A check by hand also stands for the one at launch.
        self.updates.launched = true;
        self.updates.queued = true;
        self.updates.quiet = false;
        self.updates.state = UpdateState::Checking;
        vec![self.update_status()]
    }

    /// "Not now": the notice for this version does not come back.
    pub(crate) fn dismiss_update(&mut self) -> Vec<Outbound> {
        if let Some(version) = self.updates.version.clone()
            && self.prefs.dismissed_update.as_ref() != Some(&version)
        {
            self.prefs.dismissed_update = Some(version);
            self.prefs_dirty = true;
        }
        self.update_status_if_enabled().into_iter().collect()
    }

    /// Opening the release page also puts the notice away.
    pub(crate) fn open_release_page(&mut self) -> Vec<Outbound> {
        self.updates.open = self.updates.version.clone();
        self.dismiss_update()
    }
}
