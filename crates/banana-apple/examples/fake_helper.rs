//! Test double for the Apple Music helper. Only the tests start it; it is never part of Banana.
//!
//! It is started exactly like the real helper: `fake_helper <app_dir> --data-dir=<dir>` with the allowlisted environment. Its
//! behaviour comes from the file `<app_dir>/mode` (first word is the mode, an optional second word is a number), and it
//! leaves evidence in `<app_dir>`: `probe.json` (arguments and environment variable names), `received.log` (one line per
//! command, never a token), `runs` (how many times it was started).

use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::exit;

fn emit(out: &mut impl Write, op: &str, payload: Value, reply_to: Option<u64>) {
    let mut env = json!({"v": 1, "op": op, "payload": payload});
    if let Some(id) = reply_to {
        env["replyTo"] = json!(id);
    }
    let _ = writeln!(out, "{env}");
    let _ = out.flush();
}

fn ready(out: &mut impl Write, cdm: &str, musickit: &str) {
    emit(
        out,
        "ready",
        json!({"cdm": cdm, "helperVersion": "0.0.0-fake", "electron": "45.5.0", "musickit": musickit}),
        None,
    );
}

fn log(dir: &Path, line: &str) {
    if let Ok(mut f) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("received.log"))
    {
        let _ = writeln!(f, "{line}");
    }
}

fn item(id: &str) -> Value {
    json!({"id": id, "title": "T", "artist": "A", "durationMs": 180_000})
}

/// A synthetic catalog song in Apple's resource shape, named after what was asked for.
fn api_song(id: &str, name: &str) -> Value {
    json!({
        "id": id, "type": "songs",
        "attributes": {
            "name": name, "artistName": "Fake Artist", "albumName": "Fake Album", "durationInMillis": 200_000,
            "playParams": {"id": id, "kind": "song"}
        }
    })
}

