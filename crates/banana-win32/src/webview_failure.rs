//! WebView2's own report that one of its processes failed (`ProcessFailed`). wry does not pass it on, so the
//! desktop shell hooks it here: a page whose process ended is rebuilt at once instead of after the probe's wait, and
//! every report goes to the log, so a real crash can be told apart from a page that was only slow.

use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE, ICoreWebView2,
    ICoreWebView2ProcessFailedEventArgs2,
};
use webview2_com::{ProcessFailedEventHandler, WindowCloseRequestedEventHandler};
use windows::core::Interface as _;

/// Which WebView2 process failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebViewFailure {
    /// The browser process ended: the whole web view is gone.
    BrowserExited,
    /// The page's own process ended (a crash, or Windows ended it).
    RenderExited,
    /// WebView2 found the page's process not responding to input.
    RenderUnresponsive,
    /// The process of a frame inside the page ended, such as the SoundCloud player.
    FrameExited,
    /// The GPU process ended; WebView2 starts it again by itself.
    GpuExited,
    /// Another helper process, by WebView2's number for it.
    Other(i32),
}

impl WebViewFailure {
    fn from_kind(kind: COREWEBVIEW2_PROCESS_FAILED_KIND) -> Self {
        match kind {
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => Self::BrowserExited,
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => Self::RenderExited,
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => {
                Self::RenderUnresponsive
            }
            COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED => Self::FrameExited,
            COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED => Self::GpuExited,
            other => Self::Other(other.0),
        }
    }

    /// The name written to the log.
    pub fn name(self) -> String {
        match self {
            Self::BrowserExited => "browser_exited".to_owned(),
            Self::RenderExited => "render_exited".to_owned(),
            Self::RenderUnresponsive => "render_unresponsive".to_owned(),
            Self::FrameExited => "frame_exited".to_owned(),
            Self::GpuExited => "gpu_exited".to_owned(),
            Self::Other(kind) => format!("other_{kind}"),
        }
    }

    /// True when the page itself is gone and only a new web view brings it back. An unresponsive page is left to the
    /// probe, which waits to see whether it answers again.
    pub fn page_lost(self) -> bool {
        matches!(self, Self::BrowserExited | Self::RenderExited)
    }
}

/// Calls `on_failed` on the window thread whenever WebView2 reports a failed process for `webview`, with the
/// process's exit code when WebView2 gives one. The hook lives as long as the web view.
#[allow(unsafe_code)]
pub fn on_process_failed(
    webview: &ICoreWebView2,
    on_failed: impl Fn(WebViewFailure, Option<i32>) + 'static,
) -> windows::core::Result<()> {
    let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        // SAFETY: `args` is the live event-args object WebView2 passed to this handler, and `kind` is a valid place
        // for the one value the call writes.
        unsafe { args.ProcessFailedKind(&mut kind)? };
        let exit_code = args
            .cast::<ICoreWebView2ProcessFailedEventArgs2>()
            .ok()
            .and_then(|args| {
                let mut code = 0;
                // SAFETY: `args` is the same live event-args object, cast to its second interface; `code` is a valid
                // place for the one value the call writes.
                unsafe { args.ExitCode(&mut code) }.ok().map(|()| code)
            });
        on_failed(WebViewFailure::from_kind(kind), exit_code);
        Ok(())
    }));
    let mut token = 0;
    // SAFETY: `webview` is a live ICoreWebView2 on this thread, `handler` is a COM object WebView2 keeps a reference
    // to, and `token` is a valid place for the registration number the call writes.
    unsafe { webview.add_ProcessFailed(&handler, &mut token) }
}

/// Calls `on_close` on the window thread when the page in `webview` calls `window.close()`, as a sign-in popup does
/// once it is done. wry also handles the event by destroying the web view's own container window; this lets the owner
/// hide its window and drop the web view too. The hook lives as long as the web view.
#[allow(unsafe_code)]
pub fn on_window_close_requested(
    webview: &ICoreWebView2,
    on_close: impl Fn() + 'static,
) -> windows::core::Result<()> {
    let handler = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
        on_close();
        Ok(())
    }));
    let mut token = 0;
    // SAFETY: as in `on_process_failed`: a live ICoreWebView2 on this thread, a COM handler WebView2 keeps a reference
    // to, and a valid place for the registration number.
    unsafe { webview.add_WindowCloseRequested(&handler, &mut token) }
}
