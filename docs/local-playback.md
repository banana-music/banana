# Local playback

Local mode plays music files from folders the listener adds in Settings. Three parts do the work: the library scanner (`banana-library`), the desktop runtime that owns it (`crates/banana-desktop/src/library_worker.rs`) and the native audio engine (`banana-audio`).

## Library scanning

`LibraryRuntime` in `library_worker.rs` keeps the saved folders in `library.json` and a scan cache, both in Banana's data folder: `%LOCALAPPDATA%\Banana`, on a Mac `~/Library/Application Support/Banana`. `LibraryWorker` runs one scan at a time on its own thread. A new scan cancels the running one, and only the newest scan reports a result.

`banana_library::scan` walks each folder and keeps files with these extensions: `flac`, `m4a`, `mp4`, `alac`, `aac`, `mp3`, `wav`, `aif`, `aiff`, `ogg`, `oga` and `opus`. It skips hidden and system files and folders below the chosen folder, not the chosen folder itself, because Windows marks the top of every drive that way. On a Mac it also skips `/System` and folders the Finder shows as one file and that hold sound, such as an app, a GarageBand project or the Photos library. A folder the listener chose inside one of those is still read. A file whose content is only in iCloud Drive or another cloud is not opened, because that could download the whole collection; a song an earlier scan read stays in the library. The player, the loudness measurement and the lyrics search leave such a file closed too, until it is on the Mac again. It reads tags and embedded covers with lofty, leniently: a field written wrongly is left out, and a file whose tags cannot be read at all is listed under its file name if the audio is fine. A tag over the size limit still refuses the file. The year is kept from a full date, a date with a time and a month. The scan cache lets a later scan read only the files whose size or time changed, and after an update that reads more it also reads again the files that were refused and the songs that had no year.

The scan has hard limits in `crates/banana-library/src/lib.rs`:

| Limit | Value |
|---|---|
| Folder depth | 32 |
| Folders and music files (other files do not count) | 500,000 |
| Refused files remembered | 50,000 |
| Tracks | 50,000 |
| File size | 2 GiB |

For covers, the scanner uses the picture inside a file or a `cover.jpg`, `folder.jpg` or `front.png` in its folder. The "prefer embedded" setting picks which one comes first. The desktop serves covers to the page at `banana://localhost/art/<32 hex>.jpg` or `.png` through `crates/banana-desktop/src/art.rs`. Where a cover is shown small, the page asks for `<32 hex>.small.jpg` or `.small.png` instead. Windows' own picture codecs (`crates/banana-win32/src/small_picture.rs`) or AppKit (`small_picture_mac.rs`) make a JPEG with a shorter side of 480 pixels in the background when requested. The JPEG is stored beside the cached cover as `.small.jpg`. The original is served until the copy is ready, and when no copy can be made. Banana tries each cached cover once and leaves an empty `.small.jpg` when it cannot make a copy.

A finished scan replaces the shared `Indexes` at once: the id-to-path table the engine uses and the artwork table the `/art/` route reads. With "watch folders" on, `crates/banana-desktop/src/folder_watch.rs` watches the saved folders on its own thread and asks for a rescan after the files have been quiet for a while. The system tells it what changed: Windows through `directory_changes.rs` in `banana-win32`, macOS through FSEvents in `mac_folder_watch.rs`.

## Playback engine

The router drives any `banana_playback::PlaybackEngine`. In Local mode it is `banana_audio::NativeEngine`, built by `native_engine` in `library_worker.rs`. The router sends `PlayerCommand`s and gets `PlayerReport`s back, so the engine never sees the queue, only the songs it is told to load.

```mermaid
flowchart TD
    router[Router] -->|PlayerCommand| worker
    subgraph engine [banana-audio]
        decode[Decoder<br/>Symphonia] --> worker[Engine worker<br/>crossfade mix]
        worker --> ring[Ring buffer]
        ring --> output[Output thread<br/>equalizer, loudness, limiter]
        output --> device[cpal device]
    end
    worker -->|PlayerReport| router
```

