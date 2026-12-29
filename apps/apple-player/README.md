# Banana Apple player

A hidden castLabs Electron (ECS) helper that runs Apple's MusicKit JS for Banana and takes commands over stdio. Slice 1: the helper only, no host wiring yet.

## What it does

- Serves its own player page at `banana-apple://player` (fixed origin, partition `persist:apple`) and loads MusicKit JS live from `js-cdn.music.apple.com`.
- Reads one JSON command per line on stdin, writes one JSON event per line on stdout. See `PROTOCOL.md`.
- Reads the developer token of Apple's web player from music.apple.com, asks a backup token server when the host was built with one, and falls back to the one the host sends (`lib/webtoken.js`, `docs/apple-music.md`). Tokens stay in memory. The music user token never leaves MusicKit.

## Run

```
npm run setup        # npm ci, fresh download of the pinned ECS build, verify the zip pin and all dist files
npm run verify-dist  # check a dist/ folder against the pinned manifest (tools/windows/package.ps1 runs it too)
npm test           # plain node, no Electron needed
npm start -- --data-dir=C:\path\to\data
```

`BANANA_APPLE_DATA_DIR` or `--data-dir` sets the data folder (default `%LOCALAPPDATA%\Banana\apple-player`). On a Mac the helper closes it to other users each time it starts, and ends with exit code 4 when it can't (`lib/profile.js`). `BANANA_APPLE_MUTE=1` mutes every window, for tests.

## Pinned build

| Item | Value |
|---|---|
| ECS tag | `v45.5.0+wvcus` (Electron 45.5.0) |
| Resolved commit | `8e5ec3a25bf03b02c8bb6a67712b7982e9affaca` |
| Installer zip SHA-256 | `395da63f026e8327dee5dde28f493290ffd8ef6fa7b428dc46fbcd5ab9913dc5` |
| The same for a Mac with Apple silicon | `5c711801edb571493a88c7810496b7c0fbf7b17d190abfc473fd60ca19e6134e` |

## Main files

`main.js` (windows, policy, stdio), `preload.js` (the two-function bridge), `web/` (player page), `lib/protocol.js`, `lib/allowlist.js`, `lib/webtoken.js`, `lib/ndjson.js`, `lib/cdm.js` (pure, tested), `scripts/setup.mjs`, `scripts/stage.mjs` (the packaged layout and its hash list, see `docs/windows-installer.md`).

## Known limits

- Unverified until P1 (needs a real developer token): Apple hosts marked `confirm-p1` in `lib/allowlist.js`, MusicKit call details, and whether Apple accepts this origin.
- The helper must be EVS-signed for production Widevine licences; an unsigned build reports `PLATFORM_TAMPERED`. Signing belongs to the release step.
- No node_modules in git. The Widevine CDM is downloaded at runtime, not shipped.
