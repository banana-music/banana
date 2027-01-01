# Helper protocol and policy

One JSON object per line (NDJSON), UTF-8. The host spawns the helper and uses its stdin and stdout. Everything on stderr is a short diagnostic (codes and host names only).

```
host -> helper   {"v":1,"id":<u32>,"op":"<command>","payload":{...}}
helper -> host   {"v":1,"op":"<event>","payload":{...},"replyTo":<u32>?}
```

Host notes, measured on Windows with ECS 45.5.0: Electron writes one blank line to stdout at startup, so the host must skip empty lines. The host closing the helper's stdin is the shutdown signal (exit code 0). Wait for `ready` before sending commands.

Unknown envelope keys, unknown ops and unknown payload keys are rejected. Commands are capped at 16 KiB per line, events at 256 KiB. Commands are rate limited to 240 burst, 120 per second. Source of truth: `lib/protocol.js`.

## Commands

| op | payload | notes |
|---|---|---|
| `configure` | `{developerToken?, appName?, appBuild?}` | Once per helper run. The helper uses the developer token of Apple's web player, then the backup token server's if it was started with one, and falls back to this one, so it may be missing. A JWT (max 4096 bytes), kept in memory only. Answered with `token` and then `authStatus`, or with `error{code:"no-token"}` when there is no token at all. To change the token, restart the helper. |
| `authorize` | `{}` | Opens Apple's sign-in popup (the one visible window). The owner signs in. MusicKit opens none while it holds a sign-in, so one that Apple refused is dropped first, without a `signedOut`. |
| `signOut` | `{}` | |
| `setQueue` | `{ids:[1..300], startIndex?}` | Song ids, `[A-Za-z0-9._-]{1,64}`. Does not start playback. |
| `play` `pause` `next` `previous` `getState` | `{}` | `getState` replies with `authStatus`, `state`, `nowPlaying`, `queue`, `time`. |
| `prepareNext` | `{id}` | The song that follows the playing one by itself, or `null` to take it back. Goes into MusicKit's own queue behind the playing song, so MusicKit loads it early and runs into it. Answered with `queue`. |
| `seek` | `{s}` | 0 to 86400 seconds. |
| `volume` | `{level}` | 0 to 1. |
| `output` | `{seq, device}` | The output device to play on. `device` is null for the Windows default, else `{name, nth, of}`: the device's Windows name, and which of the `of` devices with that name it is. Handled by the page itself (`web/output.js`), also before `configure`. Answered with `outputStatus`. |
| `equalizer` | `{bands:[10]}` | Gains in dB, -12 to 12, for 31 Hz to 16 kHz. All zero is flat. Until the first curve that is not flat, the page does not touch the sound. |
| `quality` | `{highest}` | `true` asks Apple for 256 kbps, the higher of the two values of MusicKit's `PlaybackBitrate`. `false` puts back the one MusicKit had: it picks 64 or 256 from the connection once, when it is configured. Also before `configure`. Counts from the next song it loads. Without the command, MusicKit's own choice stays untouched. |
| `apiRequest` | `{path, params?}` | Legacy catalog reads: storefront, song search, songs lookup and the library fingerprint. Passthrough to `music.api.music(path, params)`. Reads only: `/v1/catalog/<storefront>/...` and `/v1/me/...`. No query string in the path, no `..`, params are flat string, number or boolean values (max 16). Reply is `apiResult` with `replyTo` set to the command id. A search's `with: lyricHighlights...` is an undocumented extra: if Apple answers 400 or 403, the read is made again without it and it is not asked for again in that run. |
| `browseRequest` | `{shape, id?, storefront?, genre?, limit?, offset?, language?}` | Closed Home/Library GET list. The helper builds the only path and query the shape allows, then calls `music.api.music(path, params)`. Reply is `apiResult` with `replyTo` set to the command id. See below. |
| `songLyrics` | `{storefront, id}` | Reads the lyrics of one catalog song. See below. |
| `stationTracks` | `{id}` | Asks an Apple Music station for its next songs. See below. |
| `favoriteAdd` | `{type, id}` | Adds one song, album, playlist or artist to the listener's Apple Music favorites. A write, sent only for a click. See below. |
| `favoriteRemove` | `{type, id}` | Takes one song, album, playlist or artist out of those favorites. A write, sent only for a click on Unlike, Unfollow or the like. See below. |
| `playlistAdd` | `{id, songs}` | Adds songs to the end of one library playlist. A write. See below. |
| `playlistCreate` | `{name, songs}` | Makes a library playlist. A write. See below. |
| `playlistRemoveSong` | `{id, song}` | Takes every copy of one song out of a library playlist. A write. See below. |
| `playlistRename` | `{id, name, description?, isPublic?}` | Renames a library playlist. A write. See below. |
| `playlistDelete` | `{id}` | Deletes a library playlist for good. A write, sent only after a question that names it. See below. |
| `playlistReorder` | `{id, entries, videos}` | Replaces what a library playlist holds with the same entries in another order. A write. See below. |
| `libraryAdd` | `{type, ids}` | Saves songs or albums to the listener's library. A write. See below. |
| `retryCdm` | `{}` | Runs the Widevine readiness wait again. |

