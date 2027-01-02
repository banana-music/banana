<h1 align="center">
  Banana - Simple just like the fruit!
</h1>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banana-hero-dark.png" />
  <img src="docs/assets/banana-hero-light.png" alt="Banana, one fast player for your music services and your own files, shown with Apple Music, Spotify, SoundCloud and your files. The app plays an album, with the 10-band equalizer open." width="100%" />
</picture>

<p align="center">
  <a href="https://github.com/banana-music/banana/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/banana-music/banana/ci.yml?branch=main&style=flat-square&label=build&labelColor=1A1813" alt="Build status" /></a>
  <img src="https://img.shields.io/badge/platform-Windows%20and%20macOS-FFD23F?style=flat-square&labelColor=1A1813" alt="Platform: Windows and macOS" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-FFD23F?style=flat-square&labelColor=1A1813" alt="License: Apache-2.0" /></a>
</p>


Banana brings your own music files, Apple Music and SoundCloud links into one fast player for Windows and Mac. It plays your music folders through a Rust audio engine, Apple Music through Apple's MusicKit and public SoundCloud links through SoundCloud's embedded player. An optional, unofficial add-on from Settings adds SoundCloud search.

> [!NOTE]
> Banana is early, so expect rough edges. It plays your own files, public SoundCloud links, and Apple Music with your own subscription. Optional unofficial add-ons for SoundCloud and Spotify can be installed in Settings. You use them at your own risk, and the Spotify one needs Premium.

## Features

- **Your files, as they are.** FLAC, ALAC, WAV, AIFF, MP3, AAC, Ogg Vorbis and Opus, played straight from your folders.
- **A queue that keeps up.** Up next, shuffle, repeat, autoplay and playlists, all in one place.
- **Sound you can tune.** A 10-band equalizer, loudness normalization, optional exclusive mode, and sample rate, bit depth and resampler controls.
- **Feels at home on Windows and Mac.** Dark and light themes, accent colors from the album art, zoom, keyboard shortcuts, media keys, music that plays on with the window closed, and opening at login.
- **A library that stays current.** Optionally watches your music folders for changes, and lets you prefer embedded cover art over folder images.
- **SoundCloud links.** Plays public SoundCloud links through SoundCloud's own embedded player, with credit and a link back to the track.

[See all Banana features](FEATURES.md)

## Get Banana

### On Windows

Download `Banana-Setup-<version>.exe` from the [latest release](https://github.com/banana-music/banana/releases/latest) and open it. Banana runs on 64-bit Windows 10 (version 1809 or later) and Windows 11. It installs for your account only and doesn't need administrator rights.

**Windows will probably warn you.** Banana has no paid signing certificate, so Windows may say "Windows protected your PC" and call the publisher unknown. If you downloaded the file from this repository's release page, choose **More info**, then **Run anyway**. Smart App Control in Windows 11 can block Banana without offering that choice. Please don't turn off your protection for Banana.

To check the file, run this in PowerShell and compare the result with `SHA256SUMS.txt` in the release. Capital and small letters make no difference:

```powershell
Get-FileHash .\Banana-Setup-*.exe
```

### On a Mac

You need a Mac with Apple silicon and macOS 15 or later. Banana's automatic tests run on macOS 15, but so far the app itself has only been tried on one Mac, with macOS 27.

1. Download `Banana-<version>-arm64.dmg` from the [latest release](https://github.com/banana-music/banana/releases/latest) and open it.
2. Drag Banana onto Applications.
3. Open Banana from Applications. macOS blocks it the first time. Click **Done**, not **Move to Trash**.
4. Open System Settings, then **Privacy & Security**. Scroll down, click **Open Anyway** and confirm with your Mac's password ([Apple's steps](https://support.apple.com/en-us/102445)).

**Why macOS blocks it.** Banana has no paid Apple certificate, so macOS can't tell who made it, and Apple hasn't checked it. Click **Open Anyway** only if you downloaded the file from this repository's release page. If macOS already blocks the `.dmg` file, allow it the same way. Please don't turn off your Mac's protection for Banana.

To check the file, run this in Terminal and compare the result with `SHA256SUMS.txt` in the release:

```sh
shasum -a 256 ~/Downloads/Banana-*-arm64.dmg
```

Banana tells you when a newer version is out, but on a Mac it can't install it. Download the new `.dmg` file, quit Banana and drag the new one onto Applications. macOS can block it again the first time. [Some other things differ on a Mac](FEATURES.md#on-a-mac) too.

### Terms and privacy

By installing or using Banana, you agree to the [Terms of Service](TERMS.md). The [Privacy Policy](PRIVACY.md) says what Banana stores and which services it contacts.

## For developers

Banana pairs a Rust desktop host with a plain JavaScript web UI. You can build it from source on Windows or on a Mac.

**You need:**

- Git
- Rust. The repo pins `1.97.1` in `rust-toolchain.toml`, so `rustup` picks it up for you.
- On Windows, the Microsoft Edge WebView2 Runtime. It's already on most Windows 10 and 11 PCs.
- On a Mac, Apple's Command Line Tools (`xcode-select --install`) and CMake.
- Node.js 22, only if you want to run the UI tests.

```powershell
git clone https://github.com/banana-music/banana.git
cd banana
cargo run -p banana-desktop
```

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

See [Terms of Service](TERMS.md) and [Privacy Policy](PRIVACY.md), which describe the released version and the main branch at their dates.

See the [advance notice of coming privacy changes](PRIVACY.md#coming-changes). Announced on December 25, 2026: a new rule for optional features.
