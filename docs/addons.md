# Add-ons

An add-on is an optional provider that Banana does not ship. It lives in its own repository, and the user installs it by copying a folder. Banana holds only the interface: how it finds add-ons, checks them, starts them in a sandbox and talks to them. With no add-on installed, Banana behaves exactly as before. It starts no process, writes no file and shows no Settings group.

The code is in `crates/banana-addon` (manifest, discovery, saved choices, protocol, track checks), `crates/banana-win32/src/sandbox.rs` (the AppContainer) and `crates/banana-desktop/src/addons.rs` (the supervisor on the core thread).

## Where add-ons live

```
%LOCALAPPDATA%\Banana\addons\
  <id>\
    addon.json        the manifest (required)
    <files>           the add-on's own files, for example bin\my-addon.exe
%LOCALAPPDATA%\Banana\addons.json   which add-ons are on, with the pinned hash of each,
                                    and which ones were ever on (so they may have a sandbox)
```

- The folder name must equal the manifest's `id`. Loose files and folders without a manifest are ignored.
- Banana reads at most 16 add-on folders, in name order. Any more are listed as invalid.
- Banana never writes inside an add-on folder. It only adds a read permission for the add-on's own sandbox.
- To uninstall, delete the folder. The next time Banana reads the add-on folders (at start, when Settings opens or when a switch changes), it stops the add-on, drops it from `addons.json` and removes its AppContainer profile with the data in it. This also happens for an add-on that was turned off before its folder was deleted. A folder that still exists but was not read (past the limit of 16) keeps its entry.

## The manifest

`addon.json` is UTF-8 JSON, at most 16 KiB. Unknown fields make it invalid.

```json
{
  "schema": 1,
  "id": "soundcloud-web",
  "name": "SoundCloud (unofficial)",
  "version": "0.1.0",
  "kind": "provider",
  "description": "Searches SoundCloud without an account.",
  "disclaimer": "Using this code to connect to SoundCloud's API is probably forbidden by them. Use at your own risk.",
  "homepage": "https://github.com/example/banana-soundcloud-addon",
  "provider": {
    "source": "soundcloud",
    "executable": "bin/banana-soundcloud.exe",
    "capabilities": ["search"]
  }
}
```

| Field | Rule |
|---|---|
| `schema` | `1`. A higher number shows the add-on as needing a newer Banana. |
| `id` | Lowercase letters, digits and `-`, starting with a letter or digit, at most 40 characters. Equal to the folder name. |
| `name` | 1 to 60 characters, plain text, not blank once control characters are removed. The same goes for `description` and `disclaimer`. |
| `version` | 1 to 20 characters of letters, digits, `.`, `+` and `-`. |
| `kind` | `"provider"`. `"theme"` is reserved for later. |
| `description` | Optional, at most 300 characters. |
| `disclaimer` | Required, 1 to 600 characters. Settings always shows it next to the switch. |
| `homepage` | Optional `https://` link, at most 200 characters. |
| `provider.source` | The source it serves, such as `soundcloud` or `spotify`: a lowercase letter, then 1 to 23 lowercase letters or digits. |
| `provider.executable` | A path inside the add-on folder ending in `.exe`, at most 200 characters, with no `..`, drive or stream name. After links are followed it must still be a file inside the folder, at most 64 MiB. |
| `provider.capabilities` | One or more of `search`, `resolve`, `play` and `account`. Banana uses only `search` today. |

Banana cleans every text field before the page sees it, and the page draws it as plain text.

## Turning an add-on on

A newly found add-on is off, and nothing from it runs. When the user turns it on in Settings, Banana checks the manifest, hashes the executable (SHA-256), saves the hash in `addons.json` and starts that file. Before every later start Banana hashes the file again. If it changed, the add-on stays off with the state `changed` until the user turns it on again, which pins the new hash.

Turning an add-on off removes its entry and stops its process.

## The sandbox

Every add-on process runs:

1. **In its own AppContainer**, named `Banana.Addon.<id>`, with only the `internetClient` capability. It cannot read the user's files, Banana's data or other add-ons. Banana lets it read and run its own add-on folder.
2. **With one writable folder**, its AppContainer folder under `%LOCALAPPDATA%\Packages`. Its path is in `BANANA_ADDON_DATA`. Keep any state there, such as a sign-in.
3. **In a kill-on-close job**, so it ends when Banana ends.
4. **With a clean environment**: `SystemRoot`, `LOCALAPPDATA`, `TEMP` and `TMP` (all inside its own folder), `BANANA_ADDON_DATA` and `BANANA_ADDON_PROTOCOL=1`. Nothing else from Banana or the user is passed on.

Nothing from an add-on runs in the page. The page only gets tracks and states that Banana built and checked.

## Lifecycle

- Banana starts each add-on that is on after the main window's page has loaded, one at a time.
- Banana sends `hello`. The add-on must answer `hello` within 5 seconds, with `protocol: 1` and capabilities that its manifest also lists. Otherwise Banana stops it, and Settings says it did not start.
- If the process ends or breaks the protocol (a bad or oversized frame, an unknown message, an answer to a request Banana never sent, a second answer to one request, an `account` answer), Banana stops it. Banana does not restart it on its own. The user turns it off and on again.
- Banana reads standard error and throws it away.
- When Banana quits it sends `shutdown`, waits up to one second, then ends the process.