### `browseRequest` shapes

Every shape is a GET through MusicKit's own API wrapper; no path, URL, header or token crosses the bridge. Unknown shapes, fields or values are `bad-payload`. `limit` and `offset` default as shown; `offset` is 0 to 1,000,000,000. `language` is an optional tag such as `pt-BR` (at most 35 bytes, sent as `l`). `id` is 1 to 128 ASCII letters, digits, `.`, `_` or `-`, no `..`, at least one letter or digit; `storefront` is two lowercase letters; `genre` is an id in the same form as `id`.

| shape | extra fields | Apple GET | query | limit default / max |
|---|---|---|---|---|
| `recommendations` | none | `/v1/me/recommendations` | `limit`, `offset`, `l?` | 2 / 2 |
| `recommendationContents` | `id` | `/v1/me/recommendations/<id>/contents` | `limit`, `offset`, `l?` | 10 / 10 |
| `recentPlayed` | none | `/v1/me/recent/played` | `types=albums,library-albums,playlists,library-playlists`, `limit`, `offset`, `l?` | 10 / 10 |
| `recentTracks` | none | `/v1/me/recent/played/tracks` | `types=songs,library-songs`, `limit`, `offset`, `l?` | 10 / 30 |
| `heavyRotation` | none | `/v1/me/history/heavy-rotation` | `limit`, `offset`, `l?` | 8 / 8 |
| `recentlyAdded` | none | `/v1/me/library/recently-added` | `limit`, `offset`, `l?` | 25 / 25 |
| `librarySongs` | none | `/v1/me/library/songs` | `limit`, `offset`, `l?` | 25 / 25 |
| `libraryAlbums` | none | `/v1/me/library/albums` | `limit`, `offset`, `l?` | 25 / 25 |
| `libraryArtists` | none | `/v1/me/library/artists` | `limit`, `offset`, `l?` | 25 / 25 |
| `libraryPlaylists` | none | `/v1/me/library/playlists` | `limit`, `offset`, `l?` | 25 / 25 |
| `libraryPlaylistTracks` | `id` | `/v1/me/library/playlists/<id>/tracks` | `limit`, `offset`, `l?` | 25 / 100 |
| `libraryAlbumTracks` | `id` | `/v1/me/library/albums/<id>/tracks` | `limit`, `offset`, `l?` | 25 / 100 |
| `libraryArtistAlbums` | `id` | `/v1/me/library/artists/<id>/albums` | `limit`, `offset`, `l?` | 25 / 100 |
| `catalogAlbumTracks` | `storefront`, `id` | `/v1/catalog/<storefront>/albums/<id>/tracks` | `limit`, `offset`, `l?` | 25 / 100 |
| `catalogArtistAlbums` | `storefront`, `id` | `/v1/catalog/<storefront>/artists/<id>/albums` | `limit`, `offset`, `l?` | 25 / 100 |
| `favoriteTracks` | none | see Favorites below | `limit`, `offset`, `l?` | 25 / 100 |
| `catalogPlaylistTracks` | `storefront`, `id` | `/v1/catalog/<storefront>/playlists/<id>/tracks` | `limit`, `offset`, `l?` | 25 / 100 |
| `genres` | `storefront` | `/v1/catalog/<storefront>/genres` | `limit`, `offset`, `l?` | 20 / 20 |
| `charts` | `storefront`, optional `genre` | `/v1/catalog/<storefront>/charts` | `types=songs`, `chart=most-played`, `genre?`, `limit`, `offset`, `l?` | 10 / 200 |

