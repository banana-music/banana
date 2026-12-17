//! Public SoundCloud permalinks used by the official widget.

mod oembed;

pub use oembed::{HttpOEmbed, Metadata, OEmbedFetcher, metadata};

use serde::{Deserialize, Serialize};

/// A canonical public track or playlist permalink.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Permalink(String);

impl Permalink {
    pub fn parse(value: &str) -> Result<Self, InvalidPermalink> {
        if value.len() > 512 {
            return Err(InvalidPermalink);
        }
        let path = value
            .strip_prefix("https://soundcloud.com/")
            .or_else(|| value.strip_prefix("https://www.soundcloud.com/"))
            .ok_or(InvalidPermalink)?;
        let path = path.strip_suffix('/').unwrap_or(path);
        let mut parts = path.split('/');
        let owner = parts
            .next()
            .filter(|part| slug(part))
            .ok_or(InvalidPermalink)?;
        if matches!(
            owner,
            "discover"
                | "search"
                | "you"
                | "pages"
                | "settings"
                | "upload"
                | "stream"
                | "charts"
                | "stations"
        ) {
            return Err(InvalidPermalink);
        }
        match (parts.next(), parts.next(), parts.next()) {
            (Some("sets"), Some(name), None) if slug(name) => {}
            (Some(name), None, None)
                if slug(name)
                    && !matches!(
                        name,
                        "albums"
                            | "tracks"
                            | "sets"
                            | "reposts"
                            | "likes"
                            | "followers"
                            | "following"
                            | "popular-tracks"
                            | "comments"
                    ) => {}
            _ => return Err(InvalidPermalink),
        }
        Ok(Self(format!("https://soundcloud.com/{path}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_playlist(&self) -> bool {
        self.0.contains("/sets/")
    }
}

fn slug(part: &str) -> bool {
    !part.is_empty()
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

impl TryFrom<String> for Permalink {
    type Error = InvalidPermalink;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<Permalink> for String {
    fn from(value: Permalink) -> Self {
        value.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("expected a public HTTPS SoundCloud track or playlist permalink")]
pub struct InvalidPermalink;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonicalizes_track_and_playlist_links() {
        let track = Permalink::parse("https://www.soundcloud.com/artist/my-track/").unwrap();
        assert_eq!(track.as_str(), "https://soundcloud.com/artist/my-track");
        assert!(!track.is_playlist());
        assert!(
            Permalink::parse("https://soundcloud.com/artist/sets/my-set")
                .unwrap()
                .is_playlist()
        );
    }

    #[test]
    fn rejects_nonpublic_or_nonpermalink_shapes() {
        for invalid in [
            "http://soundcloud.com/artist/song",
            "https://soundcloud.com.evil.test/artist/song",
            "https://soundcloud.com@evil.test/artist/song",
            "https://soundcloud.com:443/artist/song",
            "https://on.soundcloud.com/artist/song",
            "https://soundcloud.com/artist",
            "https://soundcloud.com/artist/sets",
            "https://soundcloud.com/artist/song/s-private",
            "https://soundcloud.com/artist/song?secret_token=secret",
            "https://soundcloud.com/artist%2fsong/foo",
            "https://soundcloud.com/artist/song#fragment",
            "https://soundcloud.com/artist/../song",
            "https://soundcloud.com/search/sounds",
        ] {
            assert!(Permalink::parse(invalid).is_err(), "{invalid}");
        }
    }
}