Two add-ons for the same source: the one already running keeps it, and the other shows that another add-on serves that source. At startup the one whose folder name sorts first wins. When the running one stops or is turned off, the waiting one starts.

## Protocol

Frames go over standard input and output: a 4-byte little-endian length, then that many bytes of UTF-8 JSON. Frames from the add-on are at most 1 MiB, frames from Banana at most 64 KiB. Every message is one object with a `type`. Unknown fields are refused both ways.

Banana to the add-on:

| `type` | Fields | Answer |
|---|---|---|
| `hello` | `protocol: 1`, `banana` (Banana's version) | `hello` |
| `search` | `id`, `query` (1 to 120 bytes) | `results` or `error` |
| `shutdown` | none | none; exit |

`resolve` and `account` requests, and `play`, are reserved for later add-ons.

The add-on to Banana:

| `type` | Fields |
|---|---|
| `hello` | `protocol: 1`, `capabilities: [...]`, optional `name` (at most 60 characters) |
| `results` | `id`, `tracks` (at most 50) |
| `error` | `id`, `code`: `offline`, `rateLimited`, `notFound`, `unsupported` or `failed`; optional `retryAfterMs` |

`id` is a number Banana picks, and each request gets exactly one answer. Banana keeps at most 4 requests out at once per add-on. A newer search then waits, and replaces an older one that is still waiting. A request without an answer after 15 seconds fails. One late answer to it is ignored; Banana remembers the last 64 requests that timed out, and an answer to an older one counts as an id it never sent.

A track:

```json
{ "id": "soundcloud:tracks:123", "title": "Night Drive", "artist": "Uploader", "album": "Optional",
  "durationMs": 215000, "permalink": "https://soundcloud.com/uploader/night-drive" }
```

- `id`: 1 to 200 bytes of letters, digits and `:._/-`. The add-on's own id for the track.
- `title` and `artist`: required, 1 to 512 bytes. A track without an artist is dropped, so credit is never blank.
- `album`: optional, at most 512 bytes. A blank or longer album is left out and the track stays. `durationMs`: optional, at most 24 hours.
- `permalink`: required for `soundcloud`. It must be a public SoundCloud track link, not a playlist.
- `artworkUrl`: optional. Banana does not use it yet and never fetches it.

A SoundCloud track becomes the same song as a pasted SoundCloud link. It plays through SoundCloud's official widget with the uploader's credit and SoundCloud's mark, exactly like a pasted link. Tracks of other sources are dropped until an add-on can play them.

## Page messages

- `addons { addons: [...] }` goes to the page when Settings opens and whenever a state changes, once at least one add-on is installed. Each entry has `id`, `name`, `version`, `kind`, `source`, `capabilities`, `description`, `disclaimer`, `homepage`, `state` (`off`, `starting`, `on`, `failed`, `changed` or `invalid`) and an optional `problem` code (`manifest`, `executable`, `tooMany`, `newerSchema`, `didNotStart`, `stopped` or `sourceTaken`).
- `setAddonEnabled { id, enabled }` from the page turns one on or off.
- `providerSearch { source, query }` from the page searches a source an add-on serves. The answer is `providerSearchResults { source, query_id, tracks, failed }`, where `query_id` is the request's envelope id. With no add-on serving that source, `failed` is true at once.
- One page message holds at most 64 KiB of JSON. When an add-on's tracks do not all fit in one `providerSearchResults`, Banana keeps as many of the first ones as fit and leaves out the rest. Fifty tracks with title, artist and album at 512 bytes each come to about 107 KB, so with very long text expect fewer than 50. Short text is never cut.

Without the supervisor (outside the desktop app) both page operations are refused.

## Intended for now

These differ from the first design on purpose and will change when the work that needs them lands:

- When two add-ons serve one source, the one that runs first keeps it. At startup that is the one whose folder name sorts first. There is no setting to choose yet.
- `LOCALAPPDATA`, `TEMP` and `TMP` are set for the add-on, pointing inside its own AppContainer folder, because Windows does not start an AppContainer process without them. Banana's own values are never passed on.
- The official SoundCloud search does not yet take precedence over a SoundCloud add-on. That rule comes with the official search, so neither replaces the other today.
- `resolve`, `play` and `account` can be declared in the manifest and `hello`, but Banana does not send those requests yet.

## Writing an add-on

- A folder with `addon.json` as above, including your own disclaimer.
- A Windows x64 `.exe` that speaks the protocol on standard input and output: answer `hello` within 5 seconds, serve what it declared, and exit on `shutdown` or when its input ends.
- It must work inside an AppContainer with only internet access. It cannot read user files, so keep state in `BANANA_ADDON_DATA`.
- A SoundCloud add-on sends every track with a public `permalink`, a title and the uploader. Banana plays it through the widget.