`catalogAlbumTracks` also sends `meta[albums:tracks]=popularity`, an undocumented parameter Apple's web player uses on
album pages. Each track then carries `meta.popularity` (0 to 1), and the host marks a song popular above 0.7. A missing
value means not popular. If Apple answers 400 or 403, the helper reads the album again without the parameter and stops
sending it for the rest of the run.

The host parses the returned Apple body (never a raw `next` link) into bounded typed pages. `apiRequest` stays only for the
existing storefront, search, lookup and artist paths.

A catalog `apiRequest` whose `extend` names an `editorial` extension (artist logos, banners, motion videos) is read from
`amp-api.music.apple.com`, because `api.music.apple.com` answers it with HTTP 400. The command and its answer look the same.

Apple documents `libraryArtistAlbums` as the library artist's `albums` relationship. No library-artist songs relationship is
documented, so it has no shape here.

### Lyrics

`songLyrics` names one catalog song: `storefront` is two lowercase letters and `id` a catalog id of 1 to 64 characters in the form
above. The helper reads `/v1/catalog/<storefront>/songs/<id>/syllable-lyrics` from `amp-api.music.apple.com`, and `/lyrics` in the
same place when the first has nothing (404, no text, or a text over the event limit). The reply is `apiResult` with
`{ttml}`: Apple's timed text as one string, or null when Apple has none. Nothing else of Apple's answer leaves the helper. Any
other refusal is `api-failed` with its status, and no second request is made. Without a sign-in it is status 401 and nothing is
sent. With the backup token server's token the answer is null and nothing is sent, because only the web player's token can read
that host. Apple does not document these reads, so they can stop working.

### Stations

`stationTracks` names one station: an `id` in the `browseRequest` form that starts with `ra.`. The helper sends
`POST /v1/me/stations/next-tracks/<id>` with `limit=10`, as MusicKit does when it plays a station. The reply is `apiResult` with
`{data:[...]}`: at most ten catalog songs with their `name`, `artistName`, `albumName`, `durationInMillis`, `isrc`, `releaseDate`,
`playParams` and `artwork.url`. Nothing else of Apple's answer leaves the helper. Apple goes on where the last answer ended, so the
helper sends the request once and never repeats it. This is only for stations made of songs (`playParams.format` is `tracks`); a
live station is a stream and has no songs to hand out. Without a sign-in the reply is status 401 and nothing is sent. Apple does not
document this request, so it can stop working.

### Favorites

Apple documents no favorites list, and the Favorite Songs playlist has a different name in every language. Apple's web player
tells it apart by the `favorited` tag, so the helper does the same. It reads `/v1/me/library/playlists` with
`extend[library-playlists]=tags`, 100 at a time and at most 1,000 playlists, from `amp-api.music.apple.com` and then from
`api.music.apple.com` if that fails. It then reads `/v1/me/library/playlists/<id>/tracks`. A later page reuses the id, a first
page looks again, and signing out forgets it. With no tagged playlist the answer is `api-failed` with status 404. A tagged
playlist with no songs, and a page behind the last song, which Apple answers with 404, is an empty page. The host reads the
whole list, 100 songs at a time and up to 2,000. When a page has no usable `next` link, it goes on behind the last entry until
Apple's total or an empty page. This is undocumented and can stop working.

### Empty playlists

Apple answers 404 for the songs of a library playlist that has none, and for one that was deleted. After a 404 for `libraryPlaylistTracks`
the helper reads `/v1/me/library/playlists/<id>` once: an empty page when it is there, status 404 when it is not.

### Writes

Everything above only reads. A write is a command of its own with checked fields; there is no command that takes a method, a body or a
path for one, and `apiRequest` stays a GET.

