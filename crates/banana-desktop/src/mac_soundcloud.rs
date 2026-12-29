//! SoundCloud on macOS: what the core wants of the player, what the player's page says, and when the loop looks at it. The
//! page cannot open in a unit test, so it is behind the transport's [`Player`] here. `mac.rs` has the real one and passes
//! every event of its loop to [`SoundCloudPlayer`].

use crate::{
    core_thread::CoreMsg,
    diag_log::DiagLog,
    mac_window::{BEAT_MS, UserEvent, log_both},
    soundcloud::{Player, WidgetSignal, WidgetTransport},
};
use banana_core::player::{PlayerCommand, PlayerReport};
use banana_host::{ListRequest, SoundCloudFade};
use banana_playback::WebOutput;
use std::{fmt, time::Instant};
use tao::event::Event;

/// Something for the player, or from it.
#[derive(Debug)]
pub enum SoundCloudEvent {
    Commands(Vec<PlayerCommand>),
    /// The steps of a crossfade.
    Fade(Vec<SoundCloudFade>),
    /// The output device that the listener chose.
    Output(WebOutput),
    /// A playlist to read.
    List(ListRequest),
    /// From the page with this number.
    Signal(u32, WidgetSignal),
}

/// The player, and the time at which the loop has to look at it.
pub struct SoundCloudPlayer<V: Player> {
    transport: WidgetTransport<V>,
    /// In milliseconds from the start. `None` while there is nothing to look after: a Mac without a song from SoundCloud, or
    /// with a paused one, is not woken up for it.
    next_ms: Option<u64>,
    /// The chosen output, until there is a page that it matters to.
    output: Option<WebOutput>,
    /// The way back to the core.
    tell: Box<dyn Fn(CoreMsg)>,
    diag: DiagLog,
}

impl<V: Player> fmt::Debug for SoundCloudPlayer<V> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SoundCloudPlayer")
            .field("next_ms", &self.next_ms)
            .finish_non_exhaustive()
    }
}

impl<V: Player> SoundCloudPlayer<V> {
    pub fn new(
        transport: WidgetTransport<V>,
        tell: impl Fn(CoreMsg) + 'static,
        diag: DiagLog,
    ) -> Self {
        Self {
            transport,
            next_ms: None,
            output: None,
            tell: Box::new(tell),
            diag,
        }
    }

    /// Whether macOS shows a song of the page in Control Center by itself now.
    pub fn is_in_control_center(&self) -> bool {
        self.transport.has_heard_song()
    }

    /// When the loop has to wake up for the player.
    pub fn next_ms(&self) -> Option<u64> {
        self.next_ms
    }

    /// One turn of the loop. `open` makes the page with the number that it is given.
    pub fn turn(
        &mut self,
        event: &Event<'_, UserEvent>,
        now_ms: u64,
        open: impl Fn(u32) -> Option<V>,
    ) {
        match event {
            Event::UserEvent(UserEvent::SoundCloud(event)) => self.hear(event, &open),
            Event::NewEvents(_) if self.next_ms.is_some_and(|next_ms| now_ms >= next_ms) => {
                self.next_ms = None;
                let report = self.transport.tick(Instant::now(), &open);
                self.answer(report);
            }
            Event::LoopDestroyed => self.stop(),
            _ => return,
        }
        let next_ms = self.next_ms.unwrap_or(now_ms + BEAT_MS);
        self.next_ms = self.transport.needs_ticks().then_some(next_ms);
    }

