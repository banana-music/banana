use super::{WidgetAccess, WidgetCommand, WidgetEvent, WidgetMember, windows::WidgetView};
use banana_api::soundcloud::public_thumbnail;
use banana_core::{
    ids::{EntryId, TrackIdentity},
    player::{PlayerCommand, PlayerReport, UnavailableReason, WindowRev},
    soundcloud::Permalink,
    track::PlainText,
};
use banana_host::{Access, ListRequest, Listing, Member};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use tao::event_loop::EventLoopWindowTarget;

const BRIDGE_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a playlist may take to be read. The page gives up sooner; this only covers a page that goes silent.
const LIST_TIMEOUT: Duration = Duration::from_secs(25);

/// A playlist being read.
#[derive(Debug)]
struct ListLoad {
    id: u32,
    permalink: Permalink,
    sent: bool,
    deadline: Instant,
}

/// A song as the widget listed it, for the host: text cleaned, a picture only when it is a public SoundCloud one.
fn member(member: &WidgetMember) -> Member {
    Member {
        permalink: member.permalink.clone(),
        title: PlainText::sanitize(&member.title),
        uploader: PlainText::sanitize(&member.uploader),
        artwork: member.artwork.as_deref().and_then(public_thumbnail),
        access: match member.access {
            WidgetAccess::Playable => Access::Playable,
            WidgetAccess::Preview => Access::Preview,
            WidgetAccess::Blocked => Access::Blocked,
        },
    }
}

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
    /// The playlist being read, and the answer waiting to be taken ([`Self::take_listing`]).
    listing: Option<ListLoad>,
    listed: Option<Listing>,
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

    /// Starts reading a playlist's songs. The answer comes from [`Self::take_listing`], exactly once for each request.
    pub fn list<T>(
        &mut self,
        request: ListRequest,
        target: &EventLoopWindowTarget<T>,
        app_data: &Path,
        deliver: impl Fn(WidgetEvent) + 'static,
    ) {
        // The router asks for one playlist at a time. An older one that is somehow still open is given up.
        self.give_up_listing();
        self.listing = Some(ListLoad {
            id: request.id,
            permalink: request.permalink,
            sent: false,
            deadline: Instant::now() + LIST_TIMEOUT,
        });
        if self.view.is_none() {
            let Ok(view) = WidgetView::new(target, app_data, deliver) else {
                self.give_up_listing();
                return;
            };
            self.view = Some(view);
            self.bridge_deadline = Some(Instant::now() + BRIDGE_TIMEOUT);
            return;
        }
        self.send_list();
    }

    /// The answer to the playlist being read, once it is in.
    pub fn take_listing(&mut self) -> Option<Listing> {
        self.listed.take()
    }

    pub fn event(&mut self, event: WidgetEvent) -> Option<PlayerReport> {
        if event == (WidgetEvent::BridgeReady {}) {
            self.bridge_ready = true;
            self.bridge_deadline = None;
            self.send_list();
            return self.send_load();
        }
        match &event {
            WidgetEvent::Members {
                list_id,
                total,
                members,
            } if self
                .listing
                .as_ref()
                .is_some_and(|list| list.id == *list_id) =>
            {
                self.listing = None;
                self.listed = Some(Listing::Members {
                    id: *list_id,
                    total: *total,
                    members: members.iter().map(member).collect(),
                });
                return None;
            }
            WidgetEvent::ListFailed { list_id }
                if self
                    .listing
                    .as_ref()
                    .is_some_and(|list| list.id == *list_id) =>
            {
                self.give_up_listing();
                return None;
            }
            _ => {}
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
        if self
            .listing
            .as_ref()
            .is_some_and(|list| now >= list.deadline)
        {
            self.give_up_listing();
        }
        if self.bridge_deadline.is_some_and(|deadline| now >= deadline) {
            self.fail()
        } else {
            None
        }
    }

    /// Ends the playlist reading as failed, so the router is told and its one-link slot frees.
    fn give_up_listing(&mut self) {
        if let Some(list) = self.listing.take() {
            self.listed = Some(Listing::Failed { id: list.id });
        }
    }

    fn send_list(&mut self) {
        let Some(list) = self.listing.as_ref() else {
            return;
        };
        if !self.bridge_ready || list.sent {
            return;
        }
        let sent = self.send(&WidgetCommand::List {
            list_id: list.id,
            permalink: list.permalink.clone(),
        });
        if sent {
            if let Some(list) = self.listing.as_mut() {
                list.sent = true;
            }
        } else {
            self.give_up_listing();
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
        // A playlist being read lives in the page that is going away.
        self.give_up_listing();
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
