use crate::core_thread::{CoreHandle, CoreMsg};
use banana_ipc::{
    IpcError, MAX_FRAME_BYTES, OpName, PROTOCOL_VERSION, RateLimiter, Reject, Sender, admit,
};
use serde::Deserialize;
use std::{
    collections::VecDeque,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    time::Instant,
};

const DELIVERY_URL: &str = "https://banana.localhost/";

pub fn is_delivery_url(url: &str) -> bool {
    url == DELIVERY_URL
}

pub fn guard_delivery_script(script: &str) -> String {
    format!(r#"if (window.location.href === "{DELIVERY_URL}") {{ {script} }}"#)
}

/// The local `windowTheme` payload: the page's current light/dark choice for the native window frame. It never goes
/// to the host. Only the exact UI envelope with one boolean `light` field is accepted; anything else is not local and
/// falls through to the normal IPC path.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct WindowThemeEnvelope {
    v: u16,
    id: u32,
    sender: Sender,
    op: OpName,
    payload: WindowThemePayload,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WindowThemePayload {
    light: bool,
}

/// Returns the requested light theme when `body` is a well-formed `windowTheme` frame from the UI; `None` for every
/// other message or a malformed one, which keeps its ordinary IPC handling.
pub fn window_theme(body: &str) -> Option<bool> {
    if body.len() > MAX_FRAME_BYTES || !body.contains("\"windowTheme\"") {
        return None;
    }
    let envelope: WindowThemeEnvelope = serde_json::from_str(body).ok()?;
    if envelope.v != PROTOCOL_VERSION
        || envelope.sender != Sender::Ui
        || envelope.op != OpName::WindowTheme
        || envelope.id == 0
    {
        return None;
    }
    Some(envelope.payload.light)
}

/// The local `windowMode` payload: the page's compact mini player on or off, and whether that window stays on top. Like
/// `windowTheme` it never goes to the host; only the exact UI envelope with the two booleans is accepted.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct WindowModeEnvelope {
    v: u16,
    id: u32,
    sender: Sender,
    op: OpName,
    payload: WindowModePayload,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct WindowModePayload {
    mini: bool,
    on_top: bool,
}

/// What the page asked of the native window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowMode {
    pub mini: bool,
    pub on_top: bool,
}

/// Returns the requested mode when `body` is a well-formed `windowMode` frame from the UI; `None` for every other message
/// or a malformed one, which keeps its ordinary IPC handling (and is refused there).
pub fn window_mode(body: &str) -> Option<WindowMode> {
    if body.len() > MAX_FRAME_BYTES || !body.contains("\"windowMode\"") {
        return None;
    }
    let envelope: WindowModeEnvelope = serde_json::from_str(body).ok()?;
    if envelope.v != PROTOCOL_VERSION
        || envelope.sender != Sender::Ui
        || envelope.op != OpName::WindowMode
        || envelope.id == 0
    {
        return None;
    }
    Some(WindowMode {
        mini: envelope.payload.mini,
        on_top: envelope.payload.on_top,
    })
}

/// A message the page sends to the native window itself; it never reaches the core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalFrame {
    Theme(bool),
    Window(WindowMode),
}

/// The local message in `body`, if it is one.
pub fn local_frame(body: &str) -> Option<LocalFrame> {
    window_theme(body)
        .map(LocalFrame::Theme)
        .or_else(|| window_mode(body).map(LocalFrame::Window))
}

#[derive(Debug, Default)]
struct Admission {
    limiter: RateLimiter,
    origin_drops: u64,
    rate_drops: u64,
}

#[derive(Debug)]
pub struct IpcBridge {
    clock: Instant,
    admission: Mutex<Admission>,
}

impl IpcBridge {
    pub fn new() -> Self {
        Self {
            clock: Instant::now(),
            admission: Mutex::default(),
        }
    }

    pub fn receive(&self, source_uri: &str, body: &str, core: &CoreHandle) {
        self.receive_with(source_uri, body, core, |_| {});
    }

    /// Admits one UI frame exactly like [`IpcBridge::receive`], then routes a valid local `windowTheme` message to
    /// `on_theme` instead of the core thread; every other frame goes to the core unchanged.
    pub fn receive_with<F: FnOnce(bool)>(
        &self,
        source_uri: &str,
        body: &str,
        core: &CoreHandle,
        on_theme: F,
    ) {
        self.receive_local(source_uri, body, core, |frame| {
            if let LocalFrame::Theme(light) = frame {
                on_theme(light);
            }
        });
    }