    fn hear(&mut self, event: &SoundCloudEvent, open: &impl Fn(u32) -> Option<V>) {
        match event {
            SoundCloudEvent::Commands(commands) => {
                for command in commands {
                    let report = self.transport.command(command.clone(), open);
                    self.answer(report);
                }
            }
            SoundCloudEvent::Fade(steps) => {
                for step in steps {
                    let report = self.transport.fade(step.clone(), open);
                    self.answer(report);
                }
            }
            // The transport does not hear of it: for a chosen device it would open the other page that Windows needs.
            SoundCloudEvent::Output(output) => {
                self.output = Some(output.clone());
                self.answer(None);
            }
            SoundCloudEvent::List(ListRequest { id, permalink }) => {
                let request = ListRequest {
                    id: *id,
                    permalink: permalink.clone(),
                };
                self.transport.list(request, open);
                self.answer(None);
            }
            SoundCloudEvent::Signal(id, signal) => {
                let report = match signal {
                    WidgetSignal::Event(event) => self.transport.event(*id, event.clone()),
                    WidgetSignal::Lost(kind) => {
                        let line = format!("soundcloud player process failed kind={kind}");
                        log_both(&self.diag, &line);
                        self.transport.lost(*id, open)
                    }
                };
                self.answer(report);
            }
        }
    }

    /// Tells the core what came of an event.
    fn answer(&mut self, report: Option<PlayerReport>) {
        // WebKit plays on the system default only, so any other device is one that the player cannot use. Settings says so,
        // and only to who listens to SoundCloud.
        if self.transport.is_open()
            && let Some(WebOutput { seq, device }) = self.output.take()
        {
            let ok = device.is_none();
            (self.tell)(CoreMsg::SoundCloudOutput { seq, ok });
        }
        if let Some(report) = report {
            (self.tell)(CoreMsg::SoundCloudReport(report));
        }
        if let Some(listing) = self.transport.take_listing() {
            (self.tell)(CoreMsg::SoundCloudListing(listing));
        }
    }

    /// Banana ends. The page would play on until the process is gone, and the last save, which comes first, can take
    /// seconds.
    fn stop(&mut self) {
        let nobody = |_| None;
        // The song before can still be fading out, in a player of its own.
        let _ = self.transport.fade(SoundCloudFade::TailEnd, nobody);
        let _ = self.transport.command(PlayerCommand::ResetSession, nobody);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        mac_window::Next,
        soundcloud::{WidgetCommand, WidgetEvent, WidgetMember},
    };
    use banana_core::{
        ids::{CatalogId, EntryId, TrackIdentity},
        player::{PlayerWindow, UnavailableReason, WindowRev, WindowSlot},
        soundcloud::Permalink,
        track::{PlainText, TrackMeta},
    };
    use banana_host::Listing;
    use banana_playback::WebDevice;
    use std::{
        cell::RefCell,
        fs,
        path::PathBuf,
        rc::Rc,
        sync::atomic::{AtomicUsize, Ordering},
    };
    use tao::event::StartCause;

    const SONG: &str = "https://soundcloud.com/artist/track";

    /// What each page was asked to do, in the order in which they were opened.
    #[derive(Clone, Default)]
    struct Pages(Rc<RefCell<Vec<Vec<WidgetCommand>>>>);

    struct Page(Pages, usize);

    impl Player for Page {
        fn send(&self, command: &WidgetCommand) -> bool {
            self.0.0.borrow_mut()[self.1].push(command.clone());
            true
        }
    }

    /// The loop as `mac.rs` runs it, with a page that only a test sees and a clock that it moves.
    struct Run {
        player: SoundCloudPlayer<Page>,
        pages: Pages,
        told: Rc<RefCell<Vec<CoreMsg>>>,
        now_ms: u64,
        /// Where the log is.
        dir: PathBuf,
    }

    impl Drop for Run {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    impl Run {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let (process, next) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
            let dir = std::env::temp_dir().join(format!("banana-soundcloud-{process}-{next}"));
            let told = Rc::<RefCell<Vec<_>>>::default();
            let core = Rc::clone(&told);
            let transport = WidgetTransport::new(40, false);
            Self {
                player: SoundCloudPlayer::new(
                    transport,
                    move |message| core.borrow_mut().push(message),
                    DiagLog::new(&dir),
                ),
                pages: Pages::default(),
                told,
                now_ms: 0,
                dir,
            }
        }

