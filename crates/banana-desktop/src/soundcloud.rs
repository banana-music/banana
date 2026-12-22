//! Low privilege transport for the isolated SoundCloud player document.

use banana_api::soundcloud::Permalink;
use serde::{Deserialize, Serialize};

#[cfg(any(windows, test))]
mod state;

#[cfg(windows)]
mod transport;
#[cfg(windows)]
pub use transport::{Player, WidgetTransport};

pub const PLAYER_CSP: &str = "default-src 'none'; script-src https://w.soundcloud.com/player/api.js; frame-src https://w.soundcloud.com/player/; style-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";
#[cfg(any(windows, test))]
const PLAYER_SCRIPT: &str = include_str!("../assets/soundcloud/player.js");
#[cfg(any(windows, test))]
const PLAYER_ORIGIN: &str = "banana-soundcloud://localhost";
const PLAYER_URL: &str = "https://banana-soundcloud.localhost/";
pub const MAX_TIME_MS: u32 = 7 * 24 * 60 * 60 * 1000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WidgetCommand {
    Load {
        load_id: u32,
        permalink: Permalink,
        volume: u8,
    },
    Play,
    Pause,
    Seek {
        position_ms: u32,
    },
    Volume {
        percent: u8,
    },
    /// Asks the player for an [`WidgetEvent::Alive`].
    Check,
    Clear,
}