    /// Admits one UI frame exactly like [`IpcBridge::receive`], then routes a valid local frame (`windowTheme` or
    /// `windowMode`) to `on_local` instead of the core thread; every other frame goes to the core unchanged.
    pub fn receive_local<F: FnOnce(LocalFrame)>(
        &self,
        source_uri: &str,
        body: &str,
        core: &CoreHandle,
        on_local: F,
    ) {
        let now_ms = self
            .clock
            .elapsed()
            .as_millis()
            .try_into()
            .unwrap_or(u64::MAX);
        match self.admit_at(source_uri, body, now_ms) {
            Ok(frame) => {
                if let Some(local) = local_frame(body) {
                    on_local(local);
                } else {
                    let _ = core.send(frame);
                }
            }
            Err(Reject::TooLarge) => {
                let _ = core.send(CoreMsg::ReplyError(IpcError::TooLarge));
            }
            Err(Reject::Origin | Reject::Rate) => {}
        }
    }

    pub(crate) fn admit_at(
        &self,
        source_uri: &str,
        body: &str,
        now_ms: u64,
    ) -> Result<CoreMsg, Reject> {
        let mut state = self
            .admission
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        admit(source_uri, body, &mut state.limiter, now_ms)
            .map(|bytes| CoreMsg::Frame(Sender::Ui, bytes))
            .inspect_err(|reject| match reject {
                Reject::Origin => state.origin_drops = state.origin_drops.saturating_add(1),
                Reject::Rate => state.rate_drops = state.rate_drops.saturating_add(1),
                Reject::TooLarge => {}
            })
    }

    pub fn drop_counts(&self) -> (u64, u64) {
        let state = self
            .admission
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        (state.origin_drops, state.rate_drops)
    }
}

impl Default for IpcBridge {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug)]
pub struct ShellIds(AtomicU32);

impl ShellIds {
    pub fn next(&self) -> u32 {
        self.0
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| {
                Some(if id == u32::MAX { 1 } else { id + 1 })
            })
            .expect("counter always advances")
    }

    #[cfg(test)]
    pub(crate) fn seeded(id: u32) -> Self {
        Self(AtomicU32::new(id))
    }
}

impl Default for ShellIds {
    fn default() -> Self {
        Self(AtomicU32::new(1))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProbeAction {
    Send(u64),
    Rebuild { generation: u64, count: u64 },
    Fatal { count: u64 },
}

#[derive(Debug, Default)]
pub struct Probe {
    generation: u64,
    pending: bool,
    misses: u8,
    rebuilds: u64,
    recent_rebuilds: VecDeque<u64>,
    /// Start of the current generation's page load. `None` means no load is awaited.
    load_started: Option<u64>,
}

/// A page that has not finished loading after this long is rebuilt.
pub const PAGE_LOAD_DEADLINE_MS: u64 = 15_000;
/// The first load of the process gets a longer budget: a cold WebView2 profile
/// on a slow disk can take well over 15 s, and three short rebuilds inside a
/// minute would end in a fatal exit before the page ever appears.
pub const FIRST_LOAD_DEADLINE_MS: u64 = 60_000;

impl Probe {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Starts the page-load clock for the current generation. Call it after
    /// every webview build. Without it the load deadline stays off.
    pub fn expect_load(&mut self, now_ms: u64) {
        self.load_started = Some(now_ms);
    }

    /// Marks the page of `generation` as loaded. Older generations are ignored.
    pub fn page_loaded(&mut self, generation: u64) {
        if generation == self.generation {
            self.load_started = None;
        }
    }

    pub fn callback(&mut self, generation: u64) {
        if generation == self.generation {
            self.pending = false;
            self.misses = 0;
        }
    }

    pub fn deadline(&mut self, now_ms: u64) -> ProbeAction {
        let budget = if self.rebuilds == 0 {
            FIRST_LOAD_DEADLINE_MS
        } else {
            PAGE_LOAD_DEADLINE_MS
        };
        let load_expired = self
            .load_started
            .is_some_and(|at| now_ms.saturating_sub(at) >= budget);
        if self.pending {
            self.misses += 1;
        }
        if !load_expired && self.misses < 2 {
            self.pending = true;
            return ProbeAction::Send(self.generation);
        }

        self.pending = false;
        self.misses = 0;
        self.load_started = None;
        self.rebuilds += 1;
        while self
            .recent_rebuilds
            .front()
            .is_some_and(|&at| now_ms.saturating_sub(at) >= 60_000)
        {
            self.recent_rebuilds.pop_front();
        }
        self.recent_rebuilds.push_back(now_ms);
        if self.recent_rebuilds.len() >= 3 {
            return ProbeAction::Fatal {
                count: self.rebuilds,
            };
        }

        self.generation += 1;
        ProbeAction::Rebuild {
            generation: self.generation,
            count: self.rebuilds,
        }
    }
}