        /// A song from SoundCloud plays.
        fn playing() -> Self {
            let mut run = Self::new();
            run.hear(SoundCloudEvent::Commands(vec![song(1, SONG)]));
            run.says(WidgetEvent::BridgeReady {});
            run.says(WidgetEvent::Ready { load_id: 1 });
            run.says(WidgetEvent::Play { load_id: 1 });
            run.told.take();
            run
        }

        fn turn(&mut self, event: &Event<'_, UserEvent>) {
            let pages = self.pages.clone();
            self.player.turn(event, self.now_ms, |id| {
                let mut opened = pages.0.borrow_mut();
                opened.push(Vec::new());
                assert_eq!(opened.len(), id as usize);
                Some(Page(pages.clone(), id as usize - 1))
            });
        }

        fn hear(&mut self, event: SoundCloudEvent) {
            self.turn(&Event::UserEvent(UserEvent::SoundCloud(event)));
        }

        /// The page that was opened last says something.
        fn says(&mut self, event: WidgetEvent) {
            let page = u32::try_from(self.opened()).unwrap();
            self.hear(SoundCloudEvent::Signal(page, WidgetSignal::Event(event)));
        }

        /// Lets time go by. Like tao it runs the loop only when it was asked to.
        fn wait(&mut self, ms: u64) {
            let end = self.now_ms + ms;
            while let Some(next_ms) = self.player.next_ms().filter(|next_ms| *next_ms <= end) {
                self.now_ms = next_ms;
                self.turn(&Event::NewEvents(StartCause::Poll));
                assert_ne!(self.player.next_ms(), Some(next_ms), "it never sleeps");
            }
            self.now_ms = end;
        }

        fn opened(&self) -> usize {
            self.pages.0.borrow().len()
        }

        /// What the page that was opened last was asked to do since the last time.
        fn asked(&self) -> Vec<WidgetCommand> {
            let mut pages = self.pages.0.borrow_mut();
            pages.last_mut().map(std::mem::take).unwrap_or_default()
        }

        fn told(&self) -> Vec<CoreMsg> {
            self.told.take()
        }
    }

    fn link(link: &str) -> Permalink {
        Permalink::parse(link).unwrap()
    }

    /// The queue with one song in it, which plays.
    fn window(entry: u64, identity: TrackIdentity) -> PlayerCommand {
        PlayerCommand::LoadWindow(PlayerWindow {
            rev: WindowRev(1),
            current: Some(WindowSlot {
                entry: EntryId::from_raw(entry),
                track: TrackMeta {
                    identity,
                    library_id: None,
                    title: PlainText::sanitize("Song"),
                    artist: PlainText::sanitize("Uploader"),
                    album: None,
                    duration_ms: None,
                },
            }),
            next: [None, None],
            playing: true,
            position_ms: 0,
        })
    }

    fn song(entry: u64, address: &str) -> PlayerCommand {
        window(entry, TrackIdentity::SoundCloud(link(address)))
    }

    fn device(seq: u32) -> SoundCloudEvent {
        let device = Some(WebDevice {
            name: "Headphones".into(),
            nth: 0,
            of: 1,
        });
        SoundCloudEvent::Output(WebOutput { seq, device })
    }

    fn nothing(told: &[CoreMsg]) {
        assert!(told.is_empty(), "{told:?}");
    }

    /// Who never plays a song from SoundCloud pays nothing for it: no page, no process, no visit to the network, and no
    /// wake-up.
    #[test]
    fn without_a_song_from_soundcloud_nothing_opens_and_the_loop_sleeps() {
        let mut run = Run::new();
        let file = TrackIdentity::Catalog(CatalogId::new("c001").unwrap());
        for event in [
            SoundCloudEvent::Fade(vec![
                SoundCloudFade::PrepareAhead(20_000),
                SoundCloudFade::Prepare(None),
                SoundCloudFade::Gain(500),
                SoundCloudFade::TailEnd,
            ]),
            device(1),
            SoundCloudEvent::Commands(vec![
                window(1, file),
                PlayerCommand::Play,
                PlayerCommand::Seek { position_ms: 9 },
                PlayerCommand::SetVolume {
                    percent: 9,
                    muted: false,
                },
                PlayerCommand::Pause,
                PlayerCommand::ResetSession,
            ]),
        ] {
            run.hear(event);
            assert_eq!(run.player.next_ms(), None);
        }
        run.turn(&Event::NewEvents(StartCause::Poll));
        run.turn(&Event::MainEventsCleared);
        run.turn(&Event::UserEvent(UserEvent::Show));
        run.turn(&Event::LoopDestroyed);
        assert_eq!((run.opened(), run.player.next_ms()), (0, None));
        nothing(&run.told());
    }