| command | fields | Apple request |
|---|---|---|
| `favoriteAdd` | `type` is `songs`, `albums`, `playlists` or `artists`; `id` is one catalog id of 1 to 64 characters in the form above | `POST /v1/me/favorites?ids[<type>]=<id>` |
| `favoriteRemove` | the same fields as `favoriteAdd` | `DELETE /v1/me/favorites?ids[<type>]=<id>` |
| `playlistAdd` | `id` is one library playlist id in the form above; `songs` is 1 to 100 catalog ids of at most 64 characters | `POST /v1/me/library/playlists/<id>/tracks` with `{"data":[{"id","type":"songs"},...]}` |
| `playlistCreate` | `name` is 1 to 100 characters without control characters or outer spaces; `songs` is 0 to 100 catalog ids | `POST /v1/me/library/playlists` with `{"attributes":{"name"},"relationships":{"tracks":{"data":[...]}}}`, without `relationships` when there are no songs |
| `playlistRemoveSong` | `id` as above; `song` is one library song id in the same form | `DELETE /v1/me/library/playlists/<id>/tracks?ids[library-songs]=<song>&mode=all` |
| `playlistRename` | `name` as in `playlistCreate`; `description` is at most 4000 characters and may have line breaks; `isPublic` is a boolean | `PATCH /v1/me/library/playlists/<id>` with `{"attributes":{"name","description","isPublic"}}`, and `?with=shared` when public |
| `playlistDelete` | `id` as above | `DELETE /v1/me/library/playlists/<id>` |
| `playlistReorder` | `entries` is everything the playlist holds in its new order, 2 to 500 library ids; `videos` are the places of the music videos in it, rising | `PUT /v1/me/library/playlists/<id>/tracks` with `{"data":[{"id","type"},...]}`, where `type` is `library-songs` or `library-music-videos` |
| `libraryAdd` | `type` is `songs` or `albums`; `ids` is 1 to 100 catalog ids | `POST /v1/me/library?ids[<type>]=<id>,<id>` |

Apple does not document the requests behind `favoriteRemove`, `playlistRemoveSong`, `playlistRename`, `playlistDelete` and `playlistReorder`. Its web player sends
them, so they can change without notice. Each is a command of its own, so nothing that adds can turn into one that removes. The host reads a
playlist's description and visibility right before a rename and sends them back unchanged, because Apple may drop what is left out. One that
Apple did not name is left out, not guessed. An entry that is missing from `playlistReorder` would leave the playlist, so the host reads the
whole playlist right before it and only moves an entry in what it read.

The helper sends a write once and never repeats it. It answers with an `apiResult` that carries the command's `replyTo`:

- `{ok:true, data:{}}`: Apple took the request. Apple's body is not passed on. Apple answers 202 and leaves out ids it cannot add without
  saying so.
- `{ok:false, code:"api-failed", status}`: Apple refused it. Status 401 also stands for "nobody is signed in", and then nothing was sent.
- `{ok:false, code:"api-failed"}` with no `status`: the request failed on the way, so Apple may have taken it or not. The host treats an
  answer that never comes the same way. It does not send the write again. After a `favoriteAdd` or `favoriteRemove` for a song it reads
  the song's `inFavorites` once, and after a `playlistAdd` it reads the playlist and looks for the songs at its end.

Ordering: `setQueue`, `play`, `pause`, `next`, `previous`, `seek` and `volume` run one at a time in the order they arrive. Each waits for the
one before it to finish, so `seek` then `play` does not overlap and a `pause` sent during a slow `seek` takes effect after it. A command that
has not answered 15 seconds after it started is given up on and the next one starts, a `seek` after 3 seconds. The order is guaranteed between commands that complete
or fail. A command given up on may still finish in the background, because the player library cannot cancel a call, so its effect can land
after the next command has started. At most 32 of these commands wait at once: the 33rd is answered at once with `error{code:"busy"}` and its
`replyTo`, and is not run. `authorize`, `signOut`, `apiRequest`, `browseRequest`, `songLyrics`, `stationTracks`, the writes, `getState`, `configure` and `retryCdm` are not queued behind them.

## Events

