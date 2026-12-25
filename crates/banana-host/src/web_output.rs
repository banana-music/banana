//! The output device for the players that are web pages, Apple Music and SoundCloud, and for the Spotify add-on, which
//! also can't take Windows' device id. The router decides what they should use and remembers what the web players could
//! not.

use banana_ipc::settings::WebPlayer;
use banana_playback::{OutputMode, WebOutput};

use super::{AppleRequest, Outbound, Router};

#[derive(Debug, Default)]
pub(super) struct WebOutputs {
    target: WebOutput,
    /// The chosen device is gone or does not take a shared stream, so the players stay on the default.
    unusable: bool,
    /// The players that could not use the device they were given.
    refused: Vec<WebPlayer>,
    /// The target the SoundCloud player has not been given yet.
    for_soundcloud: Option<WebOutput>,
    /// The target the add-on supervisor has not been given yet.
    for_addons: Option<WebOutput>,
}

impl Router {
    /// Looks at the chosen device again and hands the web players what changed. Called when the choice or the device
    /// list may have changed, and as a song starts.
    pub(super) fn refresh_web_output(&mut self) {
        let device = self.prefs.output_device.as_ref().and_then(|id| {
            let engine = self.local_engine.as_mut()?;
            let output = engine.native_output()?;
            // Banana's own exclusive stream holds the device, so asking it would say no. It lets go of it when local
            // files stop.
            if output
                .path
                .is_some_and(|path| path.mode == OutputMode::Exclusive && !output.switch_failed)
            {
                return banana_playback::web_device(&output.devices, id);
            }
            engine.web_output_device(id)
        });
        self.web.unusable = self.prefs.output_device.is_some() && device.is_none();
        // A player that refused gets another try, also with the same device.
        if device == self.web.target.device && self.web.refused.is_empty() {
            return;
        }
        // For the same device the note stays until the player says it can use it now, which also updates the page.
        if device != self.web.target.device {
            self.web.refused.clear();
        }
        self.web.target = WebOutput {
            seq: self.web.target.seq.wrapping_add(1),
            device,
        };
        self.web.for_soundcloud = Some(self.web.target.clone());
        self.web.for_addons = Some(self.web.target.clone());
        self.send_apple_output();
    }

    /// Gives the Apple player the current target. Nothing is sent before a device was ever chosen.
    pub(super) fn send_apple_output(&mut self) {
        if self.apple.enabled && self.web.target.seq != 0 {
            self.apple
                .requests
                .push(AppleRequest::Output(self.web.target.clone()));
        }
    }

    /// The target the SoundCloud player has not been given yet. The shell hands it over before that player's commands.
    pub fn take_soundcloud_output(&mut self) -> Option<WebOutput> {
        self.web.for_soundcloud.take()
    }

    /// The target the add-on supervisor has not been given yet. The shell hands it over before the add-on commands, so
    /// a song that starts with a new device gets it first.
    pub fn take_addon_output(&mut self) -> Option<WebOutput> {
        self.web.for_addons.take()
    }

    /// A player's answer to the target numbered `seq`: whether it plays on that device.
    pub fn report_web_output(&mut self, player: WebPlayer, seq: u32, ok: bool) -> Vec<Outbound> {
        if seq != self.web.target.seq {
            return Vec::new();
        }
        let known = self.web.refused.contains(&player);
        if ok == !known {
            return Vec::new();
        }
        if ok {
            self.web.refused.retain(|other| *other != player);
        } else {
            self.web.refused.push(player);
        }
        vec![Outbound::Settings(self.settings_snapshot())]
    }

    /// The web players that play on the Windows default although another device is chosen.
    pub(super) fn web_fallback(&self) -> Vec<WebPlayer> {
        if self.web.unusable {
            return vec![WebPlayer::AppleMusic, WebPlayer::SoundCloud];
        }
        let mut refused = self.web.refused.clone();
        refused.sort();
        refused
    }
}

#[cfg(test)]
mod tests;