    #[test]
    fn a_song_opens_the_page_and_the_core_hears_how_it_goes() {
        let mut run = Run::new();
        run.hear(SoundCloudEvent::Commands(vec![song(1, SONG)]));
        assert_eq!(run.opened(), 1);
        assert!(run.asked().is_empty(), "the page is not there yet");
        run.says(WidgetEvent::BridgeReady {});
        assert!(matches!(
            run.asked()[..],
            [
                WidgetCommand::Load {
                    load_id: 1,
                    volume: 64,
                    ..
                },
                WidgetCommand::Play
            ]
        ));
        nothing(&run.told());
        run.says(WidgetEvent::Ready { load_id: 1 });
        run.says(WidgetEvent::Play { load_id: 1 });
        run.says(WidgetEvent::Progress {
            load_id: 1,
            position_ms: 700,
        });
        run.says(WidgetEvent::Finish { load_id: 1 });
        assert!(matches!(
            run.told()[..],
            [
                CoreMsg::SoundCloudReport(PlayerReport::Accepted { .. }),
                CoreMsg::SoundCloudReport(PlayerReport::Started { .. }),
                CoreMsg::SoundCloudReport(PlayerReport::Position {
                    position_ms: 700,
                    ..
                }),
                CoreMsg::SoundCloudReport(PlayerReport::Ended { .. }),
            ]
        ));
    }

    #[test]
    fn the_song_is_in_control_center_by_itself_once_it_is_heard() {
        let mut run = Run::playing();
        assert!(!run.player.is_in_control_center());
        run.says(WidgetEvent::Progress {
            load_id: 1,
            position_ms: 300,
        });
        assert!(run.player.is_in_control_center());
        run.hear(SoundCloudEvent::Commands(vec![PlayerCommand::ResetSession]));
        assert!(!run.player.is_in_control_center());
    }

    #[test]
    fn several_commands_at_once_and_a_crossfade_go_to_the_page_in_order() {
        let mut run = Run::playing();
        run.asked();
        run.hear(SoundCloudEvent::Fade(vec![
            SoundCloudFade::Tail,
            SoundCloudFade::Gain(0),
        ]));
        run.hear(SoundCloudEvent::Commands(vec![
            song(2, "https://soundcloud.com/artist/two"),
            PlayerCommand::Pause,
            PlayerCommand::Seek { position_ms: 5 },
        ]));
        run.hear(SoundCloudEvent::Fade(vec![SoundCloudFade::TailGain(500)]));
        assert!(matches!(
            run.asked()[..],
            [
                WidgetCommand::Tail,
                WidgetCommand::Load {
                    load_id: 2,
                    volume: 0,
                    ..
                },
                WidgetCommand::Play,
                WidgetCommand::Pause,
                WidgetCommand::Seek { position_ms: 5 },
                WidgetCommand::TailVolume { permille: 32 },
            ]
        ));
        nothing(&run.told());
    }

