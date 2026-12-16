use banana_host::{HostMode, Router};
use banana_ipc::{
    IpcError, Outbound, Sender, TrayActionWire, encode_shell_activate, encode_shell_quit,
    encode_shell_tray_action, encode_shell_window_closed,
};
use banana_store::{MemoryPrefsBackend, Preferences, PrefsBackend, save_prefs};
use std::{
    io::{self, Write},
    sync::{
        Arc,
        mpsc::{self, RecvTimeoutError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crate::bridge::ShellIds;

const TICK_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Debug)]
pub enum CoreMsg {
    Frame(Sender, Vec<u8>),
    ReplyError(IpcError),
    Stop,
}

#[derive(Debug)]
pub enum CoreEvent {
    Deliver(Vec<Outbound>),
    /// The shell settings changed. Sent before the file is written, so the
    /// change applies for this run even when the write fails.
    Settings {
        keep_in_tray: bool,
        media_keys: bool,
    },
    Quit,
}

#[derive(Clone, Debug)]
pub struct CoreHandle {
    tx: mpsc::Sender<CoreMsg>,
    ids: Arc<ShellIds>,
}

impl CoreHandle {
    /// Starts the core worker. `mode` picks the Router mode; the desktop app
    /// passes `HostMode::Demo`.
    pub fn spawn(
        mode: HostMode,
        sink: impl FnMut(CoreEvent) -> bool + Send + 'static,
        on_tick: impl FnMut(u64) + Send + 'static,
    ) -> io::Result<(Self, JoinHandle<()>)> {
        Self::spawn_with_prefs(
            mode,
            Preferences::default(),
            Box::new(MemoryPrefsBackend::default()),
            sink,
            on_tick,
        )
    }

    /// Like [`CoreHandle::spawn`], with the preferences loaded at startup and
    /// the backend that saves them. The core thread writes after every change.
    pub fn spawn_with_prefs(
        mode: HostMode,
        prefs: Preferences,
        store: Box<dyn PrefsBackend + Send>,
        sink: impl FnMut(CoreEvent) -> bool + Send + 'static,
        on_tick: impl FnMut(u64) + Send + 'static,
    ) -> io::Result<(Self, JoinHandle<()>)> {
        let (tx, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("banana-core".into())
            .spawn(move || run(mode, prefs, store, rx, sink, on_tick))?;
        Ok((
            Self {
                tx,
                ids: Arc::default(),
            },
            worker,
        ))
    }

    pub fn send(&self, msg: CoreMsg) -> io::Result<()> {
        self.tx
            .send(msg)
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    pub fn activate(&self) -> io::Result<()> {
        self.shell_frame(encode_shell_activate(self.ids.next()))
    }

    pub fn tray_action(&self, action: TrayActionWire) -> io::Result<()> {
        self.shell_frame(encode_shell_tray_action(self.ids.next(), action))
    }

    pub fn window_closed(&self) -> io::Result<()> {
        self.shell_frame(encode_shell_window_closed(self.ids.next()))
    }

    pub fn quit(&self) -> io::Result<()> {
        self.shell_frame(encode_shell_quit(self.ids.next()))
    }

    pub fn shutdown(&self) -> io::Result<()> {
        self.send(CoreMsg::Stop)
    }

    fn shell_frame(&self, frame: Result<Vec<u8>, IpcError>) -> io::Result<()> {
        self.send(CoreMsg::Frame(
            Sender::Shell,
            frame.map_err(io::Error::other)?,
        ))
    }
}

/// Drops `Outbound::Error` replies to Shell frames. Tray and media keys are
/// fire and forget, so a `NotAllowed` reply (Live mode, for example) must not
/// reach the page.
pub fn drop_shell_errors(sender: Sender, messages: &mut Vec<Outbound>) {
    if sender == Sender::Shell {
        messages.retain(|message| !matches!(message, Outbound::Error { .. }));
    }
}

/// Writes the router log lines to stderr. Lines carry error names only.
fn drain_log(router: &mut Router) {
    for line in router.drain_log() {
        let _ = writeln!(io::stderr().lock(), "core {line}");
    }
}

/// Hands a changed preference document to the main thread, then writes it.
/// The change applies even when the write fails; the page is told once with
/// `SettingsSaveFailed`. Returns false when the sink is gone.
pub fn flush_prefs(
    router: &mut Router,
    store: &mut dyn PrefsBackend,
    sink: &mut impl FnMut(CoreEvent) -> bool,
) -> bool {
    let Some(prefs) = router.take_prefs_to_save() else {
        return true;
    };
    if !sink(CoreEvent::Settings {
        keep_in_tray: prefs.close_to_tray,
        media_keys: prefs.media_keys,
    }) {
        return false;
    }
    if save_prefs(store, &prefs).is_err() {
        let _ = writeln!(io::stderr().lock(), "core settings save failed");
        return sink(CoreEvent::Deliver(vec![Outbound::SettingsSaveFailed]));
    }
    true
}

fn run(
    mode: HostMode,
    prefs: Preferences,
    mut store: Box<dyn PrefsBackend + Send>,
    rx: mpsc::Receiver<CoreMsg>,
    mut sink: impl FnMut(CoreEvent) -> bool,
    mut on_tick: impl FnMut(u64),
) {
    // live slice: take_wiped
    let mut router = Router::new(mode);
    router.set_preferences(prefs);
    let clock = Instant::now();
    let mut next_tick = clock + TICK_INTERVAL;

    loop {
        match rx.recv_timeout(next_tick.saturating_duration_since(Instant::now())) {
            Ok(CoreMsg::Frame(sender, bytes)) => {
                let mut messages = router.handle(sender, &bytes);
                drop_shell_errors(sender, &mut messages);
                drain_log(&mut router);
                if !messages.is_empty() && !sink(CoreEvent::Deliver(messages)) {
                    break;
                }
                if !flush_prefs(&mut router, &mut *store, &mut sink) {
                    break;
                }
                if router.quit_requested() {
                    let _ = sink(CoreEvent::Quit);
                    break;
                }
            }
            Ok(CoreMsg::ReplyError(code)) => {
                if !sink(CoreEvent::Deliver(vec![Outbound::Error { code }])) {
                    break;
                }
            }
            Ok(CoreMsg::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }

        let now = Instant::now();
        if now >= next_tick {
            let now_ms = now
                .duration_since(clock)
                .as_millis()
                .try_into()
                .unwrap_or(u64::MAX);
            let messages = router.tick(now_ms);
            drain_log(&mut router);
            on_tick(now_ms);
            next_tick = now + TICK_INTERVAL;
            if !messages.is_empty() && !sink(CoreEvent::Deliver(messages)) {
                break;
            }
            if router.quit_requested() {
                let _ = sink(CoreEvent::Quit);
                break;
            }
        }
    }
}
