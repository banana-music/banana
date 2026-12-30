# Apple Music

## Status

Apple Music support is on in every build. When the helper is installed next to Banana, it starts with Banana if somebody may be signed in, and otherwise when the listener presses Sign in; without the helper, the Apple side reports that it is not installed. On a Mac the helper is only in an app that was packed with it. A Mac build that was made without one has no Apple side at all, and its page shows nothing of Apple Music. The tests use fakes and synthetic Apple data, and CI does not play music with a live Apple Music account.

The pieces:

| Part | Where |
|---|---|
| The helper app: Electron, MusicKit JS, its protocol | `apps/apple-player/` (`PROTOCOL.md` is the source of truth) |
| Process supervision and the helper protocol in Rust | `crates/banana-apple/` |
| Startup decision, worker, engine, catalog reads, covers, token store | `crates/banana-desktop/src/apple/` |
| The router's Apple route | `crates/banana-host/src/apple.rs` and `apple/` |
| Apple catalog JSON parsing | `crates/banana-api/src/apple_json.rs` and `apple_json/` |
| The Apple pages in the interface | `ui/js/apple*.js`, `ui/js/views/apple*.js`, `ui/js/browse/` |

## The helper

Apple Music plays through MusicKit JS, which needs a browser engine with Widevine. The helper in `apps/apple-player/` is a hidden castLabs Electron (ECS) app pinned to `v45.5.0+wvcus`. It serves its own player page, loads MusicKit JS from Apple and takes commands as one JSON object per line on stdin, with events on stdout.

```mermaid
flowchart TD
    router[Router<br/>banana-host] -->|AppleRequest| worker[Apple worker<br/>banana-desktop]
    worker -->|AppleEvent| router
    worker --> supervisor[Supervisor<br/>banana-apple]
    supervisor -->|NDJSON on stdin| helper[Helper<br/>Electron and MusicKit JS]
    helper -->|NDJSON on stdout| supervisor
    helper --> apple[(Apple servers)]
```

- **Protocol.** Commands include `configure`, `authorize`, `setQueue`, `play`, `seek` and `apiRequest`, and events include `ready`, `authStatus`, `state`, `nowPlaying` and `apiResult`. Unknown keys and operations are rejected on both sides. See `apps/apple-player/PROTOCOL.md` for the full list, the limits and the error codes.
- **Network policy.** The helper cancels every request to a host outside the table in `apps/apple-player/lib/allowlist.js`. Several hosts there are still marked to confirm with a real developer token.
- **Supervision.** `banana-apple`'s `machine.rs` is a pure state machine for the helper's life: wait for `ready`, configure once per run, restart with backoff after a crash, replace a helper that stops answering while music should play, renew the token through a planned restart, and give up after a set number of restarts. From there, and when no developer token was found, it starts the helper again by itself after 30 seconds, then after longer waits of up to 30 minutes, so Apple Music comes back after a start without a network. Such a try never starts music, and Retry on the card works at any time. An unusable data folder, a second instance and a refused configure wait for the user. `supervisor.rs` runs it on one thread. Each helper process is put in a Windows job object so it cannot outlive Banana. macOS has no job objects, so on a Mac the helper starts in a process group of its own, with a small keeper that ends the whole group when Banana is gone (`crates/banana-win32/src/job_mac.rs`).
- **Worker.** `crates/banana-desktop/src/apple/worker.rs` and its modules under `worker/` run on one thread. It owns the Apple engine (`engine.rs`, which plays one Apple item at a time) and the catalog (`catalog.rs`, at most four requests waiting at once).

To work on the helper itself:

```
cd apps/apple-player
npm run setup          # npm ci, download the pinned ECS build, verify the zip and dist files
npm test               # plain Node, no Electron needed
npm start -- --data-dir=<folder>
```

See `apps/apple-player/README.md` for the pinned build hashes and known limits. Production Widevine licences need an EVS-signed helper. Signing belongs to the release step, and an unsigned build reports `PLATFORM_TAMPERED`.

## The gates

Two constants turn Apple Music on:

- `APPLE_ROUTE_READY` in `crates/banana-desktop/src/core_thread.rs` turns on the router's Apple route, the Settings card, the search section and Apple queue rows.
- `APPLE_HOST_ENABLED` in `crates/banana-apple/src/lib.rs` allows Banana to start the helper.

Both are `true` and must stay in sync; tests check that they agree. The `apple_host_is_on_and_references_stay_confined` test in `banana-apple` checks the host gate and fails if any crate or interface file outside `crates/banana-desktop/src/apple/` names `banana-apple`, except the desktop dependency declaration. Only the token importer and `core_thread.rs`'s single `apple::wiring::starter(` call reach the rest of the Apple module. The desktop's `apple` module carries `#[allow(dead_code)]` because some parts are used only by tests or later work, so the compiler does not warn about them. Check for callers by hand before you call Apple code dead.

