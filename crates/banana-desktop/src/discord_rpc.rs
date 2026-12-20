//! Local Discord Rich Presence over Discord's named pipe (`\\?\pipe\discord-ipc-0`..`9`).
//!
//! Runs on its own thread with a single coalescing state slot, so the core thread and playback never block on pipe I/O.
//! Local only: no network calls, no tokens, no bot accounts and no secrets. When Discord is not running or closes the
//! pipe, the worker stays quiet and tries again lazily on a slow timer while the setting is on.

use banana_core::session::QueueSnapshot;
use serde_json::{Map, Value, json};
use std::{
    io::{self, Read, Write},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Standard Discord local IPC opcodes.
const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;
const OP_PING: u32 = 3;
const OP_PONG: u32 = 4;

/// Maximum frames read while waiting for one RPC reply (skips/answers pings).
const MAX_REPLY_FRAMES: usize = 16;
/// Maximum time `Drop` waits for the RPC worker thread before detaching so quit cannot hang on a frozen pipe.
const STOP_JOIN_TIMEOUT: Duration = Duration::from_millis(500);
/// Drift threshold (seconds) above which a playing position update counts as a seek or Repeat One restart.
const SEEK_DRIFT_SECS: u64 = 2;

/// Hard cap on any reply read from the local pipe.
const MAX_FRAME_BYTES: usize = 64 * 1024;
/// Discord enforces a 128-character limit on activity text fields.
const MAX_FIELD_CHARS: usize = 128;
/// Discord rejects single-character `details` or `state` strings.
const MIN_FIELD_CHARS: usize = 2;
/// Slow lazy retry interval while Discord is not running and the switch is on.
const RECONNECT_INTERVAL: Duration = Duration::from_secs(15);
/// Pipe indices Discord probes (`discord-ipc-0` through `discord-ipc-9`).
const PIPE_SLOTS: u8 = 10;

/// Public Discord application ID, if supplied at build time (`BANANA_DISCORD_CLIENT_ID`).
/// No secret, token, or bot account is used or stored.
pub(crate) fn configured_client_id() -> Option<&'static str> {
    option_env!("BANANA_DISCORD_CLIENT_ID")
        .map(str::trim)
        .filter(|id| !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_digit()))
}

/// Snapshot of what Banana wants shown in Discord, built strictly from data already in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PresenceTrack {
    pub(crate) title: String,
    pub(crate) artist: String,
    pub(crate) album: Option<String>,
    pub(crate) playing: bool,
    pub(crate) elapsed_ms: Option<u32>,
    pub(crate) duration_ms: Option<u32>,
}

/// Extracts presence metadata from the live queue snapshot without making any provider calls.
/// Works for local tracks, Apple Music, and SoundCloud using whatever metadata Banana already holds.
pub(crate) fn presence_from_snapshot(snapshot: &QueueSnapshot) -> Option<PresenceTrack> {
    let QueueSnapshot::Open {
        current: Some(entry),
        playing,
        position_ms,
        ..
    } = snapshot
    else {
        return None;
    };
    let track = &entry.entry.track;
    let title = track.title.as_str().trim().to_owned();
    let artist = track.artist.as_str().trim().to_owned();
    if title.is_empty() && artist.is_empty() {
        return None;
    }
    let album = track
        .album
        .as_ref()
        .map(|a| a.as_str().trim().to_owned())
        .filter(|a| !a.is_empty());
    Some(PresenceTrack {
        title,
        artist,
        album,
        playing: *playing,
        elapsed_ms: if *playing { Some(*position_ms) } else { None },
        duration_ms: track.duration_ms.filter(|ms| *ms > 0),
    })
}

/// Truncates a string to at most `max_chars` Unicode scalars.
fn clamp_chars(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_owned();
    }
    trimmed.chars().take(max_chars).collect()
}

