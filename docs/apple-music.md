# Apple Music

## Status

Apple Music support is written and covered by tests, but it is switched off in every build. Nothing in Banana starts the helper. The tests use fakes and synthetic Apple data. Nobody has played music with a live Apple Music account through Banana.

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
flowchart LR
    router[Router<br/>banana-host] -->|AppleRequest| worker[Apple worker<br/>banana-desktop]
    worker -->|AppleEvent| router
    worker --> supervisor[Supervisor<br/>banana-apple]
    supervisor -->|NDJSON on stdin| helper[Helper<br/>Electron and MusicKit JS]
    helper -->|NDJSON on stdout| supervisor
    helper --> apple[(Apple servers)]
```

- **Protocol.** Commands include `configure`, `authorize`, `setQueue`, `play`, `seek` and `apiRequest`, and events include `ready`, `authStatus`, `state`, `nowPlaying` and `apiResult`. Unknown keys and operations are rejected on both sides. See `apps/apple-player/PROTOCOL.md` for the full list, the limits and the error codes.
- **Network policy.** The helper cancels every request to a host outside the table in `apps/apple-player/lib/allowlist.js`. Several hosts there are still marked to confirm with a real developer token.
- **Supervision.** `banana-apple`'s `machine.rs` is a pure state machine for the helper's life: wait for `ready`, configure once per run, restart with backoff after a crash, renew the token through a planned restart, and give up after a set number of restarts until the user retries. `supervisor.rs` runs it on one thread. Each helper process is put in a Windows job object so it cannot outlive Banana.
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

Two constants keep Apple Music off:

- `APPLE_ROUTE_READY` in `crates/banana-desktop/src/core_thread.rs` turns on the router's Apple route, the Settings card, the search section and Apple queue rows.
- `APPLE_HOST_ENABLED` in `crates/banana-apple/src/lib.rs` allows Banana to start the helper.

They must flip together in one commit, and tests check that they agree. While they are off, the `dormant` test in `banana-apple` fails if any crate or interface file outside `crates/banana-desktop/src/apple/` names `banana-apple`. The desktop's `apple` module carries `#[allow(dead_code)]` for the same reason, so the compiler does not warn about unused Apple code. Check for callers by hand before you call Apple code dead.

When the gates are on, `plan` in `crates/banana-desktop/src/apple/wiring.rs` decides at startup what this run can do. The helper starts only if both gates are on, the helper is found and a usable developer token is stored.

- **Finding the helper.** A release build looks for `apple-player\electron.exe` and `apple-player\app` next to `banana.exe`. A debug build with the `apple-dev` feature uses `apps/apple-player` and the Electron build that `npm run setup` downloaded.
- **The developer token.** The owner mints it with `apps/apple-player/scripts/mint-token.mjs` and pipes it into the `banana-musickit-token` binary, which stores it in Windows Credential Manager. The private key that signs the token never reaches Banana, and the token is never written to a file.

## Covers

Apple covers reach the page through the same `/art/` route as local covers, never as Apple URLs. `crates/banana-desktop/src/apple/art_registry.rs` keeps track of which cover belongs to which Apple item:

- A cover is downloaded once per image address and shared by every item that uses it, for example the songs of one album.
- The page receives an opaque token and a revision for each cover, and asks for the covers it is showing. The worker downloads those first and tells the page when each one is ready.
- Records and bytes are bounded. A cover pushed out of memory can be found and downloaded again, and everything is dropped when the account changes.

Addresses, ids and tokens never appear in logs. A test in `crates/banana-desktop/src/apple/worker/tests/diagnostics.rs` scans every worker module for Debug formatting in log lines.