/// The `apiResult` payload for mode `api-apple`: Apple-shaped data derived from the request, so a test can tell which request a
/// reply belongs to. The search term picks a fault: `unplayable` lists a song without playParams, `notfound` and `limited`
/// answer with an HTTP status, `garbage` answers with data of the wrong shape.
fn api_reply(path: &str, payload: &Value) -> Value {
    let params = &payload["params"];
    let ok = |data: Value| json!({"ok": true, "status": 200, "data": data});
    if path == "/v1/me/storefront" {
        return ok(json!({"data": [{"id": "us", "type": "storefronts"}]}));
    }
    if path.ends_with("/search") {
        let term = params["term"].as_str().unwrap_or("");
        let id = format!("9{}", term.bytes().map(u32::from).sum::<u32>());
        return match term {
            "notfound" => json!({"ok": false, "status": 404, "code": "api-failed"}),
            "limited" => json!({"ok": false, "status": 429}),
            "garbage" => ok(json!({"nope": 1})),
            "unplayable" => ok(json!({"results": {"songs": {"data": [
                {"id": "1", "type": "songs", "attributes": {"name": "No Play Params", "artistName": "Fake Artist"}},
                api_song(&id, term)
            ]}}})),
            _ => ok(json!({"results": {"songs": {"data": [api_song(&id, term)]}}})),
        };
    }
    if let Some(ids) = params["ids"].as_str() {
        let songs: Vec<Value> = ids
            .split(',')
            .map(|i| api_song(i, &format!("Song {i}")))
            .collect();
        return ok(json!({"data": songs}));
    }
    if let Some(id) = path.rsplit_once("/songs/").map(|(_, id)| id) {
        return ok(json!({"data": [api_song(id, &format!("Song {id}"))]}));
    }
    ok(json!({"data": []}))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = PathBuf::from(args.first().cloned().unwrap_or_default());
    let mode_text = fs::read_to_string(dir.join("mode")).unwrap_or_default();
    let mut words = mode_text.split_whitespace();
    let mode = words.next().unwrap_or("normal").to_owned();
    let number: u32 = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);

    let runs = fs::read_to_string(dir.join("runs"))
        .ok()
        .and_then(|t| t.trim().parse::<u32>().ok())
        .unwrap_or(0)
        + 1;
    let _ = fs::write(dir.join("runs"), runs.to_string());
    let mut names: Vec<String> = std::env::vars_os()
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .collect();
    names.sort();
    let _ = fs::write(
        dir.join("probe.json"),
        json!({"args": args, "env": names}).to_string(),
    );

    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    // Electron prints one blank line first.
    let _ = writeln!(out);
    let _ = out.flush();

    match mode.as_str() {
        "exit4" => exit(4),
        "exit5" => exit(5),
        "stderr-crash" => {
            // What a crashing Electron might print: plain text, bidi and control characters, a token, a long blob.
            let token = format!(
                "eyJ{}.{}.{}",
                "a".repeat(20),
                "b".repeat(40),
                "c".repeat(30)
            );
            let blob = "z".repeat(250);
            let _ = writeln!(std::io::stderr(), "GPU process exited unexpectedly");
            let _ = writeln!(
                std::io::stderr(),
                "bidi \u{202E}text\u{2066} and control \u{1b}[0m"
            );
            let _ = writeln!(std::io::stderr(), "Authorization: Bearer {token}");
            let _ = writeln!(std::io::stderr(), "dump {blob}");
            exit(1);
        }
        "never-ready" => loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
        },
        "crash-exit" if runs <= number => {
            ready(&mut out, "ready", "loaded");
            exit(1);
        }
        "stderr-exit0" => {
            // Ends by itself with code 0 before it is ready: not a planned restart.
            let _ = writeln!(std::io::stderr(), "fake helper gave up quietly");
            exit(0);
        }
        "stderr-noise" => {
            // A healthy helper that wrote something to stderr; a clean exit later is a normal end.
            let _ = writeln!(std::io::stderr(), "fake helper noise on stderr");
            ready(&mut out, "ready", "loaded");
        }
        "musickit-unavailable" => {
            ready(&mut out, "ready", "unavailable");
            let _ = std::io::stdin().lock().lines().count();
            exit(0);
        }
        "cdm-unavailable" if runs == 1 => ready(&mut out, "unavailable", "loaded"),
        "oversize" => {
            let _ = writeln!(out, "{}", "x".repeat(300 * 1024));
            let _ = out.flush();
            ready(&mut out, "ready", "loaded");
        }
        "garbage" => {
            for line in [
                "not json".to_owned(),
                r#"{"v":1,"op":"ready","payload":{"cdm":"ready","helperVersion":"1","electron":"1","musickit":"loaded","extra":1}}"#.to_owned(),
                r#"{"v":2,"op":"state","payload":{}}"#.to_owned(),
                r#"{"v":1,"op":"mystery","payload":{}}"#.to_owned(),
            ] {
                let _ = writeln!(out, "{line}");
            }
            let _ = out.flush();
            ready(&mut out, "ready", "loaded");
        }
        "flood-malformed" => {
            for _ in 0..number.max(50) {
                let _ = writeln!(out, "garbage");
            }
            let _ = out.flush();
            ready(&mut out, "ready", "loaded");
        }
        _ => ready(&mut out, "ready", "loaded"),
    }

    let mut configures = 0u32;
    let mut crashed_on_seek = false;
    // Mode `busy-volume N`: refuse the first N volume commands with `busy`.
    let mut volume_refusals = if mode == "busy-volume" {
        number.max(1)
    } else {
        0
    };
    // Mode `failing-volume N`: answer the first N volume commands with a correlated `playback-failed`.
    let mut volume_failures = if mode == "failing-volume" {
        number.max(1)
    } else {
        0
    };
    // Mode `page-crash-fast-playing-busy-volume`: refuse the first volume command of the recreated page as busy.
    let mut restore_volume_refused = false;
    // Mode `api-apple`: answers kept back until `release`.
    let mut held: Vec<(Option<u64>, Value)> = Vec::new();
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let id = msg["id"].as_u64();
        let op = msg["op"].as_str().unwrap_or("").to_owned();
        let payload = &msg["payload"];
        match op.as_str() {
            "configure" => {
                configures += 1;
                let token_len = payload["developerToken"].as_str().map_or(0, str::len);
                log(&dir, &format!("configure tokenlen={token_len}"));
                if mode == "no-token" {
                    emit(
                        &mut out,
                        "error",
                        json!({"code": "no-token", "message": "no developer token"}),
                        id,
                    );
                    continue;
                }
                if mode == "slow-configure" {
                    std::thread::sleep(std::time::Duration::from_millis(u64::from(number.max(1))));
                }
                if let Some(source) = mode.strip_prefix("token-") {
                    emit(
                        &mut out,
                        "token",
                        json!({"source": source, "expiresInS": 86400}),
                        None,
                    );
                    emit(
                        &mut out,
                        "authStatus",
                        json!({"configured": true, "state": "signedIn"}),
                        None,
                    );
                } else {
                    emit(
                        &mut out,
                        "authStatus",
                        json!({"configured": true, "state": "signedOut"}),
                        id,
                    );
                }
                if mode == "restart-once" && runs <= number {
                    std::thread::sleep(std::time::Duration::from_millis(150));
                    exit(1);
                }
                if mode == "exit-later-once" && runs == 1 {
                    let dir = dir.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_secs(2));
                        log(&dir, "exits");
                        exit(1);
                    });
                }
                if mode == "stall-once" && runs == 1 {
                    // The first run stops reading its stdin, so the host's write queue fills up, then it fails.
                    std::thread::sleep(std::time::Duration::from_millis(3000));
                    exit(1);
                }
                if mode.starts_with("page-crash") && configures == 1 {
                    emit(
                        &mut out,
                        "queue",
                        json!({"index": 1, "items": [item("a"), item("b")]}),
                        None,
                    );
                    if mode.starts_with("page-crash-playing-slow")
                        || mode == "page-crash-fast-playing-busy-volume"
                    {
                        emit(
                            &mut out,
                            "state",
                            json!({"playback": "playing", "volume": 1, "index": 1}),
                            None,
                        );
                    }
                    emit(
                        &mut out,
                        "time",
                        json!({"s": 30.5, "durationS": 180.0}),
                        None,
                    );
                    emit(
                        &mut out,
                        "error",
                        json!({"code": "player-crashed", "message": "renderer gone"}),
                        None,
                    );
                    ready(&mut out, "ready", "loaded");
                }
            }
            "setQueue" => {
                let ids: Vec<&str> = payload["ids"]
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                log(
                    &dir,
                    &format!("setQueue {} start={}", ids.join(","), payload["startIndex"]),
                );
                let start = payload["startIndex"].as_u64().map_or(0, |i| i as usize);
                if mode.starts_with("page-crash-playing-slow") && configures > 1 {
                    // The restored track takes a while to report, so a user command can arrive first.
                    std::thread::sleep(std::time::Duration::from_millis(1200));
                }
                let items: Vec<Value> = ids.iter().map(|i| item(i)).collect();
                emit(
                    &mut out,
                    "queue",
                    json!({"index": payload["startIndex"].as_i64().unwrap_or(0), "items": items}),
                    None,
                );
                emit(
                    &mut out,
                    "nowPlaying",
                    json!({"id": ids.get(start).copied().unwrap_or("a"), "title": "T", "artist": "A", "album": "B", "durationMs": 180_000, "artworkUrl": null}),
                    None,
                );
            }
            "retryCdm" => {
                log(&dir, "retryCdm");
                ready(&mut out, "ready", "loaded");
            }
            "seek" if mode == "crash-on-seek" && !crashed_on_seek => {
                crashed_on_seek = true;
                log(&dir, &format!("seek {}", payload["s"]));
                emit(
                    &mut out,
                    "error",
                    json!({"code": "player-crashed", "message": "renderer gone"}),
                    None,
                );
                ready(&mut out, "ready", "loaded");
            }
            "getState" if mode == "crash-on-get-state" && !crashed_on_seek => {
                // A command outside the in-flight limit, so a test can crash the page while that limit is full.
                crashed_on_seek = true;
                log(&dir, "getState");
                emit(
                    &mut out,
                    "error",
                    json!({"code": "player-crashed", "message": "renderer gone"}),
                    None,
                );
                ready(&mut out, "ready", "loaded");
            }
            // Mode `hang-once`: the first run reads its commands but never says a word again.
            "getState" if mode == "answers-state" || (mode == "hang-once" && runs > 1) => {
                log(&dir, "getState");
                emit(
                    &mut out,
                    "state",
                    json!({"playback": "stalled", "volume": 1, "index": 0}),
                    None,
                );
            }
            "pause" if mode == "busy-on-pause" => {
                log(&dir, "pause");
                emit(
                    &mut out,
                    "error",
                    json!({"code": "busy", "message": "too many player commands are waiting"}),
                    id,
                );
            }
            "seek" => log(&dir, &format!("seek {}", payload["s"])),
            "volume" => {
                let level = payload["level"].as_f64().unwrap_or(0.0);
                let verbose = matches!(
                    mode.as_str(),
                    "slow-configure"
                        | "busy-volume"
                        | "volume-state"
                        | "restart-once"
                        | "failing-volume"
                        | "silent-volume"
                        | "page-crash-fast-playing-busy-volume"
                );
                if verbose {
                    log(&dir, &format!("volume {level}"));
                } else {
                    log(&dir, "volume");
                }
                let mut refuse_busy = volume_refusals > 0;
                volume_refusals = volume_refusals.saturating_sub(1);
                if mode == "page-crash-fast-playing-busy-volume"
                    && configures > 1
                    && !restore_volume_refused
                {
                    restore_volume_refused = true;
                    refuse_busy = true;
                }
                if refuse_busy {
                    emit(
                        &mut out,
                        "error",
                        json!({"code": "busy", "message": "too many player commands are waiting"}),
                        id,
                    );
                } else if volume_failures > 0 {
                    volume_failures = volume_failures.saturating_sub(1);
                    emit(
                        &mut out,
                        "error",
                        json!({"code": "playback-failed", "message": "volume setter failed"}),
                        id,
                    );
                } else if !matches!(mode.as_str(), "silent-volume" | "crash-on-get-state") {
                    // Like the real renderer, a successful volume write reports the page's state with the new level.
                    // `crash-on-get-state` and `silent-volume` keep volume writes without a visible effect.
                    emit(
                        &mut out,
                        "state",
                        json!({"playback": "idle", "volume": level, "index": -1}),
                        None,
                    );
                }
            }
            "apiRequest" if mode == "api-apple" => {
                let path = payload["path"].as_str().unwrap_or("");
                let term = payload["params"]["term"].as_str().unwrap_or("");
                log(&dir, &format!("apiRequest {path} {term}"));
                // Faults, chosen by the search term: `lost*` is never answered, `hold*` is answered only when `release`
                // arrives (then in reverse order, before the answer to `release` itself).
                match term {
                    t if t.starts_with("lost") => {}
                    t if t.starts_with("hold") => held.push((id, api_reply(path, payload))),
                    "release" => {
                        while let Some((held_id, reply)) = held.pop() {
                            emit(&mut out, "apiResult", reply, held_id);
                        }
                        emit(&mut out, "apiResult", api_reply(path, payload), id);
                    }
                    code @ ("filtered" | "blocked" | "busy") => {
                        let code = match code {
                            "filtered" => "response-filtered",
                            "blocked" => "request-blocked",
                            _ => "busy",
                        };
                        emit(
                            &mut out,
                            "error",
                            json!({"code": code, "message": "fake"}),
                            id,
                        );
                    }
                    _ => emit(&mut out, "apiResult", api_reply(path, payload), id),
                }
            }
            "apiRequest" => {
                log(
                    &dir,
                    &format!("apiRequest {}", payload["path"].as_str().unwrap_or("")),
                );
                emit(
                    &mut out,
                    "apiResult",
                    json!({"ok": true, "status": 200, "data": {"data": []}}),
                    id,
                );
            }
            other => log(&dir, other),
        }
    }
    if mode == "ignore-stdin" {
        // A stubborn helper: closing stdin does not make it exit.
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }
    // Closing stdin is the shutdown signal.
    exit(0);
}