- **Decoding** uses Symphonia with FLAC, ALAC, PCM and WAV, AIFF, MP3, AAC in MP4, and Ogg Vorbis. Opus goes through libopus, which `symphonia-adapter-libopus` connects to Symphonia; see below.
- **Unplayable files.** The scanner lists an Opus file with more than two channels but marks it unplayable (`opusSurround`). The page greys its row with "Surround Opus files can't play yet", and Play all, Shuffle, Play next, the queue and the host's own album, artist and library collections skip it.
- **Output** goes through cpal, in shared mode by default. The listener can pick a device and turn on exclusive mode (WASAPI's on Windows, hog mode on a Mac) with a chosen sample rate, bit depth and resampler quality. `pcm.rs` converts samples to the format the device takes in exclusive mode. On a Mac the device runs at one rate for every app, and cpal changes that rate to the stream's and leaves it so. In shared mode Banana therefore opens a cpal stream at the rate the device already has, keeps it for songs of any rate and resamples. For a rate the listener chose, `mac_output.rs` opens an output unit of its own at that rate and macOS converts to the rate of the device, which stays. Exclusive mode on a Mac is in `mac_output.rs` too: it takes the device, gives it the first format of the same list as on Windows, and puts the old format back before it lets go. Before each change it writes the old format to `output-format.txt` in Banana's folder, with each format it gave the device since, so the next start can put the old one back after a crash. In shared mode too, a device that another app holds for itself counts as one that doesn't open: the song plays on the system default, and when another app holds that as well, it stops with the reason `outputBusy`. Windows refuses a stream on such a device or ends it. macOS does neither, so on a Mac `mac_output.rs` asks who holds the device before a stream opens and once a second while a shared one plays. It only reads the answer, and when macOS gives none, the song plays on. When Banana quits on a Mac, `core_thread.rs` closes the engine first and beside the add-ons, so one that hangs doesn't use up the time the output needs. In exclusive mode Banana asks macOS once a second whether it still holds the device. When it doesn't, it opens the output again. A question that macOS leaves open changes nothing, but five in a row, about five seconds, count as a lost output. When macOS doesn't say who holds the device as Banana is about to give it back, Banana leaves it alone: it stays held and in the format Banana gave it. The next song that plays there in exclusive mode puts that right. Quitting only ends the hold, and the next start puts the old format back. The worker holds an exclusive device only while a song plays: when it is paused, stopped at the end of the queue or loaded paused at start-up, `release_idle_exclusive` in `worker.rs` closes the stream, and Play opens it again at the same second.
- **Ids, not paths.** The engine resolves a song id to a path through the shared indexes, so paths never pass through the page.

### Opus

`opus.rs` reads the header of an `.opus` file and `decode.rs` follows it:

- The header names the padding in front of the sound. The decoder drops exactly that many samples, however many packets they span. The Ogg reader trims the end.
- A seek starts to decode 1.08 seconds early and drops what comes before the wanted place. libopus needs 80 ms of that to settle, and the rest makes sure that the last page of the file is placed correctly.
- The header can hold a gain. It is part of the song, so it applies with normalization off too, and a measurement includes it.
- `R128_TRACK_GAIN` and `R128_ALBUM_GAIN` aim at -23 LUFS, so `loudness.rs` adds 5 dB to reach Banana's -18. In a file that has one of them, ReplayGain tags are ignored. The tags name no peak, so a gain raises a song by at most 5 dB.
- Surround files, files with more than one stream and unusual channel layouts are refused as an unsupported format.
- Only files named `.opus` count as Opus in a scan. An `.ogg` file with Opus in it is still skipped as unsupported.

The engine looks for an output device on its own thread, so building it is cheap. Demo mode uses the virtual-time fake engine from `banana-playback` instead and makes no sound.

## Resume

With "Resume where you left off" on, `PlaybackFile` in `crates/banana-desktop/src/core_thread.rs` keeps `playback.json` current: on every queue change, on pause, on quit and every 15 seconds while a song plays. `Session::resume_state` decides what goes in. Only local songs are saved, and only while the current song is local; Apple Music and SoundCloud songs are never written. With one of them current, the file keeps only Shuffle and Repeat, so local songs left waiting behind it do not come back later as the queue. `Router::restore_paused` puts the saved queue back, paused, after the first scan.

## Sound settings

The settings types live in `crates/banana-core/src/sound.rs`, shared by the preferences file, the page messages, the router and the engine.

| Setting | What it does | Code |
|---|---|---|
| Equalizer | Ten bands, with Flat, Rock, Pop, Jazz, Classical, Bass boost, Treble boost, Vocal and Custom presets | `dsp.rs` |
| Normalization | Off, Track or Album. Aims at the ReplayGain 2 reference of -18 LUFS. Uses the file's own gain tag (ReplayGain, Sound Check, or R128 in Opus files), or measures the file with the ITU-R BS.1770 gated method on a background thread when it has none | `loudness.rs` |
| Crossfade | Fades the end of a song into the next one over 1 to 12 seconds (6 by default), with an equal-power curve. The engine worker mixes the two songs before the output | `fade.rs`, `worker.rs` |

Crossfade also covers changes to and from Apple Music and SoundCloud songs, which Banana does not decode. `crates/banana-host/src/stream_fade.rs` decides when and how loud:

| From \ to | This PC | SoundCloud | Apple Music |
|---|---|---|---|
| This PC | blend, in the engine | blend | blend |
| SoundCloud | blend | blend, with two players | blend |
| Apple Music | blend | blend | fade out, then in |

In a blend the queue moves on to the next song when the overlap starts, with the same two reports the engine gives (`Crossfade` and `Started`), so the covers follow. The song before stays in its player as the tail: the window or command that would stop that player waits in the router (`Held`), and a SoundCloud song moves to a second frame of the hidden page. The tail fades with the same equal-power curve and is then stopped. A pause, a seek, a skip, a sign-out or switching Crossfade off ends it at once, so two songs are never left playing, and the page ends a SoundCloud tail by itself after 20 seconds. The queue moves on a little before the fade (0.3 s for this PC, 0.8 s for SoundCloud, 2.5 s for Apple Music), because the next player needs that long for its first sound. A next song that loads later leaves a gap.

When one Apple Music song follows another by itself, Apple's player gets the second one 30 seconds before the end of the first and runs into it, with Crossfade on or off. The queue decides which song that is: a change in Up next replaces it or takes it back, and if the player runs into a song that is no longer next, Banana pauses it. The same song twice in a row is loaded when its turn comes.

Apple's player plays one song at a time, so from one Apple Music song to the next the first fades out over half of the length and the second fades in over the other half. Repeat one and a SoundCloud playlist behind a single link do the same. All of this uses each player's own volume: the listener's volume is multiplied, and never changed or saved. A song that the listener starts, skips to or seeks in plays at the full volume at once. The last song of the queue does not fade out. Songs of an add-on with a player of its own, such as Spotify, do not fade.

The equalizer, normalization and a peak limiter run on the output thread in floating point. With the equalizer flat and normalization off, the output skips them and the samples pass through untouched.

The equalizer can also change Apple Music songs, with the same curve. Banana never decodes them: the filters are Web Audio nodes in the Apple player page (`apps/apple-player/web/equalizer.js`), between MusicKit's media element and the speakers. There is no limiter there, so the whole curve is lowered by its loudest point, and a preset with several boosts next to each other is a little quieter than on a local file. Apple's agreement does not let apps change its music; [the owner decided to offer this anyway](FEASIBILITY-AND-RIGHTS.md#what-can-proceed). `appleEq` in the sound settings therefore starts as `ask`, the page shows a notice once, before the first song the equalizer would change, and until the listener chooses to use it the player gets a flat curve and the sound is not touched. Turning the equalizer off later leads the sound past the filters. SoundCloud songs play in SoundCloud's own frame, out of reach of any filter.

The page changes these with the `setSound` message and reads them back in the settings snapshot.

The engine's tests in `crates/banana-audio/src/tests.rs` run with a manual clock and a test output, so they need no audio device. CI does not play through a real device.