At startup, `plan` in `crates/banana-desktop/src/apple/wiring.rs` decides what this run can do. The helper can start only if both gates are on and the helper is found. It starts at once when a sign out is owed, or when its profile folder exists and `appleSignedIn` in `prefs.json` is not `false`. Otherwise `Waiting` in the same file shows signed out and starts it at the first Sign in, which goes out when the helper has said that nobody is signed in. Without the helper, the Settings card still shows its status in Demo mode, with sign-in, search and Apple items kept off.

- **A Mac build without the helper.** `NotInThisBuild` in `locate.rs` stands for a Mac build that has no list of the helper's files and finds no helper. Then `plan` gives nothing, no `appleStatus` is sent, and until one comes the page takes the operations of Apple Music for missing (`APPLE_OPS` in `ui/js/host.js`). A Mac app that was packed with the helper and lost it says to install Banana again, as on Windows.
- **Finding the helper.** A release build looks for `apple-player\BananaMusicPlayer.exe` and `apple-player\app` next to Banana's program (`BananaMusic.exe` when installed), and starts it only if every file there is the one it was packaged with ([windows-installer.md](windows-installer.md#the-apple-helper)). On a Mac the two are `Contents/Helpers/apple-player/BananaMusicPlayer.app` and the folder `Contents/Resources/app` in it. A debug build with the `apple-dev` feature uses `apps/apple-player` and the Electron build that `npm run setup` downloaded.

## The developer token

Every Apple Music request needs a developer token. The helper uses the one that Apple's own web player at music.apple.com sends to every visitor. That token belongs to Apple. Apple has not given Banana permission to use it, and can replace or block it on any day. When that happens, Banana needs a new release.

- **Finding it.** `apps/apple-player/lib/webtoken.js` reads the web player's page and its script when the helper starts, and takes the one token issued by `AMPWebPlay`. This runs in a separate in-memory session that can reach only that page, its scripts and Apple's token test. The token stays in the helper's memory. It is never logged, written to disk or sent to the Rust side, which only learns which token is in use and when it expires.
- **The web player's origin.** Apple answers 401 to this token unless the request says it comes from `https://music.apple.com`. The helper sets `Origin` and `Referer` to that on the hidden player's own requests to `api.music.apple.com`, `amp-api.music.apple.com` and `*.itunes.apple.com`. The sign in window keeps its real origin.
- **Checking it.** The helper asks `https://api.music.apple.com/v1/test` whether Apple accepts the token. A catalog read cannot tell, because Apple's caches answer popular reads with 200 even for a broken token.
- **Renewing it.** After a 401 or 403 the helper runs that test again. If Apple refuses the token, the host restarts the helper once when the music is idle or between tracks, and after ten minutes at the latest. The new helper reads a fresh token. It does the same shortly before the token expires. A second refusal within an hour does not cause another restart.
- **The fallback.** If the web token is missing or refused, or takes longer than 12 seconds to find (a backup token server is asked after 8, see below), the helper uses the token stored in Windows Credential Manager, or on a Mac in the file `Banana.AppleMusic.DeveloperToken` in Banana's data folder. That file is not encrypted. Programs you run can read it. See the [Mac privacy notes](../PRIVACY.md#on-a-mac) for its location, backups and removal. The owner mints one with `apps/apple-player/scripts/mint-token.mjs` and pipes it into the `banana-musickit-token` binary, and the private key that signs it never reaches Banana. With no token at all, the Apple card says that Banana can't connect to Apple Music right now, and Banana tries again by itself. The log line `apple token:` says which one is in use.

### Signing in

MusicKit files the listener's sign in under the issuer of the developer token. Renewing the web token keeps the issuer, so the listener stays signed in. A stored token from another issuer has its own sign in: the card shows Sign in, and the listener signs in once for it. The first sign in stays where it is and works again as soon as the web token does. Settings and local music are not affected. Sign out ends both.

A backup token server's token also has its own issuer. While the helper uses it, the card says why Sign in is offered, and a signed-out player only sets the Apple Music songs aside, as an expired sign in does.

Signing out also takes the Apple Music songs out of the queue, the history and Undo. Songs of other sources stay in their order. If an Apple Music song was current, the next one left takes its place, paused. The same happens when another account signs in, or one that Banana cannot confirm as the same. When the sign in expires, the Apple Music songs are set aside in the same way and come back only when the same account is confirmed. `crates/banana-core/src/session/apple.rs` does this.

### The backup token server

A build can be given the address of a small server that signs developer tokens with the owner's own Apple key. Set `BANANA_APPLE_TOKEN_SERVER` when building, for example `https://tokens.example.com`. It is empty by default, and then nothing here applies and no server is contacted. The server is in [`apps/apple-token-server`](../apps/apple-token-server/README.md). It answers `GET /v1/token` with `{"token": "...", "expiresAt": <Unix seconds>}`.

The address is fixed in the build, so use a name on a domain you own and not the host's own address, such as `*.workers.dev`. The name can then be pointed at another server later, and every installed Banana follows without an update.

