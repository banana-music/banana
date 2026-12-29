//! Soloist's WebSocket messages, as documented for Soloist 2.1 (`developer.spotify.com/documentation/soloist/reference/
//! websocket-api`).
//!
//! Events are read into the few fields Banana uses. Names of songs, the device name and error texts are dropped while
//! reading, so they can't end up in a log by accident.

use serde::Serialize;
use serde_json::{Value, json};

/// A command for Soloist. All need a paired session except [`Command::GetAuthState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Start `uri`, or resume when there is none.
    Play(Option<String>),
    Pause,
    Seek(u32),
    /// 0 to 100.
    SetVolume(u8),
    /// Repeat off is two commands, as documented: this one first, then [`Command::RepeatContextOff`].
    RepeatTrackOff,
    RepeatContextOff,
    /// Make Soloist the active Spotify Connect device.
    Activate,
    GetState,
    GetAuthState,
}

impl Command {
    pub fn to_json(&self) -> String {
        let value = match self {
            Self::Play(Some(uri)) => json!({"type": "command", "command": "play", "uri": uri}),
            Self::Play(None) => json!({"type": "command", "command": "play"}),
            Self::Pause => json!({"type": "command", "command": "pause"}),
            Self::Seek(position_ms) => {
                json!({"type": "command", "command": "seek", "position_ms": position_ms})
            }
            Self::SetVolume(volume) => {
                json!({"type": "command", "command": "set_volume", "volume": (*volume).min(100)})
            }
            Self::RepeatTrackOff => {
                json!({"type": "command", "command": "set_repeat_track", "enabled": false})
            }
            Self::RepeatContextOff => {
                json!({"type": "command", "command": "set_repeat_context", "enabled": false})
            }
            Self::Activate => json!({"type": "command", "command": "activate"}),
            Self::GetState => json!({"type": "command", "command": "get_state"}),
            Self::GetAuthState => json!({"type": "command", "command": "get_auth_state"}),
        };
        value.to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Playing,
    Paused,
    Buffering,
    Unknown,
}

impl Status {
    fn parse(value: Option<&Value>) -> Self {
        match value.and_then(Value::as_str) {
            Some("idle") => Self::Idle,
            Some("playing") => Self::Playing,
            Some("paused") => Self::Paused,
            Some("buffering") => Self::Buffering,
            _ => Self::Unknown,
        }
    }
}

/// Soloist's own repeat, `options.repeat`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    Off,
    /// The playlist or album again. For a song played by its own URI that is the same song.
    Context,
    Track,
    Unknown,
}

impl Repeat {
    /// The word for the log.
    pub fn word(repeat: Option<Self>) -> &'static str {
        match repeat {
            Some(Self::Off) => "off",
            Some(Self::Context) => "context",
            Some(Self::Track) => "track",
            Some(Self::Unknown) => "unknown",
            None => "none",
        }
    }

    /// `options` of a snapshot or of `options_changed`. `None` when it doesn't name repeat.
    fn parse(options: Option<&Value>) -> Option<Self> {
        Some(match options?.get("repeat")?.as_str()? {
            "off" => Self::Off,
            "context" => Self::Context,
            "track" => Self::Track,
            _ => Self::Unknown,
        })
    }
}

/// The playing item: its URI and, when Soloist knows it, its length.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub uri: String,
    pub duration_ms: Option<u32>,
}

impl Item {
    fn parse(value: Option<&Value>) -> Option<Self> {
        let value = value?;
        let uri = value.get("uri")?.as_str()?;
        if uri.is_empty() || uri.len() > 200 {
            return None;
        }
        let duration_ms = value
            .pointer("/decorations/playback/duration_ms")
            .and_then(Value::as_u64)
            .and_then(|ms| u32::try_from(ms).ok());
        Some(Self {
            uri: uri.to_owned(),
            duration_ms,
        })
    }
}

/// Where playback was at a wall-clock moment, and how fast it moves from there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub position_ms: u64,
    /// Unix time in milliseconds.
    pub timestamp_ms: i64,
    /// 0 when the position stands still.
    pub speed: f64,
}