impl WidgetCommand {
    #[cfg(any(windows, test))]
    fn script(&self) -> Result<String, serde_json::Error> {
        // Only a fixed local function call is executable. All parameters are
        // serialized from typed values, and Permalink only admits ASCII slugs.
        let data = serde_json::to_string(self)?;
        Ok(format!(
            "if (location.href === '{PLAYER_URL}') window.__bananaSoundCloudCommand?.({data});"
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WidgetError {
    WidgetUnavailable,
    WidgetTimeout,
    WidgetError,
    IncompletePlayback,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum WidgetEvent {
    BridgeReady {},
    Ready {
        load_id: u32,
    },
    Play {
        load_id: u32,
    },
    Pause {
        load_id: u32,
    },
    Finish {
        load_id: u32,
    },
    Progress {
        load_id: u32,
        position_ms: u32,
    },
    Duration {
        load_id: u32,
        duration_ms: u32,
    },
    Error {
        load_id: u32,
        reason: WidgetError,
    },
    /// The player answered [`WidgetCommand::Check`]: it works and is not paused, also when the song waits for the network.
    Alive {
        load_id: u32,
    },
    /// The sound playing now inside a playlist, for its credit. Text is
    /// literal and sanitized again into `PlainText` before it leaves the shell.
    Sound {
        load_id: u32,
        title: String,
        uploader: String,
        /// A link that is not a canonical public permalink (a private sound,
        /// for example) becomes `None`: the credit then links to the playlist.
        #[serde(deserialize_with = "public_permalink")]
        permalink: Option<Permalink>,
    },
}

/// What a widget view tells the shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WidgetSignal {
    Event(WidgetEvent),
    /// A process the player needs ended, so it says nothing more. Carries the name for the log.
    Lost(String),
}

fn public_permalink<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Permalink>, D::Error> {
    let link = Option::<String>::deserialize(deserializer)?;
    Ok(link.and_then(|link| Permalink::parse(&link).ok()))
}

/// Control events are small. Only a sound credit carries text.
const MAX_EVENT_BYTES: usize = 256;
const MAX_SOUND_EVENT_BYTES: usize = 2048;
const MAX_CREDIT_BYTES: usize = 512;

impl WidgetEvent {
    pub fn load_id(&self) -> Option<u32> {
        match *self {
            Self::BridgeReady {} => None,
            Self::Ready { load_id }
            | Self::Play { load_id }
            | Self::Pause { load_id }
            | Self::Finish { load_id }
            | Self::Progress { load_id, .. }
            | Self::Duration { load_id, .. }
            | Self::Error { load_id, .. }
            | Self::Alive { load_id }
            | Self::Sound { load_id, .. } => Some(load_id),
        }
    }

    pub fn decode(source: &str, body: &str) -> Option<Self> {
        if source != PLAYER_URL || body.len() > MAX_SOUND_EVENT_BYTES {
            return None;
        }
        let event = serde_json::from_str::<Self>(body).ok()?;
        let credit = |text: &str| {
            text.len() <= MAX_CREDIT_BYTES
                && !banana_core::track::PlainText::sanitize(text)
                    .as_str()
                    .is_empty()
        };
        match &event {
            Self::Sound {
                title, uploader, ..
            } if !credit(title) || !credit(uploader) => return None,
            Self::Sound { .. } => {}
            _ if body.len() > MAX_EVENT_BYTES => return None,
            Self::Duration { duration_ms, .. } if *duration_ms > MAX_TIME_MS => return None,
            Self::Progress { position_ms, .. } if *position_ms > MAX_TIME_MS => return None,
            _ => {}
        }
        (event.load_id() != Some(0)).then_some(event)
    }
}

#[cfg(any(windows, test))]
fn asset(method: &str, url: &str) -> Option<(&'static str, &'static [u8])> {
    if method != "GET" {
        return None;
    }
    match url.strip_prefix(PLAYER_ORIGIN)? {
        "/" => Some((
            "text/html; charset=utf-8",
            include_bytes!("../assets/soundcloud/player.html"),
        )),
        "/player.css" => Some((
            "text/css; charset=utf-8",
            include_bytes!("../assets/soundcloud/player.css"),
        )),
        _ => None,
    }
}

#[cfg(windows)]
pub mod windows {
    use super::state::BridgeState;
    use banana_win32::webview_failure::{WebViewFailure, on_process_failed};
    use std::{
        borrow::Cow,
        cell::{Cell, RefCell},
        path::Path,
        rc::Rc,
        time::{Duration, Instant},
    };
    use tao::{
        event_loop::EventLoopWindowTarget,
        window::{Window, WindowBuilder},
    };
    use wry::{
        NewWindowResponse, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows,
        WebViewExtWindows as _,
    };

    use super::{
        PLAYER_CSP, PLAYER_SCRIPT, PLAYER_URL, WidgetCommand, WidgetEvent, WidgetSignal, asset,
    };

    pub struct WidgetView {
        webview: WebView,
        _context: WebContext,
        _window: Window,
        state: Rc<RefCell<BridgeState>>,
    }

    impl std::fmt::Debug for WidgetView {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("WidgetView").finish_non_exhaustive()
        }
    }

    impl WidgetView {
        pub fn new<T>(
            target: &EventLoopWindowTarget<T>,
            app_data: &Path,
            deliver: impl Fn(WidgetSignal) + 'static,
        ) -> Result<Self, WidgetViewError> {
            let deliver = Rc::new(deliver);
            let lost = Rc::clone(&deliver);
            let profile = app_data.join("WebView2").join("soundcloud");
            std::fs::create_dir_all(&profile).map_err(|_| WidgetViewError::Profile)?;
            let window = WindowBuilder::new()
                .with_title("Banana SoundCloud player")
                .with_visible(false)
                .build(target)
                .map_err(|_| WidgetViewError::Window)?;
            let mut context = WebContext::new(Some(profile));
            let state = Rc::new(RefCell::new(BridgeState::default()));
            let receive_state = Rc::clone(&state);
            let rate = Cell::new((Instant::now(), 0u8));
            let webview = WebViewBuilder::new_with_web_context(&mut context)
                .with_incognito(true)
                .with_autoplay(true)
                .with_devtools(false)
                .with_browser_accelerator_keys(false)
                .with_default_context_menus(false)
                .with_download_started_handler(|_, _| false)
                .with_additional_browser_args(format!(
                    "--autoplay-policy=no-user-gesture-required --disable-features={}",
                    banana_os::CHROMIUM_DISABLE_MEDIA_FEATURES
                ))
                .with_https_scheme(true)
                .with_custom_protocol("banana-soundcloud".into(), |_, request| {
                    let route = asset(request.method().as_str(), &request.uri().to_string());
                    let (status, mime, bytes) = route
                        .map_or((404, "text/plain", &[][..]), |(mime, bytes)| {
                            (200, mime, bytes)
                        });
                    wry::http::Response::builder()
                        .status(status)
                        .header("Content-Type", mime)
                        .header("Content-Security-Policy", PLAYER_CSP)
                        .header("Cache-Control", "no-store")
                        .header("X-Content-Type-Options", "nosniff")
                        .header(
                            "Permissions-Policy",
                            "camera=(), microphone=(), geolocation=(), display-capture=()",
                        )
                        .body(Cow::Borrowed(bytes))
                        .expect("static widget response")
                })
                // Only top-level navigation is accepted here. The frame policy
                // in PLAYER_CSP controls the third-party embed.
                .with_navigation_handler(|url| url == PLAYER_URL)
                .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
                .with_ipc_handler(move |request| {
                    if let Some(event) =
                        WidgetEvent::decode(&request.uri().to_string(), request.body())
                    {
                        let (start, count) = rate.get();
                        let now = Instant::now();
                        let (start, count) = if now.duration_since(start) >= Duration::from_secs(1)
                        {
                            (now, 0)
                        } else {
                            (start, count)
                        };
                        if count >= 40 {
                            return;
                        }
                        rate.set((start, count + 1));
                        if receive_state.borrow_mut().admits_event(&event) {
                            deliver(WidgetSignal::Event(event));
                        }
                    }
                })
                // WebView2 also injects initialization scripts into subframes.
                // The adapter's exact location guard limits it to the local page.
                .with_initialization_script(PLAYER_SCRIPT)
                .with_url(format!("{}/", super::PLAYER_ORIGIN))
                .build(&window)
                .map_err(|_| WidgetViewError::WebView)?;
            // Without the hook the transport still notices a player that went quiet, only later.
            let _ = on_process_failed(&webview.webview(), move |failure, _| {
                // The embed runs in a frame, often with a process of its own. WebView2 names only frames that are
                // directly in this page, and PLAYER_CSP allows no other than the embed, so this is always the song.
                if failure.page_lost() || failure == WebViewFailure::FrameExited {
                    lost(WidgetSignal::Lost(failure.name()));
                }
            });

            Ok(Self {
                webview,
                _context: context,
                _window: window,
                state,
            })
        }

        /// Send after BridgeReady arrives on the shell event loop.
        pub fn send(&self, command: &WidgetCommand) -> Result<(), WidgetViewError> {
            if !self.webview.url().is_ok_and(|url| url == PLAYER_URL) {
                return Err(WidgetViewError::Delivery);
            }
            if !self.state.borrow().admits_command(command) {
                return Err(WidgetViewError::Delivery);
            }
            let script = command.script().map_err(|_| WidgetViewError::Delivery)?;
            self.webview
                .evaluate_script(&script)
                .map_err(|_| WidgetViewError::Delivery)?;
            self.state.borrow_mut().sent(command);
            Ok(())
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum WidgetViewError {
        Profile,
        Window,
        WebView,
        Delivery,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_get_assets_are_served() {
        assert!(asset("GET", &format!("{PLAYER_ORIGIN}/")).is_some());
        assert!(asset("GET", &format!("{PLAYER_ORIGIN}/player.css")).is_some());
        for path in [
            "/?query",
            "/player.js",
            "/../player.css",
            "/player.css?x",
            ".evil.test/",
        ] {
            assert!(asset("GET", &format!("{PLAYER_ORIGIN}{path}")).is_none());
        }
        assert!(asset("POST", &format!("{PLAYER_ORIGIN}/")).is_none());
        assert_eq!(
            PLAYER_CSP,
            "default-src 'none'; script-src https://w.soundcloud.com/player/api.js; frame-src https://w.soundcloud.com/player/; style-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
        );
        assert!(PLAYER_SCRIPT.contains(PLAYER_URL));
    }

    #[test]
    fn player_event_requires_exact_source_and_bounded_strict_json() {
        let ready = r#"{"type":"ready","loadId":1}"#;
        assert_eq!(
            WidgetEvent::decode(PLAYER_URL, ready),
            Some(WidgetEvent::Ready { load_id: 1 })
        );
        assert_eq!(
            WidgetEvent::decode("https://w.soundcloud.com/player/", ready),
            None
        );
        for body in [
            r#"{"type":"bridgeReady","loadId":1}"#,
            r#"{"type":"ready","loadId":0}"#,
            r#"{"type":"progress","loadId":1,"positionMs":-1}"#,
            r#"{"type":"progress","loadId":1,"positionMs":604800001}"#,
            r#"{"type":"duration","loadId":1,"durationMs":"1000"}"#,
            r#"{"type":"duration","loadId":1,"durationMs":42,"data":"stray"}"#,
            r#"{"type":"progress","loadId":1,"positionMs":1,"positionMs":2}"#,
            r#"{"type":"openFile","loadId":1}"#,
            r#"{"type":"error","loadId":1,"reason":"<script>"}"#,
        ] {
            assert_eq!(WidgetEvent::decode(PLAYER_URL, body), None, "{body}");
        }
        assert_eq!(
            WidgetEvent::decode(PLAYER_URL, &format!("{ready}{}", " ".repeat(257))),
            None
        );
    }

    #[test]
    fn sound_credit_is_bounded_literal_text_with_a_canonical_link() {
        let sound = r#"{"type":"sound","loadId":3,"title":"<b>Song</b>","uploader":"Guest","permalink":"https://soundcloud.com/guest/song"}"#;
        assert_eq!(
            WidgetEvent::decode(PLAYER_URL, sound),
            Some(WidgetEvent::Sound {
                load_id: 3,
                title: "<b>Song</b>".into(),
                uploader: "Guest".into(),
                permalink: Some(Permalink::parse("https://soundcloud.com/guest/song").unwrap()),
            })
        );
        for link in [
            "null",
            "\"https://example.test/a/b\"",
            "\"https://soundcloud.com/a/b?secret_token=s\"",
            "\"https://soundcloud.com/discover/sets\"",
            "42",
        ] {
            let body = format!(
                r#"{{"type":"sound","loadId":3,"title":"Song","uploader":"Guest","permalink":{link}}}"#
            );
            let decoded = WidgetEvent::decode(PLAYER_URL, &body);
            if link == "42" {
                assert_eq!(decoded, None);
            } else {
                assert!(
                    matches!(
                        decoded,
                        Some(WidgetEvent::Sound {
                            permalink: None,
                            ..
                        })
                    ),
                    "{link}"
                );
            }
        }
        let long = "x".repeat(513);
        for body in [
            r#"{"type":"sound","loadId":3,"title":"Song","uploader":" ","permalink":null}"#.to_owned(),
            r#"{"type":"sound","loadId":3,"title":"","uploader":"Guest","permalink":null}"#.to_owned(),
            r#"{"type":"sound","loadId":3,"title":"Song","uploader":"Guest"}"#.to_owned(),
            r#"{"type":"sound","loadId":3,"title":"Song","uploader":"Guest","permalink":null,"html":"x"}"#.to_owned(),
            r#"{"type":"sound","loadId":0,"title":"Song","uploader":"Guest","permalink":null}"#.to_owned(),
            format!(r#"{{"type":"sound","loadId":3,"title":"{long}","uploader":"Guest","permalink":null}}"#),
            format!(r#"{{"type":"ready","loadId":1,"pad":"{}"}}"#, " ".repeat(300)),
        ] {
            assert_eq!(WidgetEvent::decode(PLAYER_URL, &body), None, "{body}");
        }
    }

    #[test]
    fn typed_command_encodes_as_camel_case_json() {
        let command = WidgetCommand::Load {
            load_id: 7,
            permalink: Permalink::parse("https://soundcloud.com/artist/sets/list").unwrap(),
            volume: 0,
        };
        assert_eq!(
            serde_json::to_value(&command).unwrap(),
            serde_json::json!({
                "type": "load",
                "loadId": 7,
                "permalink": "https://soundcloud.com/artist/sets/list",
                "volume": 0,
            })
        );
        assert!(
            command
                .script()
                .unwrap()
                .contains("window.__bananaSoundCloudCommand?.(")
        );
    }
}
