# Architecture

## Overview

Banana is one process. Its main window shows a web page served from memory. Opening the mini player moves the same page into a compact native window. Closing that window brings the main window back; on Windows a close request for the hidden main window, which only another program can send, ends Banana. Everything else is Rust: a router that owns the play queue, an audio engine for local files, a library scanner and the Windows integration (tray, taskbar, media keys, start at sign in).

The page never touches files, the network or the audio device. It sends small JSON commands to the app and redraws from what the app sends back.

```mermaid
flowchart LR
    page["Interface<br/>ui/ (WebView2 or WKWebView)"]
    shell["Desktop shell<br/>banana-desktop"]
    router["Router<br/>banana-host"]
    core["Session and queue<br/>banana-core"]
    audio["Audio engine<br/>banana-audio"]
    library["Library scanner<br/>banana-library"]
    sc["SoundCloud widget<br/>isolated window"]
    apple["Apple Music helper<br/>apps/apple-player"]

    page <-->|JSON messages| shell
    shell <--> router
    router --> core
    router --> audio
    shell --> library
    shell <--> sc
    shell -.-> apple
```

Two more pieces sit beside the main path. SoundCloud links play in a separate, low-privilege web view. It closes after ten idle minutes and reopens for the next song or playlist. A paused song, a crossfade, a song loaded ahead or a playlist still loading keeps it open. A playlist link is read in that view first (`crates/banana-host/src/soundcloud/playlist.rs`), then queued as one entry for each song, each credited to its own uploader before it can play. The Apple Music helper is a separate Electron process. Its two gates are on, and it starts when the helper is installed next to Banana (see [apple-music.md](apple-music.md)).

## Crates

The workspace has 14 crates under `crates/`. Arrows point from a crate to the crates it uses.

```mermaid
flowchart TD
    desktop[banana-desktop] --> host[banana-host]
    desktop --> audio[banana-audio]
    desktop --> library[banana-library]
    desktop --> apple[banana-apple]
    desktop --> win32[banana-win32]
    desktop --> store[banana-store]
    desktop --> addon[banana-addon]
    host --> ipc[banana-ipc]
    ipc --> addon
    addon --> core
    host --> core[banana-core]
    host --> playback[banana-playback]
    audio --> playback
    ipc --> core
    playback --> core
```

The chart leaves out smaller edges, such as the crates that use `banana-core` directly, `banana-api`, `banana-auth` and `banana-os`.

| Crate | Role |
|---|---|
| `banana-desktop` | The `banana` binary: window, event loop, the core thread, tray, taskbar, media controls, the local library runtime, the theme gallery on Windows and macOS, and the Apple side |
| `banana-host` | The `Router`. It decodes page messages, owns the session and returns outbound messages. It does no I/O, so tests drive it directly |
| `banana-ipc` | The message types shared by the page and the app, their size limits and the script injected into the page |
| `banana-core` | The session: queue, history, shuffle, repeat, undo, player commands and reports, sound settings |
| `banana-playback` | The `PlaybackEngine` trait and a virtual-time fake engine |
| `banana-audio` | The native engine: decoding, output, equalizer, loudness and crossfade |
| `banana-library` | Folder scanning, tag, cover and lyrics reading, the scan cache |
| `banana-api` | Apple catalog JSON parsing and SoundCloud oEmbed |
| `banana-apple` | Starts and supervises the Apple helper process and speaks its protocol |
| `banana-addon` | Optional add-ons: manifest checks, finding them, which are on, their stdio protocol, track checks, the official list and the checks on its signed releases |
| `banana-auth` | Keeps developer and user tokens apart, credential storage |
| `banana-store` | Preferences, resume state and the in-memory search index |
| `banana-os` | Contracts for media controls, single instance and the tray, the window themes and redacted diagnostics |
| `banana-win32` | Windows and macOS calls that need `unsafe`, each with a safety comment |

`crates/banana-core/src/ids.rs`, `track.rs`, `account.rs` and `secret.rs` are marked `FROZEN SHARED CONTRACT`. Every crate builds on them, so they change only in a pull request of their own.

## The web UI

The interface is plain ES modules, CSS and two web fonts in `ui/`, with no framework and no bundler. `crates/banana-desktop/build.rs` embeds each file into the binary at build time, and the shell serves them under a strict Content Security Policy: scripts, styles, images and fonts from the app only, and no network access from the page. See [ui.md](ui.md).

The page also runs without the app. When `window.banana` is missing, `ui/js/host/preview.js` plays the built-in demo songs silently, which is how the interface tests and browser previews work.

## The host and IPC

Three kinds of thread do the work:

- **The window thread** runs the tao event loop and the web view. It passes page messages on and runs the scripts that deliver replies.
- **The core thread** (`crates/banana-desktop/src/core_thread.rs`) owns the `Router`. Only this thread changes the queue, so the router needs no locks.
- **Worker threads** do the slow parts: the library scanner, the folder watcher, the audio decoder and output, and the Apple worker. They report back to the core thread through channels.

The window thread also checks every two seconds that the page still answers (`Probe` in `crates/banana-desktop/src/bridge.rs`). WebView2 slows a page down while its window is covered or minimized, so the check is patient. It rebuilds the web view only when the page has not answered for 30 seconds (two minutes while the window is minimized or in the tray), when a load has not finished in time, or when WebView2 reports that the page's process ended. After three rebuilds in ten minutes the next one waits, and the music keeps playing meanwhile. Banana quits only if no new web view can be built at all. The window stays hidden until the page has loaded. If that takes longer than 45 seconds, Banana asks whether to close or keep waiting (`crates/banana-desktop/src/start_watch.rs`). Each start step, slow answer, rebuild and process failure is written to `%LOCALAPPDATA%\Banana\logs\webview.log`, which starts over at 256 KB and keeps the older part in `webview.old.log`.

