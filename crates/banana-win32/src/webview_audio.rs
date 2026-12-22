//! Lets a WebView2 page list the output devices and play on a chosen one, without the microphone. WebView2 has no
//! permission kind for this, so the grant goes through its DevTools protocol, for one origin.

use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use windows::core::HSTRING;

/// Grants `speaker-selection`, and nothing else, to `origin` in the view's profile. It holds only in a profile that is
/// not InPrivate, and only while the browser process runs with the `SpeakerSelection` feature. `origin` is a fixed
/// origin of Banana's own, such as `https://name.localhost`.
#[allow(unsafe_code)]
pub fn allow_speaker_selection(view: &ICoreWebView2, origin: &str) -> windows::core::Result<()> {
    let parameters = format!(
        r#"{{"permission":{{"name":"speaker-selection"}},"setting":"granted","origin":"{origin}"}}"#
    );
    // A failure shows as a player that cannot find the device, which it reports.
    let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
    // SAFETY: `view` is a live WebView2 used on the thread that made it, and both strings outlive the call.
    unsafe {
        view.CallDevToolsProtocolMethod(
            &HSTRING::from("Browser.setPermission"),
            &HSTRING::from(parameters),
            &done,
        )
    }
}
