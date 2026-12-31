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
use std::{
    fmt,
    time::{Duration, Instant},
};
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
    start: Instant,
    /// In milliseconds from the start. `None` while there is nothing to look after: a Mac without a song from SoundCloud, or
    /// with a paused one, is not woken up for it. A page with nothing to do wakes it twice: to begin its rest, and to close.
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
            start: Instant::now(),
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
                let report = self
                    .transport
                    .tick(self.start + Duration::from_millis(now_ms), &open);
                self.answer(report);
            }
            Event::LoopDestroyed => {
                self.stop();
                self.next_ms = None;
                return;
            }
            _ => return,
        }
        let wait_ms = if self.transport.needs_ticks() {
            Some(BEAT_MS)
        } else {
            let rest = self.transport.rest_wait();
            rest.map(|rest| BEAT_MS.max(rest.as_millis().try_into().unwrap_or(u64::MAX)))
        };
        // What happens in between does not put it off, and a song that starts does not wait for the end of a rest.
        self.next_ms = wait_ms.map(|wait_ms| {
            let next_ms = now_ms.saturating_add(wait_ms);
            self.next_ms.map_or(next_ms, |set_ms| set_ms.min(next_ms))
        });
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
        shell::{MediaPipeline, TrayRoute, route_tray},
        soundcloud::{WidgetCommand, WidgetEvent, WidgetMember},
    };
    use banana_api::{
        ApiError,
        soundcloud::{OEmbedFetcher, Url},
    };
    use banana_core::{
        ids::{AddonTrackRef, CatalogId, EntryId, LocalId, TrackIdentity},
        player::{PlayerWindow, UnavailableReason, WindowRev, WindowSlot},
        session::Command,
        soundcloud::Permalink,
        track::{PlainText, TrackMeta},
    };
    use banana_host::{AppleEvent, AppleRequest, Listing, Router, resolve_link};
    use banana_ipc::{AppleState, Inbound, LibAlbum, LibArtist, LibSong, LocalLibrary, Outbound};
    use banana_os::{MediaControls, MediaKey, MediaPlayback, NowPlayingMeta, OsError};
    use banana_playback::{
        EngineError, EngineKind, FakePlaybackEngine, FakeScript, PlaybackEngine, WebDevice,
    };
    use std::{
        cell::RefCell,
        fs,
        path::PathBuf,
        rc::Rc,
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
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
        // Its first place is no sound yet. The first one after that is.
        for (position_ms, heard) in [(0, false), (300, true)] {
            run.says(WidgetEvent::Progress {
                load_id: 1,
                position_ms,
            });
            assert_eq!(run.player.is_in_control_center(), heard);
        }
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

    /// The loop wakes up for a page that is on its way, for a song that plays and for a page that is to close, and for nothing
    /// else.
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
        assert_eq!(next(&run), Next::WakeAt(run.now_ms + BEAT_MS));
        assert_eq!(run.opened(), 1);
    }

    /// The page is a browser of its own. It goes after ten minutes without work, with two wake-ups for it.
    #[test]
    fn a_page_with_nothing_to_do_closes_after_ten_minutes_and_the_next_song_opens_one() {
        const REST_MS: u64 = 600_000;
        let reset = || SoundCloudEvent::Commands(vec![PlayerCommand::ResetSession]);
        let mut run = Run::playing();
        run.hear(SoundCloudEvent::Commands(vec![PlayerCommand::Pause]));
        run.wait(3 * REST_MS);
        assert!(run.player.transport.is_open(), "a paused song keeps it");
        assert_eq!(run.player.next_ms(), None);

        run.hear(reset());
        run.wait(BEAT_MS);
        assert_eq!(run.player.next_ms(), Some(run.now_ms + REST_MS));
        // Another song just before the end is looked after from its first beat on, and the rest begins anew after it.
        run.wait(REST_MS - 1);
        run.hear(SoundCloudEvent::Commands(vec![song(2, SONG)]));
        assert_eq!(
            (run.opened(), run.player.next_ms()),
            (1, Some(run.now_ms + 1))
        );
        run.hear(reset());
        run.wait(1);
        run.wait(REST_MS - 1);
        assert!(run.player.transport.is_open());
        run.wait(1);
        assert!(!run.player.transport.is_open());
        assert_eq!(run.player.next_ms(), None);

        run.told();
        run.hear(SoundCloudEvent::Commands(vec![song(3, SONG)]));
        assert_eq!(run.opened(), 2);
        assert_eq!(run.player.next_ms(), Some(run.now_ms + BEAT_MS));
        run.says(WidgetEvent::BridgeReady {});
        assert!(matches!(
            run.asked()[..],
            [WidgetCommand::Load { load_id: 3, .. }, WidgetCommand::Play]
        ));
        nothing(&run.told());
    }

    #[test]
    fn a_song_in_the_middle_of_a_rest_is_looked_after_at_once() {
        let mut run = Run::playing();
        run.hear(SoundCloudEvent::Commands(vec![PlayerCommand::ResetSession]));
        run.wait(300_000);
        run.hear(SoundCloudEvent::Commands(vec![song(2, SONG)]));
        assert_eq!(run.player.next_ms(), Some(run.now_ms + BEAT_MS));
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

    /// The network goes away in the middle of a song. WebKit then says nothing, and the song is not paused.
    #[test]
    fn a_song_that_stops_by_itself_stands_still_within_two_beats_and_goes_on() {
        let mut run = Run::playing();
        let place = |position_ms| WidgetEvent::Progress {
            load_id: 1,
            position_ms,
        };
        // While it plays the page names its place, and no beat finds it still.
        for second in 1..=5 {
            run.wait(1_000);
            run.says(place(second * 1_000));
        }
        assert!(run.told().iter().all(|told| matches!(
            told,
            CoreMsg::SoundCloudReport(PlayerReport::Position { .. })
        )));
        run.asked();
        run.wait(2 * BEAT_MS);
        assert_eq!(run.asked(), [WidgetCommand::Check]);
        nothing(&run.told());
        run.says(WidgetEvent::Alive { load_id: 1 });
        assert!(matches!(
            run.told()[..],
            [CoreMsg::SoundCloudReport(PlayerReport::Loading { .. })]
        ));
        // It is said once. The loop goes on asking, and the song stays the page's in Control Center.
        for _ in 0..10 {
            run.wait(BEAT_MS);
            run.says(WidgetEvent::Alive { load_id: 1 });
        }
        nothing(&run.told());
        assert!(run.player.is_in_control_center());
        run.says(place(5_200));
        run.says(place(5_400));
        assert!(matches!(
            run.told()[..],
            [
                CoreMsg::SoundCloudReport(PlayerReport::Started { .. }),
                CoreMsg::SoundCloudReport(PlayerReport::Position {
                    position_ms: 5_400,
                    ..
                }),
            ]
        ));
        assert_eq!(run.opened(), 1);
    }

    /// WebKit starts no sound in a hidden page so long after the click. The player pauses by itself and says so twice.
    #[test]
    fn a_song_that_webkit_does_not_let_start_gets_play_again_and_fails_within_two_beats() {
        let mut run = Run::playing();
        let refuse = |run: &mut Run| {
            run.asked();
            run.says(WidgetEvent::Pause { load_id: 1 });
            run.says(WidgetEvent::Pause { load_id: 1 });
            run.asked()
        };
        let mut plays = 0;
        while refuse(&mut run) == [WidgetCommand::Play] {
            plays += 1;
            assert!(plays < 10, "it never gives up");
            nothing(&run.told());
            run.says(WidgetEvent::Play { load_id: 1 });
            run.told();
        }
        nothing(&run.told());
        run.wait(BEAT_MS);
        assert!(matches!(
            run.told()[..],
            [CoreMsg::SoundCloudReport(
                PlayerReport::PausedElsewhere { .. }
            )]
        ));
        run.wait(BEAT_MS);
        assert!(matches!(
            run.told()[..],
            [CoreMsg::SoundCloudReport(PlayerReport::Failed {
                reason: UnavailableReason::SoundCloudUnavailable,
                ..
            })]
        ));
        assert_eq!(run.opened(), 1);
        assert!(!run.player.is_in_control_center());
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

    /// The song in Control Center.
    #[derive(Clone, Default)]
    struct Panel(Arc<Mutex<Option<String>>>);

    impl MediaControls for Panel {
        fn attach(&mut self, _: Box<dyn FnMut(MediaKey) + Send>) -> Result<(), OsError> {
            Ok(())
        }
        fn set_metadata(&mut self, meta: Option<&NowPlayingMeta>) -> Result<(), OsError> {
            *self.0.lock().unwrap() = meta.map(|meta| meta.title.as_str().to_owned());
            Ok(())
        }
        fn set_playback(&mut self, _: MediaPlayback) -> Result<(), OsError> {
            Ok(())
        }
        fn detach(&mut self) {}
    }

    /// What SoundCloud says of a song.
    struct Service;

    impl OEmbedFetcher for Service {
        fn fetch(&self, _: &Url) -> Result<Vec<u8>, ApiError> {
            Ok(br#"{"title":"From SoundCloud","author_name":"Artist"}"#.to_vec())
        }
    }

    /// The player of the files, which also keeps what it was asked.
    struct Files(FakePlaybackEngine, Arc<Mutex<Vec<PlayerCommand>>>);

    impl PlaybackEngine for Files {
        fn kind(&self) -> EngineKind {
            self.0.kind()
        }
        fn apply(&mut self, command: &PlayerCommand) -> Result<(), EngineError> {
            self.1.lock().unwrap().push(command.clone());
            self.0.apply(command)
        }
        fn drain_reports(&mut self) -> Vec<PlayerReport> {
            self.0.drain_reports()
        }
    }

    fn file() -> TrackIdentity {
        TrackIdentity::Local(LocalId::from_bytes([1; 16]))
    }

    /// A library with one song.
    fn library() -> LocalLibrary {
        let TrackIdentity::Local(id) = file() else {
            unreachable!()
        };
        let (artist, album) = ("ar.0000000000000001", "al.0000000000000001");
        LocalLibrary {
            artists: vec![LibArtist {
                id: artist.into(),
                name: PlainText::sanitize("Artist"),
                avatar: Default::default(),
                banner: None,
                art: None,
            }],
            albums: vec![LibAlbum {
                id: album.into(),
                title: PlainText::sanitize("Album"),
                artist_id: artist.into(),
                released: String::new(),
                genre: PlainText::sanitize(""),
                added: String::new(),
                cover: Vec::new(),
                song_ids: vec![id.as_str().into()],
                collection: true,
                single: false,
                art: None,
            }],
            songs: vec![LibSong {
                genre_names: Vec::new(),
                id: id.as_str().into(),
                title: PlainText::sanitize("From a file"),
                artist_id: artist.into(),
                performer: None,
                album_id: album.into(),
                duration_ms: 200_000,
                identity: file(),
                unplayable: None,
            }],
            ..Default::default()
        }
    }

    fn track(identity: TrackIdentity, title: &str) -> TrackMeta {
        TrackMeta {
            identity,
            library_id: None,
            title: PlainText::sanitize(title),
            artist: PlainText::sanitize("Artist"),
            album: None,
            duration_ms: Some(200_000),
        }
    }

    /// The router between SoundCloud's player, Apple Music's, Spotify's and the one of the files, with Control Center and
    /// the media keys beside them. The core thread and `mac.rs` pass the same things on.
    struct Players {
        run: Run,
        router: Router,
        media: MediaPipeline<Panel>,
        panel: Panel,
        to_apple: Vec<PlayerCommand>,
        to_spotify: Vec<PlayerCommand>,
        to_files: Arc<Mutex<Vec<PlayerCommand>>>,
    }

    impl Players {
        /// The song from SoundCloud is heard, and the one from Apple Music comes after it.
        fn new() -> Self {
            let to_files = Arc::<Mutex<Vec<_>>>::default();
            let engine = FakePlaybackEngine::new(FakeScript::default());
            let engine = Files(engine, Arc::clone(&to_files));
            let mut router = Router::with_local(Box::new(engine), library());
            router.enable_soundcloud();
            router.enable_addons();
            assert!(router.enable_apple());
            router.apple_event(AppleEvent::Status {
                state: AppleState::Connected,
                reason: None,
            });
            router.relay(Inbound::AddSoundCloudLink(link(SONG), Default::default()));
            let asked = router.take_soundcloud_link().unwrap();
            router.finish_soundcloud_link(resolve_link(asked, &Service, |_| None));
            let panel = Panel::default();
            let media = MediaPipeline::attach(panel.clone(), false, Box::new(|_| {}));
            let mut both = Self {
                run: Run::new(),
                router,
                media: media.unwrap(),
                panel,
                to_apple: Vec::new(),
                to_spotify: Vec::new(),
                to_files,
            };
            both.page(Command::TogglePlay);
            both.says(WidgetEvent::BridgeReady {});
            both.is_heard(1);

            let id = TrackIdentity::Catalog(CatalogId::new("1").unwrap());
            let song = track(id, "From Apple Music");
            let query = "song".into();
            both.router.relay_with_id(7, Inbound::AppleSearch { query });
            both.router.apple_event(AppleEvent::SearchResults {
                query_id: 7,
                tracks: vec![song.clone()],
            });
            both.page(Command::PlayNext { track: song });
            both
        }

        /// Everybody hears of what the router said, until there is nothing more to say.
        fn pass_on(&mut self, mut messages: Vec<Outbound>) {
            loop {
                for message in messages.drain(..) {
                    assert!(self.media.on_message(&message, self.run.now_ms).is_none());
                }
                for request in self.router.take_apple_requests() {
                    if let AppleRequest::Player(command) = request {
                        self.to_apple.push(command);
                    }
                }
                self.to_spotify.extend(self.router.take_addon_commands());
                let commands = self.router.take_soundcloud_commands();
                if !commands.is_empty() {
                    self.run.hear(SoundCloudEvent::Commands(commands));
                }
                let told = self.run.told();
                if told.is_empty() {
                    break;
                }
                for message in told {
                    if let CoreMsg::SoundCloudReport(report) = message {
                        messages.extend(self.router.report_soundcloud(report));
                    }
                }
            }
            let shows = self.run.player.is_in_control_center();
            let error = self.media.set_page_shows_song(shows, self.run.now_ms);
            assert!(error.is_none());
        }

        fn page(&mut self, command: Command) {
            let messages = self.router.relay(Inbound::Command(command));
            self.pass_on(messages);
        }

        fn says(&mut self, event: WidgetEvent) {
            self.run.says(event);
            self.pass_on(Vec::new());
        }

        /// The song that SoundCloud's page loaded under this number starts, and there is sound.
        fn is_heard(&mut self, load_id: u32) {
            self.says(WidgetEvent::Ready { load_id });
            self.says(WidgetEvent::Play { load_id });
            for position_ms in [0, 300] {
                self.says(WidgetEvent::Progress {
                    load_id,
                    position_ms,
                });
            }
        }

        /// One press, which macOS gives to Banana and to SoundCloud's page. There it is a Play or a Pause.
        fn press(&mut self, in_page: MediaKey) {
            self.run.now_ms += 1_000;
            for key in [MediaKey::Toggle, in_page] {
                let action = self.media.on_key(key, self.run.now_ms).map(route_tray);
                if let Some(TrayRoute::Core(action)) = action {
                    let messages = self.router.relay(Inbound::TrayAction(action));
                    self.pass_on(messages);
                }
            }
        }

        /// What SoundCloud's page and then Apple Music's player were asked since the last time, as far as it can be heard.
        fn asked(&mut self) -> [Vec<&'static str>; 2] {
            let [soundcloud, apple, _, _] = self.everyone_asked();
            [soundcloud, apple]
        }

        /// The same, and then Spotify's player and the one of the files.
        fn everyone_asked(&mut self) -> [Vec<&'static str>; 4] {
            let soundcloud = self.run.asked().into_iter();
            let soundcloud = soundcloud.filter_map(|asked| match asked {
                WidgetCommand::Load { .. } => Some("load"),
                WidgetCommand::Play => Some("play"),
                WidgetCommand::Pause => Some("pause"),
                WidgetCommand::Clear => Some("clear"),
                _ => None,
            });
            let heard = |commands: Vec<PlayerCommand>| {
                let asked = commands.into_iter().filter_map(|asked| match asked {
                    PlayerCommand::LoadWindow(window) if window.current.is_some() => Some("load"),
                    // Nothing to play. It also comes with news of the songs after this one.
                    PlayerCommand::LoadWindow(_) | PlayerCommand::ResetSession => Some("clear"),
                    PlayerCommand::Play => Some("play"),
                    PlayerCommand::Pause => Some("pause"),
                    _ => None,
                });
                let mut asked: Vec<_> = asked.collect();
                asked.dedup();
                asked
            };
            [
                soundcloud.collect(),
                heard(std::mem::take(&mut self.to_apple)),
                heard(std::mem::take(&mut self.to_spotify)),
                heard(std::mem::take(&mut self.to_files.lock().unwrap())),
            ]
        }

        fn shown(&self) -> Option<String> {
            self.panel.0.lock().unwrap().clone()
        }
    }

    /// Whose song it is has it alone: the other one is silent and hears of no key.
    #[test]
    fn soundcloud_and_apple_music_never_play_together_and_a_press_counts_once() {
        let mut both = Players::new();
        let [soundcloud, apple] = both.asked();
        assert!(soundcloud.starts_with(&["load"]), "{soundcloud:?}");
        assert!(apple.iter().all(|asked| *asked == "clear"), "{apple:?}");
        // The page shows its song in Control Center by itself.
        assert_eq!(both.shown(), None);
        both.press(MediaKey::Pause);
        assert_eq!(both.asked(), [vec!["pause"], vec![]]);
        both.press(MediaKey::Play);
        assert_eq!(both.asked(), [vec!["play"], vec![]]);

        both.page(Command::Next);
        assert_eq!(both.asked(), [vec!["clear"], vec!["load"]]);
        assert_eq!(both.shown().as_deref(), Some("From Apple Music"));
        both.press(MediaKey::Pause);
        assert_eq!(both.asked(), [vec![], vec!["pause"]]);
        both.press(MediaKey::Play);
        assert_eq!(both.asked(), [vec![], vec!["play"]]);

        both.page(Command::Previous);
        assert_eq!(both.asked(), [vec!["load", "play"], vec!["clear"]]);
        both.is_heard(2);
        assert_eq!(both.shown(), None);
    }

    /// With Spotify and a file between them it is still one song at a time, for the ears, the keys and Control Center.
    #[test]
    fn of_soundcloud_apple_music_spotify_and_a_file_only_one_plays_and_a_press_counts_once() {
        let mut players = Players::new();
        let id = AddonTrackRef::new("spotify", "spotify:track:0000000000000000000001").unwrap();
        let spotify = track(TrackIdentity::Addon(id), "From Spotify");
        players.router.allow_addon_track(&spotify);
        players.page(Command::AddToEnd { track: spotify });
        let file = track(file(), "From a file");
        players.page(Command::AddToEnd { track: file });
        players.everyone_asked();

        // Only `who` is asked for something that can be heard, and it is `what`. The one that played `before` is told to stop.
        let only = |players: &mut Players, before: usize, who: usize, what: &[&str]| {
            for (player, asked) in players.everyone_asked().iter().enumerate() {
                if player == who {
                    assert_eq!(asked, what, "player {player}");
                } else {
                    assert!(
                        asked.iter().all(|asked| *asked == "clear"),
                        "{player}: {asked:?}"
                    );
                    assert!(player != before || !asked.is_empty(), "{player} plays on");
                }
            }
        };
        // SoundCloud's page shows its song in Control Center by itself, so Banana shows none.
        let titles = [
            None,
            Some("From Apple Music"),
            Some("From Spotify"),
            Some("From a file"),
        ];
        let mut before = 0;
        for who in [0, 1, 2, 3, 2, 1, 0, 1] {
            if who != before {
                let next = who > before;
                players.page(if next {
                    Command::Next
                } else {
                    Command::Previous
                });
                // The page of SoundCloud is told to play when it has the song.
                let what: &[_] = if who == 0 {
                    &["load", "play"]
                } else {
                    &["load"]
                };
                only(&mut players, before, who, what);
                if who == 0 {
                    players.is_heard(2);
                }
                before = who;
            }
            assert_eq!(players.shown().as_deref(), titles[who]);
            players.press(MediaKey::Pause);
            only(&mut players, who, who, &["pause"]);
            players.press(MediaKey::Play);
            only(&mut players, who, who, &["play"]);
        }
    }
}
