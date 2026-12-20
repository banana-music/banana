<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banana-full-yellow.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/banana-full-black.svg" />
    <img src="docs/assets/banana-full-black.svg" alt="Banana" width="120" />
  </picture>

  <h1>Banana</h1>

  <p><strong>A fast Windows music player for the music you already own.</strong></p>

  <p>
    <a href="https://github.com/banana-music/banana/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/banana-music/banana/ci.yml?branch=main&style=flat-square&label=build&color=FFD23F&labelColor=1A1813" alt="Build status" /></a>
    <a href="#get-banana"><img src="https://img.shields.io/badge/platform-Windows-1A1813?style=flat-square&labelColor=333333" alt="Platform: Windows" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-1A1813?style=flat-square&labelColor=333333" alt="License: Apache-2.0" /></a>
  </p>

  <p>
    <a href="#what-it-does">What it does</a> ·
    <a href="#get-banana">Get Banana</a> ·
    <a href="#for-developers">For developers</a>
  </p>
</div>

## What it does

Point Banana at your music folders and start listening. It runs on Windows with a Rust audio engine and a lightweight web interface.

- Plays FLAC, ALAC, WAV, AIFF, MP3, AAC, and Ogg Vorbis files straight from your folders.
- Keeps your queue, Up next list, shuffle, repeat, autoplay, playlists, and sleep timer in one place.
- Includes a 10-band equalizer, loudness normalization, optional WASAPI exclusive mode, and sample rate, bit depth, and resampler controls.
- Stays out of your way with dark and light themes, album-art accent colors, adjustable zoom, keyboard shortcuts, media keys, tray playback, and optional startup launch.
- Watches saved music folders for changes when you turn that setting on, and lets you choose embedded cover art over folder images.
- Plays public SoundCloud links through SoundCloud's embedded player with credit and a link back to the track.

Apple Music code is in the repo, but it is switched off in every build right now. Local playback works today.

## Get Banana

Banana runs on Windows only. There are no published installers or releases yet, so you need to build it from source for now.

You need Git, Rust (this repo pins `1.97.1` in `rust-toolchain.toml`), Node.js 22 if you want to run the UI tests, and the Microsoft Edge WebView2 Runtime (already installed on most Windows 10 and 11 PCs).

```powershell
git clone https://github.com/banana-music/banana.git
cd banana
cargo run -p banana-desktop
```

## For developers

Banana pairs a Rust desktop host with a plain JavaScript web UI. Start with the guide that matches what you are changing:

| Guide | What it covers |
| --- | --- |
| [CONTRIBUTING.md](CONTRIBUTING.md) | [Setup](CONTRIBUTING.md#setup), [Build and run](CONTRIBUTING.md#build-and-run), [Tests and checks](CONTRIBUTING.md#tests-and-checks), [Pull requests](CONTRIBUTING.md#pull-requests), and [Where things live](CONTRIBUTING.md#where-things-live) |
| [AGENTS.md](AGENTS.md) | [Commands](AGENTS.md#commands), [Map](AGENTS.md#map), [How a click becomes sound](AGENTS.md#how-a-click-becomes-sound), [Rules](AGENTS.md#rules), and [Traps](AGENTS.md#traps) |
| [Architecture](docs/architecture.md) | [Overview](docs/architecture.md#overview), [Crates](docs/architecture.md#crates), [The web UI](docs/architecture.md#the-web-ui), [The host and IPC](docs/architecture.md#the-host-and-ipc), [The Apple Music helper](docs/architecture.md#the-apple-music-helper), and [How a command flows](docs/architecture.md#how-a-command-flows) |
| [UI guide](docs/ui.md) | [Layout](docs/ui.md#layout), [Talking to the host](docs/ui.md#talking-to-the-host), [Styles and the CSP](docs/ui.md#styles-and-the-csp), and [UI tests](docs/ui.md#ui-tests) |
| [IPC protocol](docs/ipc.md) | [Messages](docs/ipc.md#messages), [Limits](docs/ipc.md#limits), and [Adding a command](docs/ipc.md#adding-a-command) |
| [Local playback](docs/local-playback.md) | [Library scanning](docs/local-playback.md#library-scanning), [Playback engine](docs/local-playback.md#playback-engine), and [Sound settings](docs/local-playback.md#sound-settings) |
| [Apple Music](docs/apple-music.md) | [Status](docs/apple-music.md#status), [The helper](docs/apple-music.md#the-helper), [The gates](docs/apple-music.md#the-gates), and [Covers](docs/apple-music.md#covers) |

Quick checks from the repo root:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
npm test
```

## License

Banana is licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE) for the full text.
