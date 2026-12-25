use std::sync::{Arc, Mutex};

use banana_ipc::settings::WebPlayer;
use banana_playback::{
    EngineError, EngineKind, NativeOutput, OutputDevice, PlaybackEngine, WebDevice,
};
use banana_store::Preferences;

use crate::{HostMode, Outbound, Router};

/// An engine with two devices of the same name. `refusing` is the id it cannot open.
#[derive(Debug, Default)]
struct Devices {
    refusing: Arc<Mutex<Option<String>>>,
}

fn devices() -> Vec<OutputDevice> {
    ["a", "b", "c"]
        .into_iter()
        .map(|id| OutputDevice {
            id: id.into(),
            name: if id == "a" { "Speakers" } else { "Monitor" }.into(),
            system_default: id == "a",
        })
        .collect()
}

impl PlaybackEngine for Devices {
    fn native_output(&self) -> Option<NativeOutput> {
        Some(NativeOutput {
            devices: devices(),
            ..NativeOutput::default()
        })
    }
    fn web_output_device(&mut self, id: &str) -> Option<WebDevice> {
        if self.refusing.lock().unwrap().as_deref() == Some(id) {
            return None;
        }
        banana_playback::web_device(&devices(), id)
    }
    fn kind(&self) -> EngineKind {
        EngineKind::Native
    }
    fn apply(&mut self, _: &banana_core::player::PlayerCommand) -> Result<(), EngineError> {
        Ok(())
    }
    fn drain_reports(&mut self) -> Vec<banana_core::player::PlayerReport> {
        Vec::new()
    }
}

fn router(device: Option<&str>, refusing: Option<&str>) -> Router {
    let engine = Devices::default();
    *engine.refusing.lock().unwrap() = refusing.map(Into::into);
    let mut router = Router::new(HostMode::Local);
    router.local_engine = Some(Box::new(engine));
    router.set_preferences(Preferences {
        output_device: device.map(Into::into),
        ..Preferences::default()
    });
    router
}

#[test]
fn the_system_default_gives_the_web_players_nothing_to_do() {
    let mut router = router(None, None);
    assert_eq!(router.take_soundcloud_output(), None);
    assert_eq!(router.take_addon_output(), None);
    assert_eq!(router.web_fallback(), []);
}

#[test]
fn the_add_ons_get_each_new_target_once_like_soundcloud() {
    let mut router = router(Some("c"), None);
    let first = router.take_addon_output().expect("a target at start");
    assert_eq!(router.take_soundcloud_output().as_ref(), Some(&first));
    assert_eq!(router.take_addon_output(), None, "handed over once");
    // A device that is gone leaves them on the default under a new number.
    router.set_preferences(Preferences {
        output_device: Some("gone".into()),
        ..Preferences::default()
    });
    let next = router.take_addon_output().expect("the change");
    assert_eq!(next.device, None);
    assert_ne!(next.seq, first.seq);
}

#[test]
fn a_saved_device_is_named_at_start_with_its_place_among_namesakes() {
    let mut router = router(Some("c"), None);
    let target = router.take_soundcloud_output().expect("a target");
    assert_eq!(
        target.device,
        Some(WebDevice {
            name: "Monitor".into(),
            nth: 1,
            of: 2
        })
    );
    assert_eq!(router.web_fallback(), []);
}

#[test]
fn a_device_that_is_gone_or_held_leaves_the_players_on_the_default() {
    for (device, refusing) in [("gone", None), ("b", Some("b"))] {
        let router = router(Some(device), refusing);
        assert_eq!(
            router.web_fallback(),
            [WebPlayer::AppleMusic, WebPlayer::SoundCloud]
        );
    }
}

#[test]
fn a_players_refusal_shows_until_the_device_changes_and_old_answers_are_ignored() {
    let mut router = router(Some("b"), None);
    let seq = router.take_soundcloud_output().expect("a target").seq;
    assert!(
        router
            .report_web_output(WebPlayer::SoundCloud, seq.wrapping_sub(1), false)
            .is_empty()
    );
    let out = router.report_web_output(WebPlayer::SoundCloud, seq, false);
    assert!(matches!(out.as_slice(), [Outbound::Settings(_)]));
    assert_eq!(router.web_fallback(), [WebPlayer::SoundCloud]);
    // Looking again gives the player another try under a new number. The note stays until it has answered.
    router.refresh_web_output();
    assert_eq!(router.web_fallback(), [WebPlayer::SoundCloud]);
    let again = router.take_soundcloud_output().expect("again").seq;
    assert_ne!(again, seq);
    // It works now, and the page is told.
    let out = router.report_web_output(WebPlayer::SoundCloud, again, true);
    assert!(matches!(out.as_slice(), [Outbound::Settings(_)]));
    assert_eq!(router.web_fallback(), []);
}