impl Position {
    fn parse(value: Option<&Value>) -> Option<Self> {
        let value = value?;
        Some(Self {
            position_ms: value.get("position_ms")?.as_u64()?,
            timestamp_ms: value.get("timestamp_ms")?.as_i64()?,
            speed: value.get("speed").and_then(Value::as_f64).unwrap_or(0.0),
        })
    }

    /// The position at Unix time `now_ms`, from this anchor.
    pub fn at(&self, now_ms: i64) -> u64 {
        let elapsed = now_ms.saturating_sub(self.timestamp_ms).max(0) as f64;
        let moved = (elapsed * self.speed.clamp(0.0, 4.0)) as u64;
        self.position_ms.saturating_add(moved)
    }
}

/// How good the song playing now is, as Soloist says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Tier {
    Low,
    Normal,
    High,
    VeryHigh,
    Lossless,
}

/// Soloist's `audio_quality`. It only reports this; it has no command that changes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioQuality {
    pub tier: Tier,
    /// The bit depth of a lossless song, when Soloist knows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bits: Option<u8>,
}

impl AudioQuality {
    fn parse(value: Option<&Value>) -> Option<Self> {
        let value = value?;
        let tier = match value.get("tier")?.as_str()? {
            "low" => Tier::Low,
            "normal" => Tier::Normal,
            "high" => Tier::High,
            "very_high" => Tier::VeryHigh,
            "lossless" => Tier::Lossless,
            _ => return None,
        };
        let bits = value
            .get("source_bit_depth")
            .and_then(Value::as_u64)
            .and_then(|bits| u8::try_from(bits).ok())
            .filter(|bits| tier == Tier::Lossless && (8..=32).contains(bits));
        Some(Self { tier, bits })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Auth {
        logged_in: bool,
        is_active: bool,
    },
    State {
        status: Status,
        item: Option<Item>,
        position: Option<Position>,
        is_active: Option<bool>,
        repeat: Option<Repeat>,
        quality: Option<AudioQuality>,
    },
    OptionsChanged(Option<Repeat>),
    TrackChanged(Option<Item>),
    PlaybackChanged(Status),
    PositionSync(Position),
    DeviceChanged {
        is_active: bool,
    },
    CommandResult,
    /// A command was refused. Its text is not kept.
    Error,
    /// Anything else Soloist says: volume, queue and context changes.
    Other,
}

/// Reads one event. `None` for text that is not a JSON object with a `type`.
pub fn parse(text: &str) -> Option<Event> {
    let value: Value = serde_json::from_str(text).ok()?;
    let flag = |name: &str| value.get(name).and_then(Value::as_bool);
    Some(match value.get("type")?.as_str()? {
        "auth_state" => Event::Auth {
            logged_in: flag("logged_in").unwrap_or(false),
            is_active: flag("is_active").unwrap_or(false),
        },
        "playback_state" => Event::State {
            status: Status::parse(value.get("status")),
            item: Item::parse(value.get("item")),
            position: Position::parse(value.get("position")),
            is_active: flag("is_active"),
            repeat: Repeat::parse(value.get("options")),
            quality: AudioQuality::parse(value.get("audio_quality")),
        },
        "options_changed" => Event::OptionsChanged(Repeat::parse(value.get("options"))),
        "track_changed" => Event::TrackChanged(Item::parse(value.get("item"))),
        "playback_changed" => Event::PlaybackChanged(Status::parse(value.get("status"))),
        "position_sync" => Event::PositionSync(Position::parse(value.get("position"))?),
        "device_changed" => Event::DeviceChanged {
            is_active: flag("is_active").unwrap_or(false),
        },
        "command_result" => Event::CommandResult,
        "error" => Event::Error,
        _ => Event::Other,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_the_documented_json() {
        let parsed = |c: Command| serde_json::from_str::<Value>(&c.to_json()).unwrap();
        assert_eq!(
            parsed(Command::Play(Some(
                "spotify:track:2JRo0gjbX4GrCqBYdRohoo".into()
            ))),
            json!({"type": "command", "command": "play", "uri": "spotify:track:2JRo0gjbX4GrCqBYdRohoo"})
        );
        assert_eq!(
            parsed(Command::Play(None)),
            json!({"type": "command", "command": "play"})
        );
        assert_eq!(
            parsed(Command::Seek(30_000)),
            json!({"type": "command", "command": "seek", "position_ms": 30000})
        );
        assert_eq!(
            parsed(Command::SetVolume(150)),
            json!({"type": "command", "command": "set_volume", "volume": 100})
        );
        assert_eq!(
            parsed(Command::RepeatTrackOff),
            json!({"type": "command", "command": "set_repeat_track", "enabled": false})
        );
        assert_eq!(
            parsed(Command::RepeatContextOff),
            json!({"type": "command", "command": "set_repeat_context", "enabled": false})
        );
        assert_eq!(parsed(Command::Activate)["command"], "activate");
        assert_eq!(parsed(Command::Pause)["command"], "pause");
    }

    #[test]
    fn the_documented_events_are_read_and_names_are_dropped() {
        let state = r#"{"type":"playback_state","status":"playing","audio_quality":{"tier":"lossless","source_bit_depth":24},
            "item":{"uri":"spotify:track:2JRo0gjbX4GrCqBYdRohoo","entity_type":"track","decorations":{"identity":{"name":"My Song"},
            "playback":{"duration_ms":210000,"content_ratings":[]}}},"position":{"position_ms":45000,"timestamp_ms":1747654321000,
            "speed":1.0},"volume":65,"is_active":true,"options":{"shuffle":false,"repeat":"context"}}"#;
        let event = parse(state).unwrap();
        assert_eq!(
            event,
            Event::State {
                status: Status::Playing,
                item: Some(Item {
                    uri: "spotify:track:2JRo0gjbX4GrCqBYdRohoo".into(),
                    duration_ms: Some(210_000)
                }),
                position: Some(Position {
                    position_ms: 45_000,
                    timestamp_ms: 1_747_654_321_000,
                    speed: 1.0
                }),
                is_active: Some(true),
                repeat: Some(Repeat::Context),
                quality: Some(AudioQuality {
                    tier: Tier::Lossless,
                    bits: Some(24)
                }),
            }
        );
        for (options, repeat) in [
            (r#"{"repeat":"off"}"#, Some(Repeat::Off)),
            (r#"{"repeat":"track"}"#, Some(Repeat::Track)),
            (r#"{"repeat":"new"}"#, Some(Repeat::Unknown)),
            (r#"{"shuffle":true}"#, None),
        ] {
            let text = format!(r#"{{"type":"options_changed","options":{options}}}"#);
            assert_eq!(parse(&text), Some(Event::OptionsChanged(repeat)));
        }
        assert!(!format!("{event:?}").contains("My Song"));
        let auth = parse(
            r#"{"type":"auth_state","logged_in":true,"is_active":false,"device_name":"Someone's PC"}"#,
        )
        .unwrap();
        assert_eq!(
            auth,
            Event::Auth {
                logged_in: true,
                is_active: false
            }
        );
        assert!(!format!("{auth:?}").contains("Someone"));
        assert_eq!(
            parse(r#"{"type":"playback_changed","status":"paused"}"#),
            Some(Event::PlaybackChanged(Status::Paused))
        );
        assert_eq!(
            parse(r#"{"type":"device_changed","is_active":false,"device_name":"x"}"#),
            Some(Event::DeviceChanged { is_active: false })
        );
        assert_eq!(
            parse(r#"{"type":"error","message":"command requires authentication"}"#),
            Some(Event::Error)
        );
        assert_eq!(
            parse(r#"{"type":"queue_changed","previous":[],"upcoming":[]}"#),
            Some(Event::Other)
        );
        assert_eq!(
            parse(r#"{"type":"track_changed","item":{"uri":""}}"#),
            Some(Event::TrackChanged(None))
        );
        assert_eq!(parse("not json"), None);
        assert_eq!(parse(r#"{"no":"type"}"#), None);
    }

    #[test]
    fn a_position_moves_with_its_speed() {
        let position = Position {
            position_ms: 1_000,
            timestamp_ms: 10_000,
            speed: 1.0,
        };
        assert_eq!(position.at(12_500), 3_500);
        assert_eq!(position.at(9_000), 1_000);
        let paused = Position {
            speed: 0.0,
            ..position
        };
        assert_eq!(paused.at(20_000), 1_000);
    }
}
