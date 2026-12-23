<h1 align="center">
  Banana - Simple just like the fruit!
</h1>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banana-hero-dark.png" />
  <img src="docs/assets/banana-hero-light.png" alt="Banana, one fast player for your music services and your own files, shown with Apple Music, Spotify, SoundCloud and your files. The app plays an album, with the 10-band equalizer open." width="100%" />
</picture>

<p align="center">
  <a href="https://github.com/banana-music/banana/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/banana-music/banana/ci.yml?branch=main&style=flat-square&label=build&labelColor=1A1813" alt="Build status" /></a>
  <img src="https://img.shields.io/badge/platform-Windows-FFD23F?style=flat-square&labelColor=1A1813" alt="Platform: Windows" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-FFD23F?style=flat-square&labelColor=1A1813" alt="License: Apache-2.0" /></a>
</p>


Banana brings your own music files and SoundCloud links into one fast Windows player. It plays your music folders through a Rust audio engine and plays public SoundCloud links through SoundCloud's embedded player. An optional, unofficial add-on from Settings adds SoundCloud search.

> [!NOTE]
> Banana is early. Your own files and public SoundCloud links work today. Apple Music is on in current builds and uses its helper when it is installed. Optional unofficial add-ons for SoundCloud and Spotify are listed in Settings. The Spotify add-on has no published release yet, so it can't be installed there, and it needs Premium.

## Features

- **Your files, as they are.** FLAC, ALAC, WAV, AIFF, MP3, AAC and Ogg Vorbis, played straight from your folders.
- **A queue that keeps up.** Up next, shuffle, repeat, autoplay, playlists and a sleep timer, all in one place.
- **Sound you can tune.** A 10-band equalizer, loudness normalization, optional WASAPI exclusive mode, and sample rate, bit depth and resampler controls.
- **Feels at home on Windows.** Dark and light themes, accent colors from the album art, zoom, keyboard shortcuts, media keys, tray playback and launch at startup.
- **A library that stays current.** Optionally watches your music folders for changes, and lets you prefer embedded cover art over folder images.
- **SoundCloud links.** Plays public SoundCloud links through SoundCloud's own embedded player, with credit and a link back to the track.

[See all Banana features](FEATURES.md)

## Get Banana

There are no releases yet, so for now you build Banana from source. It runs on Windows only.

**You need:**

- Git
- Rust. The repo pins `1.97.1` in `rust-toolchain.toml`, so `rustup` picks it up for you.
- Microsoft Edge WebView2 Runtime. It's already on most Windows 10 and 11 PCs.
- Node.js 22, only if you want to run the UI tests.

```powershell
git clone https://github.com/banana-music/banana.git
cd banana
cargo run -p banana-desktop
```

## For developers

Banana pairs a Rust desktop host with a plain JavaScript web UI.

- **[CONTRIBUTING.md](CONTRIBUTING.md):** setup, building, tests and pull requests. Start here.
- **[AGENTS.md](AGENTS.md):** commands, a map of the repo and the rules, for coding agents.
- **[Architecture](docs/architecture.md):** the crates, the web UI, the host and how a command flows.
- **[UI guide](docs/ui.md)**, **[IPC protocol](docs/ipc.md)**, **[Local playback](docs/local-playback.md)** and **[Apple Music](docs/apple-music.md)** for the details.

Run the same checks as CI from the repo root:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
npm test
```

## License

[Apache-2.0](LICENSE)

See [Terms of Service](TERMS.md) and [Privacy Policy](PRIVACY.md), which describe the main branch at their dates.

See the [advance notice of coming privacy changes](PRIVACY.md#coming-changes).