/// Builds a Discord `SET_ACTIVITY` payload. Unknown or too-short fields are omitted rather than filled with placeholders.
pub(crate) fn activity_payload(
    track: Option<&PresenceTrack>,
    pid: u32,
    nonce: u64,
    now_unix_secs: u64,
) -> Value {
    let activity = track.and_then(|t| {
        let mut obj = Map::new();
        let details = clamp_chars(&t.title, MAX_FIELD_CHARS);
        if details.chars().count() >= MIN_FIELD_CHARS {
            obj.insert("details".into(), Value::String(details));
        }

        let mut parts: Vec<String> = Vec::new();
        if !t.artist.is_empty() {
            parts.push(t.artist.clone());
        }
        if let Some(album) = &t.album
            && !album.is_empty()
        {
            parts.push(album.clone());
        }
        let state_raw = if t.playing {
            if parts.is_empty() {
                "Playing".to_owned()
            } else {
                parts.join(" \u{00b7} ")
            }
        } else if parts.is_empty() {
            "Paused".to_owned()
        } else {
            format!("{} \u{00b7} Paused", parts.join(" \u{00b7} "))
        };
        let state = clamp_chars(&state_raw, MAX_FIELD_CHARS);
        if state.chars().count() >= MIN_FIELD_CHARS {
            obj.insert("state".into(), Value::String(state));
        }

        if obj.is_empty() {
            return None;
        }

        if t.playing
            && let Some(elapsed_ms) = t.elapsed_ms
        {
            let elapsed_secs = u64::from(elapsed_ms / 1000);
            let start = now_unix_secs.saturating_sub(elapsed_secs);
            let mut ts = Map::new();
            ts.insert("start".into(), json!(start));
            if let Some(dur_ms) = t.duration_ms
                && dur_ms > elapsed_ms
            {
                let remaining_secs = u64::from((dur_ms - elapsed_ms) / 1000);
                ts.insert(
                    "end".into(),
                    json!(now_unix_secs.saturating_add(remaining_secs)),
                );
            }
            obj.insert("timestamps".into(), Value::Object(ts));
        }

        Some(Value::Object(obj))
    });

    json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": activity,
        },
        "nonce": nonce.to_string(),
    })
}

/// Encodes one Discord IPC frame (`[opcode: u32 LE][len: u32 LE][json bytes]`).
pub(crate) fn encode_frame(opcode: u32, payload: &Value) -> io::Result<Vec<u8>> {
    let body = serde_json::to_vec(payload)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    let len = u32::try_from(body.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "frame too large"))?;
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&opcode.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

/// Reads and validates one Discord IPC frame from `reader`.
pub(crate) fn read_frame(reader: &mut impl Read) -> io::Result<(u32, Value)> {
    let mut header = [0u8; 8];
    reader.read_exact(&mut header)?;
    let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "discord ipc frame exceeds cap",
        ));
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    let value: Value = serde_json::from_slice(&body)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    Ok((opcode, value))
}

fn pipe_path(slot: u8) -> String {
    format!(r"\\?\pipe\discord-ipc-{slot}")
}

/// Opens the first available Discord named pipe (`\\?\pipe\discord-ipc-0`..`9`) on Windows.
#[cfg(windows)]
fn open_discord_pipe() -> Option<std::fs::File> {
    for slot in 0..PIPE_SLOTS {
        if let Ok(file) = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe_path(slot))
        {
            return Some(file);
        }
    }
    None
}

#[cfg(not(windows))]
fn open_discord_pipe() -> Option<std::fs::File> {
    None
}

fn read_reply(pipe: &mut (impl Read + Write), expected_nonce: Option<&str>) -> io::Result<Value> {
    for _ in 0..MAX_REPLY_FRAMES {
        let (op, reply) = read_frame(pipe)?;
        match op {
            OP_CLOSE => {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionReset,
                    "discord closed pipe",
                ));
            }
            OP_PING => {
                let pong = encode_frame(OP_PONG, &reply)?;
                pipe.write_all(&pong)?;
                pipe.flush()?;
            }
            OP_FRAME => match expected_nonce {
                None => return Ok(reply),
                Some(want) if reply.get("nonce").and_then(Value::as_str) == Some(want) => {
                    return Ok(reply);
                }
                Some(_) => {
                    // Ignore unrelated frames (e.g., DISPATCH events) until the matching reply arrives.
                }
            },
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected discord ipc opcode",
                ));
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "too many frames without matching reply",
    ))
}