    /// The loop wakes up for a page that is on its way and for a song that plays, and for nothing else.
    #[test]
    fn the_loop_wakes_up_only_while_the_player_has_something_to_do() {
        let mut run = Run::new();
        let next = |run: &Run| Next::Wait.no_later_than(run.player.next_ms());
        run.now_ms = 700;
        run.hear(SoundCloudEvent::Commands(vec![song(1, SONG)]));
        assert_eq!(next(&run), Next::WakeAt(2_700), "the page can fail to come");
        // What happens in between does not put it off.
        run.now_ms = 1_500;
        run.says(WidgetEvent::BridgeReady {});
        run.says(WidgetEvent::Ready { load_id: 1 });
        run.says(WidgetEvent::Play { load_id: 1 });
        assert_eq!(next(&run), Next::WakeAt(2_700));
        run.wait(1_200);
        assert_eq!(next(&run), Next::WakeAt(4_700));

        run.hear(SoundCloudEvent::Commands(vec![PlayerCommand::Pause]));
        assert_eq!(next(&run), Next::Wait, "a paused song may rest");
        run.wait(3_600_000);
        run.hear(SoundCloudEvent::Commands(vec![PlayerCommand::Play]));
        assert_eq!(next(&run), Next::WakeAt(run.now_ms + BEAT_MS));
        run.says(WidgetEvent::Finish { load_id: 1 });
        assert_eq!(next(&run), Next::Wait, "it is over");
        run.hear(SoundCloudEvent::Commands(vec![PlayerCommand::ResetSession]));
        assert_eq!(next(&run), Next::Wait);
        assert_eq!(run.opened(), 1);
    }

    #[test]
    fn a_player_that_goes_quiet_is_asked_and_is_replaced_within_twenty_seconds() {
        let mut run = Run::playing();
        run.asked();
        run.wait(3_000);
        run.says(WidgetEvent::Progress {
            load_id: 1,
            position_ms: 3_000,
        });
        run.told();
        // One beat without a word is nothing. From the next one on it is asked every time.
        run.wait(1_000);
        assert!(run.asked().is_empty());
        // The loop also runs for everything else in Banana. That is no beat.
        for _ in 0..30 {
            run.turn(&Event::NewEvents(StartCause::Poll));
        }
        assert!(run.asked().is_empty());
        run.wait(17_000);
        assert_eq!(run.asked(), vec![WidgetCommand::Check; 8]);
        assert_eq!(run.opened(), 1);
        run.wait(1_000);
        assert_eq!(run.opened(), 2);
        run.says(WidgetEvent::BridgeReady {});
        assert!(matches!(
            run.asked()[..],
            [
                WidgetCommand::Load { .. },
                WidgetCommand::Seek { position_ms: 3_000 },
                WidgetCommand::Play
            ]
        ));
        assert!(matches!(
            run.told()[..],
            [CoreMsg::SoundCloudReport(PlayerReport::Loading { .. })]
        ));
        // The new one goes quiet too: the song is given up, with a message on the screen.
        run.wait(20_000);
        assert!(matches!(
            run.told()[..],
            [CoreMsg::SoundCloudReport(PlayerReport::Failed {
                reason: UnavailableReason::SoundCloudUnavailable,
                ..
            })]
        ));
        assert_eq!((run.opened(), run.player.next_ms()), (2, None));
    }

    #[test]
    fn a_page_whose_process_ends_is_made_anew_once_and_the_log_says_so() {
        let mut run = Run::playing();
        run.says(WidgetEvent::Progress {
            load_id: 1,
            position_ms: 61_000,
        });
        run.told();
        let lost = |page| SoundCloudEvent::Signal(page, WidgetSignal::Lost("render_exited".into()));
        run.hear(lost(1));
        assert_eq!(run.opened(), 2);
        run.says(WidgetEvent::BridgeReady {});
        let asked = run.asked();
        assert!(
            asked.contains(&WidgetCommand::Seek {
                position_ms: 61_000
            }),
            "{asked:?}"
        );
        assert!(matches!(
            run.told()[..],
            [CoreMsg::SoundCloudReport(PlayerReport::Loading { .. })]
        ));
        // It ends again: the song is given up, with a message on the screen.
        run.hear(lost(2));
        assert_eq!(run.opened(), 2);
        assert!(matches!(
            run.told()[..],
            [CoreMsg::SoundCloudReport(PlayerReport::Failed {
                reason: UnavailableReason::SoundCloudUnavailable,
                ..
            })]
        ));
        assert_eq!(run.player.next_ms(), None);
        let log = fs::read_to_string(DiagLog::new(&run.dir).path()).unwrap();
        assert!(log.contains(" soundcloud player process failed kind=render_exited\n"));
    }