- **When it is asked.** Only when the web token is missing, refused or not found within 8 seconds. It gets 4 seconds, and Apple's token test 3 more. A 429, a 503, no answer or a token that does not check out all lead to the stored token. After a 429 or 503 the same helper run waits as long as `Retry-After` says. If the server has nothing to give and the web token is still on its way, the web token gets the rest of its 12 seconds. So a server that is switched off or has no key yet costs a listener nothing. With no token at all, the host tries again later as it does today.
- **What is checked.** An ES256 token with a key id, a ten character team as issuer, at least two hours left, and not refused by Apple's token test.
- **Differences.** The player keeps its real `Origin` and `Referer`. Artist logos, banners and motion videos need the web player's token, so artist pages show without them. The listener signs in once more, because MusicKit files a sign in under the token's issuer.
- **Switching.** A helper run keeps the token it started with. The web token is tried first at every start, so Banana returns to it on the next start or renewal, and the sign in made with it is still there. After Apple refuses a token, a build with a server waits for a gap between songs, for up to about an hour, instead of ten minutes. The song that is playing ends normally. If the new token is the server's, the Apple Music songs after it wait for the sign in.
- **Storage.** The token is kept in memory only.

### Logos, banners and motion videos

`api.music.apple.com` answers HTTP 400 to a read with `extend=editorialArtwork`, also with the web player's token. `amp-api.music.apple.com`, the host the web player itself uses, answers it. The player page sends catalog reads that ask for an `editorial` extension there and leaves every other read on MusicKit's host. When such a read fails, the worker asks again without the extension, so the page keeps its latest release and similar artists and shows the typed artist name.

An artist page with a banner or a motion video draws a wide header. For a video, the app reads Apple's HLS playlists from its video host, takes one silent H.264 rendition (1920 or 1280 pixels wide) and downloads that single MP4 file into memory. The page plays it from the app's own `/media/` route, so the page itself never reaches Apple. The clip is dropped when the page is left, and nothing is written to disk. With reduced motion only the still frame is fetched and shown.

The helper throws away a reply that contains something shaped like a credential. Picture addresses on `mzstatic.com` can be long enough to look like one, so their paths are left out of the length check. A token anywhere in the reply is still caught.

### Artist art on Spotify and SoundCloud pages

The same header can show on a Spotify or SoundCloud artist page, also without an Apple Music account, once the listener says yes to **Apple Music artist art** (`appleArtistLook`, see [ipc.md](ipc.md#artist-look)). The helper plays no part in it. `crates/banana-desktop/src/apple/artist_look/` runs on one thread of its own:

- **The token.** It reads `https://music.apple.com/us/new` and up to six of its own `/assets/` scripts, and takes the ES256 token issued by `AMPWebPlay` with at least two hours left, as `webtoken.js` does. No cookies are kept and none are sent. The token lives in memory only and is never logged. A 401 or 403 makes it read the page once more. When no token can be had, it leaves Apple's page alone for ten minutes and answers every look with nothing.
- **The artist.** It searches `amp-api.music.apple.com` in the `us` storefront for the name, with `Origin` and `Referer` of `https://music.apple.com`, and reads up to three artists of the same name with `views=top-songs` (up to 100 songs, `limit[artists:top-songs]`) and `extend=editorialArtwork,editorialVideo`. One counts only when its whole name is the same (case, accents and punctuation aside, so "Taylor Swift (Tribute)" is somebody else) and it shares at least two of the page's songs, the same title at about the same length (a song without a length doesn't count). With two such artists, one must share two more songs than the other. On SoundCloud only an account that SoundCloud marks as verified can match, since anybody can take a name and upload the artist's songs. Anything unclear gives nothing.
- **What is kept.** The answer for each service and artist reference, also "nothing", for up to 64 artists. Pictures go to the same memory as Apple's other pictures, the video to the same single `/media/` slot as an Apple artist page. A look that takes over eight seconds is answered with nothing and asked again on the next visit. Turning the switch off drops every answer.
- **Turning it off for good.** `APPLE_ARTIST_LOOK` in `crates/banana-host/src/artist_look.rs` set to false removes the setting from the settings message, so the page never asks, and the desktop starts no thread.
## Covers

Apple covers reach the page through the same `/art/` route as local covers, never as Apple URLs. `crates/banana-desktop/src/apple/art_registry.rs` keeps track of which cover belongs to which Apple item:

- A cover is downloaded once per image address and shared by every item that uses it, for example the songs of one album.
- The page receives an opaque token and a revision for each cover, and asks for the covers it is showing. The worker downloads those first and tells the page when each one is ready.
- Records and bytes are bounded. A cover pushed out of memory can be found and downloaded again, and everything is dropped when the account changes.

Addresses, ids and tokens never appear in logs. A test in `crates/banana-desktop/src/apple/worker/tests/diagnostics.rs` scans every worker module for Debug formatting in log lines.