fn send_handshake(pipe: &mut (impl Read + Write), client_id: &str) -> io::Result<()> {
    let hello = json!({"v": 1, "client_id": client_id});
    let frame = encode_frame(OP_HANDSHAKE, &hello)?;
    pipe.write_all(&frame)?;
    pipe.flush()?;
    read_reply(pipe, None).map(|_| ())
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn send_activity(
    pipe: &mut (impl Read + Write),
    track: Option<&PresenceTrack>,
    nonce: u64,
    now_unix: u64,
) -> io::Result<()> {
    let payload = activity_payload(track, std::process::id(), nonce, now_unix);
    let frame = encode_frame(OP_FRAME, &payload)?;
    pipe.write_all(&frame)?;
    pipe.flush()?;
    let nonce_str = nonce.to_string();
    read_reply(pipe, Some(&nonce_str)).map(|_| ())
}

/// Coalesced state passed from the core thread to the Discord RPC thread.
#[derive(Default)]
struct SharedState {
    enabled: bool,
    track: Option<PresenceTrack>,
    stop: bool,
    version: u64,
}

/// Background worker that owns the optional Discord IPC named pipe.
pub(crate) struct DiscordPresence {
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl DiscordPresence {
    /// Starts the background worker only when a build-time client ID is configured.
    pub(crate) fn start() -> Self {
        let client_id = configured_client_id().map(str::to_owned);
        if client_id.is_none() {
            return Self {
                shared: Arc::new((Mutex::new(SharedState::default()), Condvar::new())),
                thread: None,
            };
        }
        Self::start_with(client_id, Box::new(open_discord_pipe), RECONNECT_INTERVAL)
    }

    pub(crate) fn start_with<P: Read + Write + Send + 'static>(
        client_id: Option<String>,
        opener: Box<dyn FnMut() -> Option<P> + Send>,
        reconnect_interval: Duration,
    ) -> Self {
        let shared = Arc::new((Mutex::new(SharedState::default()), Condvar::new()));
        let worker_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("banana-discord-rpc".into())
            .spawn(move || run_worker(worker_shared, client_id, opener, reconnect_interval))
            .ok();
        Self { shared, thread }
    }

    /// Updates the desired state without ever blocking on the pipe.
    pub(crate) fn update(&self, enabled: bool, track: Option<PresenceTrack>) {
        let (lock, cv) = &*self.shared;
        let mut state = match lock.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if state.enabled == enabled && state.track == track {
            return;
        }
        state.enabled = enabled;
        state.track = if enabled { track } else { None };
        state.version = state.version.wrapping_add(1);
        cv.notify_one();
    }
}

impl Drop for DiscordPresence {
    fn drop(&mut self) {
        {
            let (lock, cv) = &*self.shared;
            let mut state = match lock.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            state.stop = true;
            state.enabled = false;
            state.track = None;
            state.version = state.version.wrapping_add(1);
            cv.notify_one();
        }
        if let Some(handle) = self.thread.take() {
            // Bounded wait so a frozen Discord pipe can never block quit indefinitely.
            let deadline = Instant::now() + STOP_JOIN_TIMEOUT;
            while !handle.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            if handle.is_finished() {
                let _ = handle.join();
            }
        }
    }
}

/// Computes the Unix start second for a playing track when elapsed time is known.
fn start_second(track: &Option<PresenceTrack>, now_unix: u64) -> Option<u64> {
    let t = track.as_ref()?;
    if !t.playing {
        return None;
    }
    let elapsed_ms = t.elapsed_ms?;
    Some(now_unix.saturating_sub(u64::from(elapsed_ms / 1000)))
}

/// Returns true when the desired track differs from what was last sent (including seeks / Repeat One restarts).
fn needs_update(
    sent_once: bool,
    last_sent: &Option<PresenceTrack>,
    last_sent_start: Option<u64>,
    next: &Option<PresenceTrack>,
    now_unix: u64,
) -> bool {
    if !sent_once || comparable_track(next) != comparable_track(last_sent) {
        return true;
    }
    match (last_sent_start, start_second(next, now_unix)) {
        (Some(prev), Some(curr)) => prev.abs_diff(curr) > SEEK_DRIFT_SECS,
        (None, Some(_)) | (Some(_), None) => true,
        (None, None) => false,
    }
}

fn comparable_track(track: &Option<PresenceTrack>) -> Option<(&str, &str, Option<&str>, bool)> {
    track.as_ref().map(|t| {
        (
            t.title.as_str(),
            t.artist.as_str(),
            t.album.as_deref(),
            t.playing,
        )
    })
}

fn run_worker<P: Read + Write + Send + 'static>(
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    client_id: Option<String>,
    mut opener: Box<dyn FnMut() -> Option<P> + Send>,
    reconnect_interval: Duration,
) {
    let mut pipe: Option<P> = None;
    let mut last_sent: Option<PresenceTrack> = None;
    let mut last_sent_start: Option<u64> = None;
    let mut sent_once = false;
    let mut nonce: u64 = 1;
    let mut next_connect = Instant::now();

    loop {
        let now_unix = unix_now_secs();
        let (enabled, track, stop) = {
            let (lock, cv) = &*shared;
            let mut state = match lock.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            if !state.stop && client_id.is_none() {
                // No client ID configured: sleep cleanly until stopped or updated, never busy-loop.
                let seen = state.version;
                state = cv
                    .wait_while(state, |s| !s.stop && s.version == seen)
                    .unwrap_or_else(|e| e.into_inner());
            } else if !state.stop && pipe.is_none() && state.enabled {
                let now = Instant::now();
                if now < next_connect {
                    let wait = next_connect.saturating_duration_since(now);
                    let seen = state.version;
                    let (guard, _) = cv
                        .wait_timeout_while(state, wait, |s| !s.stop && s.version == seen)
                        .unwrap_or_else(|e| e.into_inner());
                    state = guard;
                }
            } else if !state.stop
                && (state.enabled == pipe.is_some())
                && (!state.enabled
                    || !needs_update(
                        sent_once,
                        &last_sent,
                        last_sent_start,
                        &state.track,
                        now_unix,
                    ))
            {
                let seen = state.version;
                state = cv
                    .wait_while(state, |s| !s.stop && s.version == seen)
                    .unwrap_or_else(|e| e.into_inner());
            }
            (state.enabled, state.track.clone(), state.stop)
        };

        if !enabled || stop {
            if let Some(mut handle) = pipe.take() {
                let _ = send_activity(&mut handle, None, nonce, unix_now_secs());
                nonce = nonce.wrapping_add(1);
            }
            last_sent = None;
            last_sent_start = None;
            sent_once = false;
            if stop {
                break;
            }
            continue;
        }

        let Some(id) = client_id.as_deref() else {
            continue;
        };

        if pipe.is_none() {
            if Instant::now() < next_connect {
                continue;
            }
            match opener() {
                Some(mut handle) => {
                    if send_handshake(&mut handle, id).is_ok() {
                        pipe = Some(handle);
                        sent_once = false;
                        last_sent_start = None;
                    } else {
                        next_connect = Instant::now() + reconnect_interval;
                        continue;
                    }
                }
                None => {
                    next_connect = Instant::now() + reconnect_interval;
                    continue;
                }
            }
        }

        let send_unix = unix_now_secs();
        if !needs_update(sent_once, &last_sent, last_sent_start, &track, send_unix) {
            continue;
        }

        if let Some(handle) = pipe.as_mut() {
            if send_activity(handle, track.as_ref(), nonce, send_unix).is_ok() {
                nonce = nonce.wrapping_add(1);
                last_sent_start = start_second(&track, send_unix);
                last_sent = track;
                sent_once = true;
            } else {
                // Pipe closed or errored: drop quietly and reconnect lazily later.
                pipe = None;
                last_sent = None;
                last_sent_start = None;
                sent_once = false;
                next_connect = Instant::now() + reconnect_interval;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use banana_core::{
        ids::{EntryId, LocalId, TrackIdentity},
        player::Availability,
        queue::{Entry, Origin, RepeatMode},
        session::EntryView,
        track::{PlainText, TrackMeta},
    };
    use std::io::Cursor;

    fn sample_snapshot(
        title: &str,
        artist: &str,
        album: Option<&str>,
        playing: bool,
        position_ms: u32,
        duration_ms: Option<u32>,
    ) -> QueueSnapshot {
        QueueSnapshot::Open {
            rev: 1,
            current: Some(EntryView {
                entry: Entry {
                    id: EntryId::from_raw(1),
                    track: TrackMeta {
                        identity: TrackIdentity::Local(
                            LocalId::try_from("l.0123456789abcdef0123456789abcdef".to_owned())
                                .expect("valid id"),
                        ),
                        library_id: None,
                        title: PlainText::sanitize(title),
                        artist: PlainText::sanitize(artist),
                        album: album.map(PlainText::sanitize),
                        duration_ms,
                    },
                    origin: Origin::Pick,
                },
                availability: Availability::Confirmed,
                art_url: None,
            }),
            playing,
            play_pending: false,
            position_ms,
            picks: Vec::new(),
            lane: Vec::new(),
            tail: Vec::new(),
            lane_source: None,
            upcoming_count: 0,
            next_two_confirmed: false,
            shuffle: false,
            repeat: RepeatMode::Off,
            undo: None,
            can_next: false,
            can_edit: true,
            has_history: false,
            ever_advanced: false,
        }
    }

    #[test]
    fn frame_round_trip_and_size_cap() {
        let payload = json!({"v": 1, "client_id": "123456"});
        let bytes = encode_frame(OP_HANDSHAKE, &payload).expect("encode");
        let (op, decoded) = read_frame(&mut Cursor::new(&bytes)).expect("decode");
        assert_eq!(op, OP_HANDSHAKE);
        assert_eq!(decoded, payload);

        let mut huge = Vec::new();
        huge.extend_from_slice(&OP_FRAME.to_le_bytes());
        huge.extend_from_slice(&((MAX_FRAME_BYTES as u32) + 1).to_le_bytes());
        assert!(read_frame(&mut Cursor::new(&huge)).is_err());
    }

    #[test]
    fn activity_payload_playing_paused_and_cleared() {
        let playing = sample_snapshot(
            "Midnight City",
            "M83",
            Some("Hurry Up, We're Dreaming"),
            true,
            45_000,
            Some(243_000),
        );
        let track = presence_from_snapshot(&playing).expect("track");
        let payload = activity_payload(Some(&track), 42, 7, 1_000);
        assert_eq!(payload["cmd"], "SET_ACTIVITY");
        assert_eq!(payload["args"]["pid"], 42);
        assert_eq!(payload["args"]["activity"]["details"], "Midnight City");
        assert_eq!(
            payload["args"]["activity"]["state"],
            "M83 \u{00b7} Hurry Up, We're Dreaming"
        );
        assert_eq!(payload["args"]["activity"]["timestamps"]["start"], 955);
        assert_eq!(payload["args"]["activity"]["timestamps"]["end"], 1_198);

        let paused = sample_snapshot("Midnight City", "M83", None, false, 45_000, Some(243_000));
        let p_track = presence_from_snapshot(&paused).expect("paused track");
        let p_payload = activity_payload(Some(&p_track), 42, 8, 1_000);
        assert_eq!(
            p_payload["args"]["activity"]["state"],
            "M83 \u{00b7} Paused"
        );
        assert!(p_payload["args"]["activity"]["timestamps"].is_null());

        let cleared = activity_payload(None, 42, 9, 1_000);
        assert!(cleared["args"]["activity"].is_null());

        let locked = QueueSnapshot::Locked { rev: 2 };
        assert!(presence_from_snapshot(&locked).is_none());

        let unnamed = sample_snapshot("", "", None, true, 0, None);
        assert!(presence_from_snapshot(&unnamed).is_none());
    }

    #[test]
    fn worker_handshakes_updates_clears_and_shuts_down_over_fake_pipe() {
        use std::net::{TcpListener, TcpStream};
        use std::sync::mpsc;

        // Loopback byte stream exercises the exact framing, handshake, activity, clear, and shutdown loop without unsafe.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake server");
        let addr = listener.local_addr().expect("local addr");
        let (tx, rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut pipe, _) = listener.accept().expect("accept client");
            let (op, hello) = read_frame(&mut pipe).expect("read handshake");
            assert_eq!(op, OP_HANDSHAKE);
            assert_eq!(hello["v"], 1);
            assert_eq!(hello["client_id"], "1234567890");
            let ready = encode_frame(OP_FRAME, &json!({"cmd": "DISPATCH", "evt": "READY"}))
                .expect("encode ready");
            pipe.write_all(&ready).expect("write ready");
            pipe.flush().expect("flush ready");

            // Read playing, paused, and clear frames, echoing nonce and verifying PING->PONG on the first reply.
            for idx in 0..3 {
                let (op, msg) = read_frame(&mut pipe).expect("read frame");
                assert_eq!(op, OP_FRAME);
                let nonce = msg["nonce"].clone();
                let _ = tx.send(msg);
                if idx == 0 {
                    let ping = encode_frame(OP_PING, &json!({"k": "hi"})).expect("encode ping");
                    pipe.write_all(&ping).expect("write ping");
                    pipe.flush().expect("flush ping");
                    let (pong_op, pong) = read_frame(&mut pipe).expect("read pong");
                    assert_eq!(pong_op, OP_PONG);
                    assert_eq!(pong["k"], "hi");
                }
                let ack = encode_frame(
                    OP_FRAME,
                    &json!({"cmd": "SET_ACTIVITY", "evt": null, "nonce": nonce}),
                )
                .expect("encode ack");
                pipe.write_all(&ack).expect("write ack");
                pipe.flush().expect("flush ack");
            }
        });

        let presence = DiscordPresence::start_with(
            Some("1234567890".into()),
            Box::new(move || TcpStream::connect(addr).ok()),
            Duration::from_millis(50),
        );

        presence.update(
            true,
            Some(PresenceTrack {
                title: "Track One".into(),
                artist: "Artist One".into(),
                album: Some("Album One".into()),
                playing: true,
                elapsed_ms: Some(12_000),
                duration_ms: Some(180_000),
            }),
        );
        let first = rx
            .recv_timeout(Duration::from_secs(3))
            .expect("playing msg");
        assert_eq!(first["args"]["activity"]["details"], "Track One");
        assert_eq!(
            first["args"]["activity"]["state"],
            "Artist One \u{00b7} Album One"
        );
        assert!(first["args"]["activity"]["timestamps"]["start"].is_number());

        presence.update(
            true,
            Some(PresenceTrack {
                title: "Track One".into(),
                artist: "Artist One".into(),
                album: Some("Album One".into()),
                playing: false,
                elapsed_ms: None,
                duration_ms: Some(180_000),
            }),
        );
        let second = rx.recv_timeout(Duration::from_secs(3)).expect("paused msg");
        assert_eq!(
            second["args"]["activity"]["state"],
            "Artist One \u{00b7} Album One \u{00b7} Paused"
        );
        assert!(second["args"]["activity"]["timestamps"].is_null());

        // Switching off clears the activity.
        presence.update(false, None);
        let third = rx.recv_timeout(Duration::from_secs(3)).expect("clear msg");
        assert!(third["args"]["activity"].is_null());

        drop(presence);
        server.join().expect("server thread");
    }

    #[test]
    fn no_client_id_stays_idle_without_spinning() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = Arc::clone(&calls);
        let presence = DiscordPresence::start_with(
            None,
            Box::new(move || {
                calls_ref.fetch_add(1, Ordering::SeqCst);
                None::<std::net::TcpStream>
            }),
            Duration::from_millis(20),
        );
        presence.update(
            true,
            Some(PresenceTrack {
                title: "Idle Track".into(),
                artist: "Artist".into(),
                album: None,
                playing: true,
                elapsed_ms: Some(1_000),
                duration_ms: Some(120_000),
            }),
        );
        thread::sleep(Duration::from_millis(120));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "opener must never run without client ID"
        );
        drop(presence);
    }

    #[test]
    fn drop_returns_within_bound_when_pipe_hangs() {
        use std::net::{TcpListener, TcpStream};
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind hanging server");
        let addr = listener.local_addr().expect("local addr");
        let (accepted_tx, accepted_rx) = std::sync::mpsc::channel();
        let _server = thread::spawn(move || {
            let (conn, _) = listener.accept().expect("accept");
            let _ = accepted_tx.send(());
            // Hold the connection open and never reply to handshake or clear frames.
            thread::sleep(Duration::from_secs(5));
            drop(conn);
        });
        let presence = DiscordPresence::start_with(
            Some("1234567890".into()),
            Box::new(move || TcpStream::connect(addr).ok()),
            Duration::from_secs(15),
        );
        presence.update(
            true,
            Some(PresenceTrack {
                title: "Hung Track".into(),
                artist: "Artist".into(),
                album: None,
                playing: true,
                elapsed_ms: Some(0),
                duration_ms: Some(60_000),
            }),
        );
        accepted_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("client connected");
        let started = Instant::now();
        drop(presence);
        assert!(
            started.elapsed() < Duration::from_millis(1_500),
            "Drop must detach after its bounded wait instead of hanging on a frozen pipe"
        );
    }

    #[test]
    fn seek_or_restart_triggers_update_while_normal_tick_does_not() {
        let track_a = Some(PresenceTrack {
            title: "Song".into(),
            artist: "Artist".into(),
            album: None,
            playing: true,
            elapsed_ms: Some(10_000),
            duration_ms: Some(200_000),
        });
        let sent_start = start_second(&track_a, 1_000);
        // Normal playback 1 second later: start second is unchanged (991 vs 990).
        let tick = Some(PresenceTrack {
            elapsed_ms: Some(11_000),
            ..track_a.clone().unwrap()
        });
        assert!(!needs_update(true, &track_a, sent_start, &tick, 1_001));
        // Seek backward / Repeat One restart: start second jumps.
        let seek = Some(PresenceTrack {
            elapsed_ms: Some(0),
            ..track_a.clone().unwrap()
        });
        assert!(needs_update(true, &track_a, sent_start, &seek, 1_001));
    }
}