    /// For another device the player on Windows gets another page. Here that would only cut the song.
    #[test]
    fn the_player_stays_on_the_default_output_and_says_so_once_it_is_open() {
        let mut run = Run::new();
        let answers = |run: &Run| -> Vec<(u32, bool)> {
            let told = run.told().into_iter();
            told.filter_map(|told| match told {
                CoreMsg::SoundCloudOutput { seq, ok } => Some((seq, ok)),
                _ => None,
            })
            .collect()
        };
        run.hear(device(1));
        run.hear(device(2));
        assert_eq!(answers(&run), [], "nobody listens to SoundCloud");
        run.hear(SoundCloudEvent::Commands(vec![song(1, SONG)]));
        assert_eq!(answers(&run), [(2, false)]);
        run.says(WidgetEvent::BridgeReady {});
        run.says(WidgetEvent::Ready { load_id: 1 });
        run.hear(device(3));
        assert_eq!(answers(&run), [(3, false)]);
        run.hear(SoundCloudEvent::Output(WebOutput {
            seq: 4,
            device: None,
        }));
        assert_eq!(answers(&run), [(4, true)]);
        assert_eq!(run.opened(), 1);
        let asked = run.asked();
        let output = |asked: &WidgetCommand| matches!(asked, WidgetCommand::Output { .. });
        assert!(!asked.iter().any(output), "{asked:?}");
    }

    #[test]
    fn a_playlist_is_read_in_the_page_and_its_songs_go_to_the_core() {
        let mut run = Run::new();
        let list = |id| {
            let permalink = link("https://soundcloud.com/artist/sets/list");
            SoundCloudEvent::List(ListRequest { id, permalink })
        };
        run.hear(list(7));
        run.says(WidgetEvent::BridgeReady {});
        assert!(matches!(
            run.asked()[..],
            [WidgetCommand::List { list_id: 7, .. }]
        ));
        assert!(run.player.next_ms().is_some(), "the answer can stay away");
        run.says(WidgetEvent::Members {
            list_id: 7,
            total: 3,
            members: vec![WidgetMember {
                permalink: Some(link(SONG)),
                title: "One".into(),
                uploader: "Artist".into(),
                artwork: None,
                access: crate::soundcloud::WidgetAccess::Playable,
            }],
        });
        let told = run.told();
        let [CoreMsg::SoundCloudListing(Listing::Members { id, total, members })] = &told[..]
        else {
            panic!("{told:?}");
        };
        assert_eq!((*id, *total, members.len()), (7, 3, 1));
        assert_eq!(run.player.next_ms(), None);
        // The page goes while it reads the next one.
        run.hear(list(8));
        run.hear(SoundCloudEvent::Signal(1, WidgetSignal::Lost("x".into())));
        assert!(matches!(
            run.told()[..],
            [CoreMsg::SoundCloudListing(Listing::Failed { id: 8 })]
        ));
    }

    /// The last save can take seconds, and the page would play until it is over.
    #[test]
    fn banana_ends_without_a_sound_also_in_the_middle_of_a_crossfade() {
        let mut run = Run::playing();
        run.asked();
        run.turn(&Event::LoopDestroyed);
        assert_eq!(run.asked(), [WidgetCommand::Clear]);
        assert_eq!(run.player.next_ms(), None);

        let mut run = Run::playing();
        run.hear(SoundCloudEvent::Fade(vec![SoundCloudFade::Tail]));
        run.hear(SoundCloudEvent::Commands(vec![song(2, SONG)]));
        run.asked();
        run.turn(&Event::LoopDestroyed);
        assert_eq!(run.asked(), [WidgetCommand::TailEnd, WidgetCommand::Clear]);
        assert_eq!(run.opened(), 1);
    }
}