While the window is minimized or in the tray, nobody sees the page and it draws nothing. Banana then asks WebView2 to use less memory and holds back every `position` (`UnseenPage` in `crates/banana-desktop/src/bridge.rs`). The page gets the last one, with its age, as soon as the window is back. All other messages go out as always.

On macOS, `crates/banana-desktop/src/mac.rs` has the event loop instead of `main.rs`, and the page runs in a WKWebView. The page itself, the router, the core thread and the audio engine are the same. The same `Probe` watches the page, and a new one is made for the same three reasons. When the page is late at the start, the window shows without it instead of asking. With **Keep playing when closed** on, closing the window hides it, skips page checks while it is hidden, and lets the music play on. A click on Banana in the Dock brings the window back. With the setting off, closing the window takes the same shutdown path as Cmd+Q. `tray.rs` puts the menu of the Windows tray behind an icon in the menu bar, and `mac_dock_menu.rs` puts the buttons of the Windows taskbar in the menu of the Dock. The log is in `~/Library/Application Support/Banana/logs`. The mini player's window is in `mac_mini.rs`. SoundCloud's player is a second WKWebView in a window that never shows (`soundcloud.rs` and `mac_soundcloud.rs`), and the sign-in to it has a window of its own (`mac_soundcloud_signin.rs`). For opening at login, `mac_login.rs` supplies the core's startup control before the page opens. The choice is recorded in a per-user LaunchAgent. On a Mac the release checker asks GitHub whether a newer release also has a Mac disk image, before showing a notice. In the app's build, `mac.rs` also adds the scripts for a Banana account and for Mash to the page. The account's key is in a file that only the listener's macOS user can open (`mac_secret.rs`). The file is in a folder of its own, `account-key`, which `account/own_folder.rs` closes to other users and has Time Machine leave out. When the folder can't be closed, nobody can sign in, but the keys that wait to be cancelled are still kept there. `mac.rs` starts nothing of what [a Mac doesn't have yet](../FEATURES.md#not-on-a-mac-yet), such as Soloist. It starts the Apple Music helper when the Mac app is built with it.

The router has two modes. Demo mode plays fixed demo songs through the fake engine. Local mode plays the scanned library through the native engine. With no music folders, Banana starts in Demo mode.

Messages between the page and the app are JSON envelopes with a version, an id, a sender and an operation name. Both directions are checked against fixed lists and size limits. See [ipc.md](ipc.md).

## Add-ons

Optional providers that Banana does not ship, such as an unofficial SoundCloud search, can be installed as add-ons: a folder under `%LOCALAPPDATA%\Banana\addons\`. The official ones can be installed from Settings, which downloads a signed release on a thread of its own (`addons/install.rs`); this is the only time Banana fetches add-on files, and only when the user asks. Each add-on is off until the user turns it on, and runs as its own process in an AppContainer, or on a Mac in a sandbox of macOS, that can reach the internet but not the user's files. The supervisor in `crates/banana-desktop/src/addons.rs` runs on the core thread and talks to each process over a small framed protocol. With no add-on installed nothing starts. See [addons.md](addons.md).

## The Apple Music helper

`apps/apple-player/` is a hidden castLabs Electron app that runs Apple's MusicKit JS, because Apple Music playback needs Widevine in a browser engine. Banana would start it as a child process and talk to it in newline-delimited JSON over stdin and stdout. `banana-apple` supervises the process, and `crates/banana-desktop/src/apple/` holds the worker that turns router requests into helper commands.

When both gates are on and the helper is found next to Banana's program on Windows or in `Contents/Helpers` on a Mac, it starts at startup if somebody may be signed in to Apple Music, and otherwise at the first Sign in. See [apple-music.md](apple-music.md).

## How a command flows

Pressing play on a local song:

```mermaid
sequenceDiagram
    participant V as View (ui/js)
    participant B as bridge.js
    participant S as Shell (main.rs, bridge.rs)
    participant C as Core thread
    participant R as Router
    participant E as Native engine
    V->>B: window.banana.playNow(payload)
    B->>S: window.ipc.postMessage(envelope)
    S->>S: check origin, size and rate
    S->>C: frame
    C->>R: Router::handle
    R->>E: PlayerCommand
    E-->>R: PlayerReport
    R-->>C: Outbound messages
    C-->>S: reply script
    S-->>V: window.__bananaReceive(message)
```

1. A view calls a function from `ui/js/host.js`, which calls the matching method on `window.banana`.
2. `crates/banana-ipc/src/bridge.js`, injected before the page loads, wraps the payload in an envelope and posts it.
3. `crates/banana-desktop/src/bridge.rs` checks that the message comes from the page's origin, fits the size limit and passes the rate limit, then queues it for the core thread.
4. `Router::handle` in `crates/banana-host/src/lib.rs` decodes it, updates the session and sends player commands to the engine.
5. The engine plays the file and reports progress. The router turns reports and session changes into outbound messages.
6. The shell runs `window.__bananaReceive(...)` in the page, and `host.js` updates its state and redraws.