| op | payload |
|---|---|
| `ready` | `{cdm:"ready"\|"unavailable", reason?, cdmVersion?, helperVersion, electron, musickit:"loading"\|"loaded"\|"unavailable", musickitVersion?}`. Sent again whenever it changes. `reason` is `no-components-api`, `timeout` or `rejected`. The CDM wait has a 30 s limit, so the helper never hangs. |
| `authStatus` | `{configured, state:"signedOut"\|"authorizing"\|"signedIn"\|"failed", reason?}`. The final state of an `authorize` or a `signOut` carries `replyTo` set to that command's id, so the host can tell a late answer to an attempt it already ended. So does the answer to a `getState`, which is no news about the account. `signedIn` in answer to a `signOut` means Apple's script refused it. |
| `token` | `{source:"web"\|"server"\|"stored", expiresInS?}`. Sent before a `configure` is answered: whose developer token the player gets, and how many seconds the web player's or the server's stays valid. Never the token. |
| `signInWindow` | `{state:"open"\|"closed"}`. Whether an Apple sign-in window is open, whoever asked for it. Sent after every `ready`, right before a window opens and after it closed. No address and nothing about the account. |
| `state` | `{playback, volume, index}` with `playback` one of `idle loading playing paused stopped ended seeking waiting stalled completed` |
| `nowPlaying` | `{id,title,artist,album,durationMs,artworkUrl}` or `{id:null}`. `artworkUrl` is https on `*.mzstatic.com` or null; an address that is not, or is over 512 characters, is sent as null and the rest of the event is kept. |
| `time` | `{s, durationS?}`, at most 4 per second. `s` is to the millisecond, from the element that plays the song, while it is within a second of MusicKit's whole seconds. A song that MusicKit runs into by itself goes on in the same element, so where it began there is taken off |
| `queue` | `{index, items:[{id,title,artist,durationMs}]}` |
| `error` | `{code, message}`, message scrubbed and at most 200 characters. `replyTo` is set when it answers a command. |
| `apiResult` | `{ok, status?, data?, code?}` |
| `outputStatus` | `{seq, ok}`. Whether the page plays on the output of the `output` command numbered `seq`. False when it cannot find or use that device and plays on the default. Sent again when the answer changes, for example when the device is unplugged. |

Error codes: `bad-json bad-envelope bad-version unknown-op bad-payload too-large rate-limited cdm-unavailable player-not-ready musickit-unavailable not-configured already-configured configure-failed auth-failed playback-failed api-failed response-too-large response-filtered request-blocked csp-violation player-load-failed player-crashed bad-event busy internal queue-not-loaded no-token token-rejected equalizer-failed`.

`token-rejected` means that Apple refuses the developer token the player is using. The helper sends it at most once per
`configure`, after a 401 or 403 from Apple's API and only when Apple's own token test says the same about the token alone. The
host then restarts the helper at a quiet moment, and the new run reads the web player's token again.

`--token-server=https://<host>` is a start argument, passed only by a host built with a backup token server. Only a bare https
origin outside `apple.com` counts. The helper asks `GET /v1/token` there when the web player's token is missing, refused or
not found within 8 seconds, and takes `{token, expiresAt}`. With that token the player keeps its own `Origin` and
`Referer`, and `editorial` extensions are left out of catalog reads.

`player-load-failed` means the player page itself failed to load: the host treats it as a lost page and loads the page
again. A `play` refused because the last `setQueue` failed or has not confirmed yet is answered with
`error{code:"queue-not-loaded"}` (and `replyTo`) instead. That refusal is not a page failure: the page and the sign in stay
as they are, and the failed `setQueue` already reported why with its own `playback-failed`.

A `playback-failed` message starts with MusicKit's own error reason when it has one, for example
`CONTENT_RESTRICTED: Content restricted`. For `CONTENT_RESTRICTED` it ends with `[web restrictions flag on]` or
`[web restrictions flag off]`: MusicKit's restrictions flag for the signed-in account on the web (`restrictedEnabled`).
With the flag on, MusicKit itself removes explicit songs from a queue before asking Apple for them. Neither part carries
a token or any account data. Without a reason the message is one word of a closed list, such as `network` or `AbortError`,
else `unknown`. The host keeps only that code in its log.

The helper forces that flag off as Cider does: it sets MusicKit's storekit `_restrictedEnabled` to false after configure,
after authorization, and before every `setQueue`. Explicit songs are therefore not removed client-side, and Apple's
server remains the authority: a song it refuses still fails as `CONTENT_RESTRICTED`, ending with
`[web restrictions flag off]`. Forcing the flag reads or writes no stored answer, token or account data.

Refusals that answer a command carry its id, so a host that waits for one request never has to wait out its timeout:

