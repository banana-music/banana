//! What the Discord card shows of the playing song. Shared by the preference file, the page protocol and the desktop's
//! Discord connection. The defaults are the card as it is before the user changes anything.

use serde::{Deserialize, Serialize};

/// The little round picture in the corner of the cover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SmallImage {
    #[default]
    Logo,
    /// The artist's picture, or the logo when Banana has no public address for one.
    Artist,
    None,
}

/// The clock of a playing song. A paused song never has one. There is no time left: Discord cannot show it on a
/// Listening card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CardTime {
    /// The elapsed and the total time with a bar.
    #[default]
    Bar,
    Passed,
    Off,
}

/// One line of the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardLine {
    Song,
    Artist,
    Album,
}

/// The order of the three lines. Each order is one choice, so no line can be there twice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LineOrder {
    #[default]
    SongArtistAlbum,
    SongAlbumArtist,
    ArtistSongAlbum,
    ArtistAlbumSong,
    AlbumSongArtist,
    AlbumArtistSong,
}

impl LineOrder {
    /// The lines from the top.
    pub fn lines(self) -> [CardLine; 3] {
        use CardLine::{Album, Artist, Song};
        match self {
            Self::SongArtistAlbum => [Song, Artist, Album],
            Self::SongAlbumArtist => [Song, Album, Artist],
            Self::ArtistSongAlbum => [Artist, Song, Album],
            Self::ArtistAlbumSong => [Artist, Album, Song],
            Self::AlbumSongArtist => [Album, Song, Artist],
            Self::AlbumArtistSong => [Album, Artist, Song],
        }
    }
}

/// What Discord writes after "Listening to" in the member list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemberName {
    #[default]
    Song,
    Artist,
    Banana,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WhenPaused {
    #[default]
    Show,
    Hide,
}

/// The service the Open Song button leads to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OpenSongIn {
    /// The one the song plays from.
    #[default]
    Match,
    Apple,
    Soundcloud,
    Spotify,
}

/// Every choice about the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DiscordCard {
    pub small_image: SmallImage,
    pub time: CardTime,
    pub order: LineOrder,
    pub member_name: MemberName,
    pub when_paused: WhenPaused,
    pub cover: bool,
    /// The "Listen on Banana" button.
    pub banana_button: bool,
    /// The "Open Song" button.
    pub song_button: bool,
    pub open_song_in: OpenSongIn,
    /// Show the line being sung and the next one while a song with timed lyrics plays.
    pub live_lyrics: bool,
}

impl Default for DiscordCard {
    fn default() -> Self {
        Self {
            small_image: SmallImage::default(),
            time: CardTime::default(),
            order: LineOrder::default(),
            member_name: MemberName::default(),
            when_paused: WhenPaused::default(),
            cover: true,
            banana_button: true,
            song_button: true,
            open_song_in: OpenSongIn::default(),
            live_lyrics: false,
        }
    }
}
