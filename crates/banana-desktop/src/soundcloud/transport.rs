use super::{WidgetCommand, WidgetEvent, windows::WidgetView};
use banana_core::{
    ids::{EntryId, TrackIdentity},
    player::{PlayerCommand, PlayerReport, UnavailableReason, WindowRev},
    soundcloud::Permalink,
    track::PlainText,
};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use tao::event_loop::EventLoopWindowTarget;

const BRIDGE_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug)]
struct Load {
    id: u32,
    entry: EntryId,
    rev: WindowRev,
    permalink: Permalink,
    position_ms: u32,
    playing: bool,
    sent: bool,
}

#[derive(Debug, Default)]
pub struct WidgetTransport {
    view: Option<WidgetView>,
    bridge_ready: bool,
    bridge_deadline: Option<Instant>,
    last_id: u32,
    current: Option<Load>,
    failed_entry: Option<EntryId>,
    volume: u8,
}

impl WidgetTransport {
    pub fn new(volume: u8, muted: bool) -> Self {
        Self {
            volume: if muted { 0 } else { volume.min(100) },
            ..Self::default()
        }
    }

    pub fn command<T>(
        &mut self,
        command: PlayerCommand,
        target: &EventLoopWindowTarget<T>,
        app_data: &Path,
        deliver: impl Fn(WidgetEvent) + 'static,
    ) -> Option<PlayerReport> {
        let widget_command = match command {
            PlayerCommand::LoadWindow(window) => {
                let slot = window.current?;
                if self.failed_entry == Some(slot.entry) {
                    return None;
                }
                let TrackIdentity::SoundCloud(permalink) = slot.track.identity else {
                    return None;
                };
                if let Some(load) = self
                    .current
                    .as_mut()
                    .filter(|load| load.entry == slot.entry)
                {
                    load.rev = window.rev;
                    return None;
                }
                if let Some(id) = self.last_id.checked_add(1) {
                    self.last_id = id;
                } else {
                    self.drop_view();
                    self.last_id = 1;
                }
                self.current = Some(Load {
                    id: self.last_id,
                    entry: slot.entry,
                    rev: window.rev,
                    permalink,
                    position_ms: window.position_ms,
                    playing: window.playing,
                    sent: false,
                });
                if self.view.is_none() {
                    let Ok(view) = WidgetView::new(target, app_data, deliver) else {
                        return self.fail();
                    };
                    self.view = Some(view);
                    self.bridge_deadline = Some(Instant::now() + BRIDGE_TIMEOUT);
                    return None;
                }
                return self.send_load();
            }
            PlayerCommand::ResetSession => {
                self.current = None;
                self.failed_entry = None;
                if self.bridge_ready && !self.send(&WidgetCommand::Clear) {
                    self.drop_view();
                }
                return None;
            }
            PlayerCommand::SetVolume { percent, muted } => {
                self.volume = if muted { 0 } else { percent.min(100) };
                WidgetCommand::Volume {
                    percent: self.volume,
                }
            }
            PlayerCommand::Play => {
                self.current.as_mut()?.playing = true;
                WidgetCommand::Play
            }
            PlayerCommand::Pause => {
                self.current.as_mut()?.playing = false;
                WidgetCommand::Pause
            }
            PlayerCommand::Seek { position_ms } => {
                self.current.as_mut()?.position_ms = position_ms.min(super::MAX_TIME_MS);
                WidgetCommand::Seek {
                    position_ms: position_ms.min(super::MAX_TIME_MS),
                }
            }
        };
        if self.current.as_ref().is_some_and(|load| load.sent) && !self.send(&widget_command) {
            return self.fail();
        }
        None
    }

    pub fn event(&mut self, event: WidgetEvent) -> Option<PlayerReport> {
        if event == (WidgetEvent::BridgeReady {}) {
            self.bridge_ready = true;
            self.bridge_deadline = None;
            return self.send_load();
        }
        let load = self.current.as_mut()?;
        if event.load_id() != Some(load.id) {
            return None;
        }
        let entry = load.entry;
        Some(match event {
            WidgetEvent::BridgeReady {} => return None,
            WidgetEvent::Ready { .. } => PlayerReport::Accepted {
                rev: load.rev,
                entry,
            },
            WidgetEvent::Duration { duration_ms, .. } => {
                PlayerReport::Duration { entry, duration_ms }
            }
            WidgetEvent::Progress { position_ms, .. } => {
                load.position_ms = position_ms;
                PlayerReport::Position { entry, position_ms }
            }
            WidgetEvent::Play { .. } if load.playing => PlayerReport::Started { entry },
            WidgetEvent::Pause { .. } if !load.playing => PlayerReport::Paused {
                entry,
                position_ms: load.position_ms,
            },
            WidgetEvent::Finish { .. } => PlayerReport::Ended { entry },
            WidgetEvent::Sound {
                title,
                uploader,
                permalink,
                ..
            } => PlayerReport::Sound {
                entry,
                title: PlainText::sanitize(&title),
                uploader: PlainText::sanitize(&uploader),
                permalink,
            },
            WidgetEvent::Error { .. } => {
                self.current = None;
                self.failed_entry = Some(entry);
                if !self.send(&WidgetCommand::Clear) {
                    self.drop_view();
                }
                PlayerReport::Failed {
                    entry,
                    reason: UnavailableReason::SoundCloudUnavailable,
                }
            }
            _ => return None,
        })
    }

    pub fn tick(&mut self, now: Instant) -> Option<PlayerReport> {
        if self.bridge_deadline.is_some_and(|deadline| now >= deadline) {
            self.fail()
        } else {
            None
        }
    }

    fn send_load(&mut self) -> Option<PlayerReport> {
        let load = self.current.as_ref()?;
        if !self.bridge_ready || load.sent {
            return None;
        }
        let loaded = self.send(&WidgetCommand::Load {
            load_id: load.id,
            permalink: load.permalink.clone(),
            volume: self.volume,
        }) && (load.position_ms == 0
            || self.send(&WidgetCommand::Seek {
                position_ms: load.position_ms,
            }))
            && (!load.playing || self.send(&WidgetCommand::Play));
        if !loaded {
            return self.fail();
        }
        self.current.as_mut()?.sent = true;
        None
    }

    fn send(&self, command: &WidgetCommand) -> bool {
        self.view
            .as_ref()
            .is_some_and(|view| view.send(command).is_ok())
    }

    fn drop_view(&mut self) {
        self.view = None;
        self.bridge_deadline = None;
        self.bridge_ready = false;
    }

    fn fail(&mut self) -> Option<PlayerReport> {
        self.drop_view();
        let entry = self.current.take()?.entry;
        self.failed_entry = Some(entry);
        Some(PlayerReport::Failed {
            entry,
            reason: UnavailableReason::SoundCloudUnavailable,
        })
    }
}
