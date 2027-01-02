# Contributing to Banana

Banana is a music player with a Rust desktop shell and a plain HTML, CSS and JavaScript interface. It is for Windows and for Macs with Apple silicon, where [some things differ](FEATURES.md#on-a-mac). This page covers setup, building, the checks every change must pass and how pull requests work. For how the pieces fit together, read [docs/architecture.md](docs/architecture.md).

## Setup

Banana builds and runs on Windows and macOS. On other systems the desktop binary exits with a message. CI runs on `windows-latest` and `macos-15`.

On Windows you need:

- **Rust** through [rustup](https://rustup.rs/) with the MSVC toolchain. `rust-toolchain.toml` pins Rust 1.97.1 with `clippy` and `rustfmt`, and rustup installs it on first use. The MSVC toolchain needs the Visual Studio C++ build tools and a Windows SDK, which also provides the resource compiler that embeds the app icons. Banana builds libopus with CMake. The C++ workload in the Visual Studio installer includes it. The build finds that copy by itself when the full Visual Studio is installed. With only the Build Tools, put `cmake.exe` on your `PATH`.
- **Node.js 22.** CI uses 22.23.4. The root `package.json` has no dependencies, so `npm test` works without an install.
- **The Microsoft Edge WebView2 runtime**, which the window uses to show the interface.

On a Mac you need:

- **Rust** through rustup, in the same pinned version, and **Node.js 22**.
- **Apple's Command Line Tools** (`xcode-select --install`). They are enough without Xcode.
- **CMake** on your `PATH`, for libopus.

There the window shows the interface in WebKit, which is part of macOS. [docs/macos-app.md](docs/macos-app.md) says how to make `Banana.app`.

Apple Music uses the packaged helper when the [Windows installer](docs/windows-installer.md) put it next to Banana's program, or when [Banana.app](docs/macos-app.md#the-apple-music-helper) was packaged with it. Working on the helper, or running a debug build with the `apple-dev` feature, needs its own setup that downloads a pinned castLabs Electron build. See [docs/apple-music.md](docs/apple-music.md).

## Build and run

```
cargo run -p banana-desktop                      # debug build, starts Banana
cargo build -p banana-desktop --release          # target/release/banana.exe, or banana on a Mac
```

The binary is called `banana`. A second binary, `banana-musickit-token`, stores an Apple Music developer token from stdin in Windows Credential Manager, or on a Mac in Banana's data folder (`cargo run -p banana-desktop --bin banana-musickit-token`).

Banana keeps its settings and library files in `%LOCALAPPDATA%\Banana`, on a Mac in `~/Library/Application Support/Banana`. Without music folders it starts in Demo mode with built-in sample songs and a silent fake player. Add a folder in Settings to switch to your own files.

The interface in `ui/` has no build step. `crates/banana-desktop/build.rs` embeds every file under `ui/` into the binary, so a change to the interface needs a rebuild of the app to show up.

Banana refuses to start while any environment variable starting with `WEBVIEW2_` is set, and it names the variable in its error.

Two Cargo features exist for debug builds only, and a release build with either one fails to compile:

- `cdp-test` is for scripted runs of the real window. It allows `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` (for example a remote debugging port), `BANANA_DATA_DIR` for a separate data folder and `BANANA_TEST_PICK_FOLDER` to answer the folder picker. On macOS its window also opens without taking the focus, and its icon is in the menu bar only when `BANANA_TEST_MENU_BAR_ICON` is set. `BANANA_TEST_SCRIPT`, on macOS only, names a JavaScript file to run in the page once it has loaded: Banana prints the text that the file leaves in `window.__bananaTestResult` and closes with exit code 0 if it starts with `ok`, 20 if it does not, or 21 if there is none after 60 seconds. `BANANA_TEST_MEDIA_KEYS`, also on macOS only, lets such a build show its song in Control Center and take the media keys. CI uses neither.
- `apple-dev` lets a debug build find a development copy of the Apple helper.

Three more are in every public build: the installer and the Mac app are built with `--features accounts,listen-together,listen-apple` (`tools/windows/package.ps1`, `tools/macos/package.sh`). `accounts` is the Banana account with Friends, `listen-together` is Listen together, and `listen-apple` adds Apple Music songs to it. A plain `cargo build` leaves them out; add the same `--features` to try them.

## Tests and checks

CI runs these on every pull request. Run them before you ask for review:

```
npm test
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
git diff --check
```

- `npm test` runs the interface tests in `tests/ui/` and the Apple helper tests in `apps/apple-player/test/` with Node's built-in test runner. One helper test is skipped when the Electron build is not downloaded.
- To run one Rust crate or module: `cargo test --locked -p banana-host`, or `cargo test --locked -p banana-desktop --lib apple::worker::tests`.
- Workspace lints deny `dbg!`, `println!` and `eprintln!`. The few exceptions, such as `build.rs`, carry an explicit `#[allow]`. `unsafe` code is forbidden outside `banana-win32`.

Every behavior change comes with a test. Rust tests sit next to the code they test. A Rust test that needs Windows is marked `#[cfg_attr(not(windows), ignore = "the reason")]`, so the macOS job skips it. Interface tests import the page modules in Node with the browser stand-ins from `tests/ui/env.mjs`.

CI does not drive the native window or play through a real audio device, and nobody has run the Apple Music code against a live account. Try visual and audio changes in the running app.

## Pull requests

If a pull request adds, changes or removes something a listener can see or use, update [FEATURES.md](FEATURES.md) in that pull request. Keep entries alphabetical within each section. When an add-on release changes what listeners can do, update that add-on's subsection too. Skip this for fixes, refactors and tests that leave features unchanged.

1. Branch from the current `main`. Keep one concern per pull request.
2. Put file moves and splits in their own commits, apart from logic changes, so a reviewer can check the move separately.
3. Write commit subjects as a plain sentence in the imperative, for example "Move the Apple engine tests into modules by subject". Use the body to say why.
4. Open the pull request with what changed, why, and which checks you ran. Say what you could not test.
5. A pull request merges after a review approves its latest commit and CI passes. The branch must be up to date with `main`, so expect to merge `main` into it before the merge.

Do not force push a branch under review. Do not commit secrets, tokens or paths from your own machine: the repository is public.

Ask before you change the message format between the page and the app (see [docs/ipc.md](docs/ipc.md)), a file marked `FROZEN SHARED CONTRACT`, or the Apple gates, and before you add a dependency or a build step.

## Where things live

| Path | Contents |
|---|---|
| `crates/` | The Rust workspace: the desktop app, the router, playback, the library scanner and their contracts |
| `ui/` | The interface: `index.html`, `js/`, `styles/`, fonts and images |
| `tests/ui/` | Interface tests |
| `apps/apple-player/` | The Apple Music helper |
| `tools/windows/` | The script that builds the Windows installer |
| `tools/macos/` | The script that builds the macOS app |
| `tools/fixtures/` | The script that writes audio fixtures for the library tests |
| `docs/` | These developer docs, the product plan and the rights study |

[AGENTS.md](AGENTS.md) has a file-by-file map for each crate and interface folder. The guides in `docs/`:

- [Architecture](docs/architecture.md): the crates, the interface, the router and how they talk
- [Interface](docs/ui.md): the page's modules, styles and tests
- [Messages between the page and the app](docs/ipc.md)
- [Local playback](docs/local-playback.md): scanning, the audio engine and sound settings
- [Apple Music](docs/apple-music.md): the helper, the gates and covers
- [Windows installer](docs/windows-installer.md): building, signing and testing it
- [macOS app](docs/macos-app.md): building, signing and removing it
