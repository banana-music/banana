use crate::account::WipeReason;
use crate::player::UnavailableReason;
use crate::track::PlainText;
use crate::undo::{UndoLabel, UndoToken, UndoUnavailable};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum NoticeKind {
    Added {
        title: PlainText,
        then: Option<PlainText>,
    },
    Inserted {
        count: u32,
        position: u32,
    },
    AddedToEnd {
        added: u32,
    },
    AddedAtEnd {
        title: PlainText,
    },
    Cleared {
        count: u32,
    },
    NothingNew,
    /// A new start took the songs Banana had added out of Up next.
    AutoplayCleared {
        count: u32,
    },
    Removed {
        title: PlainText,
    },
    RemovedMany {
        count: u32,
    },
    Moved {
        title: PlainText,
        position: u32,
    },
    Jumped {
        title: PlainText,
    },
    Started {
        source_title: PlainText,
    },
    UndoApplied {
        label: UndoLabel,
        current_title: Option<PlainText>,
        position: Option<u32>,
    },
    UndoUnavailable {
        why: UndoUnavailable,
        title: Option<PlainText>,
    },
    NothingToUndo,
    EndOfQueue,
    /// The song could not play at its turn, and the next one started.
    PassedOver {
        title: PlainText,
        reason: UnavailableReason,
    },
    PlaybackCorrected {
        now_title: PlainText,
    },
    PlayerRestarted,
    AccountSuspended,
    AccountCleared {
        reason: WipeReason,
    },
    /// The Apple Music sign-in expired: its songs left the queue until the same account is back.
    AppleSetAside,
    /// The Apple Music songs left the queue for good. `removed` counts the ones it showed.
    AppleCleared {
        reason: WipeReason,
        removed: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub kind: NoticeKind,
    pub undo: Option<UndoToken>,
}

impl NoticeKind {
    pub fn text(&self) -> String {
        match self {
            Self::Added { title, then: Some(then) } => format!("Added {title} · Then {then}"),
            Self::Added { title, then: None } => format!("Added {title} · Next in queue"),
            Self::Inserted { count: 1, position } => format!("Added a song at position {position}"),
            Self::Inserted { count, position } => format!("Added {count} songs at position {position}"),
            Self::AddedToEnd { added } => format!("{added} added to the end"),
            Self::AddedAtEnd { title } => format!("Added {title} · At the end of the queue"),
            Self::Cleared { count: 1 } => "Cleared 1 song from Up next.".into(),
            Self::Cleared { count } => format!("Cleared {count} songs from Up next."),
            Self::NothingNew => "All songs already queued".into(),
            Self::AutoplayCleared { count: 1 } => "Removed 1 autoplay song from Up next.".into(),
            Self::AutoplayCleared { count } => format!("Removed {count} autoplay songs from Up next."),
            Self::Removed { title } => format!("{title} removed"),
            Self::RemovedMany { count } => format!("{count} songs removed from Up next"),
            Self::Moved { title, position } => format!("{title} moved to {position}"),
            Self::Jumped { title } => format!("Jumped to {title}"),
            Self::Started { source_title } => format!("Started {source_title}"),
            Self::UndoApplied { label, current_title, position } => match label {
                UndoLabel::PlayNext { title } => format!("{title} is out of Up next."),
                UndoLabel::Removal { title } | UndoLabel::SkipUnavailable { title } =>
                    format!("{title} is back in Up next."),
                UndoLabel::Insertion { .. } => "Undid the addition to Up next.".into(),
                UndoLabel::Selection { count } => format!("{count} songs are back in Up next."),
                UndoLabel::Move { title } =>
                    format!("{title} is back at position {}.", position.unwrap_or_default()),
                UndoLabel::Jump { skipped: 1, first_title } =>
                    format!("{first_title} is back in Up next."),
                UndoLabel::Jump { skipped, .. } =>
                    format!("{skipped} skipped songs are back in Up next."),
                UndoLabel::PlaylistAddition { source_title, added } =>
                    format!("Removed {added} songs added from {source_title}."),
                UndoLabel::PlaylistChange { previous_source_title, .. } => {
                    let mut text = match previous_source_title {
                        Some(source) => format!("{source} is back."),
                        None => "Upcoming songs restored.".to_owned(),
                    };
                    if let Some(current) = current_title {
                        text.push_str(&format!(" {current} stays current."));
                    }
                    text
                }
                UndoLabel::AutoplayCleared { .. } => match current_title {
                    Some(current) => format!("Back to {current}."),
                    None => "Autoplay songs are back in Up next.".into(),
                },
                UndoLabel::Clear { cleared: 1 } => "The cleared song is back in Up next.".into(),
                UndoLabel::Clear { cleared } =>
                    format!("{cleared} cleared songs are back in Up next."),
            },
            Self::UndoUnavailable { why, title } => {
                let reason = match why {
                    UndoUnavailable::AlreadyPlayed => match title {
                        Some(title) => format!("{title} already played."),
                        None => "The song already played.".into(),
                    },
                    UndoUnavailable::Superseded => "A newer edit came after it.".into(),
                    UndoUnavailable::Evicted => "Only the last five edits can be undone.".into(),
                    UndoUnavailable::NoEffect => "Nothing upcoming would change.".into(),
                    UndoUnavailable::SourceChanged => "Its playlist was replaced.".into(),
                };
                format!("That edit is no longer available. {reason}")
            }
            Self::NothingToUndo => "No upcoming edits left to undo.".into(),
            Self::EndOfQueue => "End of queue".into(),
            Self::PassedOver { title, .. } => format!("Skipped {title}, because it can't play."),
            Self::PlaybackCorrected { now_title } =>
                format!("Now playing {now_title}. The queue was updated to match."),
            Self::PlayerRestarted =>
                "The player restarted. Your queue is intact. Press Play to continue.".into(),
            Self::AccountSuspended =>
                "Sign in again to keep listening. Your queue is paused.".into(),
            Self::AccountCleared { reason } => match reason {
                WipeReason::SignOut => "Signed out. This session was cleared.",
                WipeReason::AccountChanged =>
                    "A different account signed in. The previous queue was cleared.",
                WipeReason::AccountUnmatched =>
                    "We could not confirm this is the same account, so the previous queue was cleared.",
            }.into(),
            Self::AppleSetAside =>
                "Sign in to Apple Music again to get its songs back. Your other songs stay.".into(),
            Self::AppleCleared { reason, removed } => match (reason, removed) {
                (WipeReason::SignOut, 0) => "Signed out of Apple Music.",
                (WipeReason::SignOut, _) =>
                    "Signed out of Apple Music. Its songs were removed from your queue.",
                (WipeReason::AccountChanged, 0) => "A different Apple Music account signed in.",
                (WipeReason::AccountChanged, _) =>
                    "A different Apple Music account signed in. The earlier account's songs were removed from your queue.",
                (WipeReason::AccountUnmatched, 0) =>
                    "Banana could not confirm this is the same Apple Music account.",
                (WipeReason::AccountUnmatched, _) =>
                    "Banana could not confirm this is the same Apple Music account, so the earlier Apple songs were removed from your queue.",
            }.into(),
        }
    }
}