- **Too large:** an `apiRequest` or `browseRequest` answer over 250 KiB (UTF-8 bytes of the event as the page sends it, below the 256 KiB event limit) is not sent. The page sends `error{code:"response-too-large"}` with the command's `replyTo` instead. The size is measured where the command id is known, in the player controller, and the id is never read out of the oversized text. An event that still arrives over 256 KiB from the page is refused as `error{code:"too-large"}` with no `replyTo`, which can only happen for events that answer no command.
- **Rate limited:** a command refused by the 240 burst, 120 per second limit is answered with `error{code:"rate-limited"}`. It is not parsed, but its id is read from the fixed start of the line the host writes, `{"v":1,"id":<n>,"op":"` (the first 40 characters, no other layout), so the refusal carries `replyTo` whenever the line starts that way.

No event can carry a credential: events with extra fields are dropped, and any event whose text looks like a JWT or a 200 character base64 run is dropped. A dropped `apiResult` is answered with `error{code:"response-filtered"}` (and `replyTo`), so the host can tell filtering from `bad-event` (malformed) and `response-too-large`. When only some library album, artist or playlist items of an `apiResult`'s `data.data` list look like that, those items are left out and the rest is sent. Songs are never left out.

## Network policy

Enforced in `main.js` with `webRequest.onBeforeRequest`, from the table in `lib/allowlist.js`. Anything else is cancelled and reported once as `error{code:"request-blocked"}` with host and type only.

| Host | Use | Status |
|---|---|---|
| `js-cdn.music.apple.com` (`/musickit/`) | MusicKit JS | recorded in P0 |
| `js-cdn.music.apple.com` (`/hls.js/`, scripts only) | the HLS player and stream reporter MusicKit loads at play time | confirm in P1 |
| `activate.apple.com` | sign-in hand-off page | confirm in P1 |
| `www.apple.com` (stylesheets and fonts only) | sign-in page assets | confirm in P1 |
| `buy.itunes.apple.com`, `p<number>-buy.itunes.apple.com` | sign-in commerce and MusicKit token check; `p` plus one to three digits and a dash | confirm in P1 |
| `authorize.music.apple.com`, `idmsa.apple.com`, `appleid.apple.com`, `appleid.cdn-apple.com` | sign-in popup | confirm in P1 |
| `api.music.apple.com` | catalog and library API | confirm in P1 |
| `amp-api.music.apple.com` | catalog reads with an `editorial` extension, `songLyrics` | confirm in P1 |
| `*.itunes.apple.com` | licence and media | confirm in P1, narrow to the recorded hosts |
| `*.mzstatic.com` | artwork (images) | confirm in P1 |
| `update.googleapis.com`, `clients2.google.com`, `*.gvt1.com`, `dl.google.com` | Widevine component updater, browser process only | confirm in P1 |

The player page CSP is built from the same table (`buildCsp()`): `default-src 'none'`, `script-src 'self' https://js-cdn.music.apple.com`, `media-src 'self' blob:` plus the table's media hosts (a preview or plain asset plays from an https `src`), no inline script or style, no frames.

The hidden player's requests to `api.music.apple.com`, `amp-api.music.apple.com` and `*.itunes.apple.com` are sent with the web player's
`Origin` and `Referer` (`https://music.apple.com`), which Apple requires for its token, and the answers are made readable for the
player page. Frame navigations and the sign in popup are never changed.

The web player's token is read in a second session, `apple-token`. It is in memory only, no window uses it, and it reaches only
`https://music.apple.com/<cc>/new` or `/browse`, that site's `/assets/*.js`, and `https://api.music.apple.com/v1/test`.

## Windows

- Player: hidden, sandboxed, context isolated, no Node, no devtools, preload exposes `send(event)` and `onCommand(cb)` only. IPC senders are checked against the player frame.
- `window.open` is allowed only for an Apple auth host, from the player page, one popup at a time. The popup is sandboxed, shares the player session, and uses `popup-preload.js` only (it sets the `ac` sessionStorage key on Apple's authorize page and exposes nothing). It may only navigate to auth hosts.
- The player may only navigate to its own pages. Permissions: only `mediaKeySystem` and `speaker-selection` (listing output devices and playing on one; not the microphone), and only for the player page.
- Every other web contents starts with no webviews and a deny-all `window.open`. Every download on `persist:apple` and on the default session is cancelled.
- The sign-in popup is brought to the front and flashes the taskbar until it has focus.
- Chromium is started with `--disable-features=HardwareMediaKeyHandling,MediaSessionService` (the same list as `banana_os::CHROMIUM_DISABLE_MEDIA_FEATURES`), so it does not take the media keys from Banana, on Windows or on a Mac.
