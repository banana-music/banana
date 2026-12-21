//! Pictures that add-ons name by address. Each source has its own picture hosts, and nothing else is ever downloaded.

use crate::{
    ApiError,
    soundcloud::{self, Artwork},
};
use url::Url;

/// The address to download for a picture that an add-on of `source` listed, or `None` when it is not on one of that
/// source's picture hosts.
pub fn cover_url(source: &str, listed: &str) -> Option<String> {
    match source {
        "soundcloud" => soundcloud::cover_url(listed),
        "spotify" => spotify_image(listed),
        _ => None,
    }
}

/// [`cover_url`] for a picture that is drawn large. An add-on for Spotify names the size it wants itself.
pub fn large_cover_url(source: &str, listed: &str) -> Option<String> {
    match source {
        "soundcloud" => soundcloud::large_cover_url(listed),
        _ => cover_url(source, listed),
    }
}

/// Spotify's pictures are `https://i.scdn.co/image/<40 hex digits>`. The id also names the size, so there is no other form.
fn spotify_image(listed: &str) -> Option<String> {
    let id = listed.strip_prefix("https://i.scdn.co/image/")?;
    (id.len() == 40
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
    .then(|| listed.to_owned())
}

/// Downloads pictures by the addresses [`cover_url`] gave.
#[derive(Debug, Default)]
pub struct HttpCovers(soundcloud::HttpOEmbed);

impl HttpCovers {
    pub fn new() -> Self {
        Self::default()
    }

    /// The picture at `url`. Its type comes from the image itself, never from a header or the address.
    pub fn fetch(&self, url: &str) -> Result<Artwork, ApiError> {
        if spotify_image(url).is_none() {
            return soundcloud::artwork(&self.0, url);
        }
        let url = Url::parse(url).map_err(|_| ApiError::Decode)?;
        soundcloud::typed_artwork(self.0.download(&url)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE: &str = "https://i.scdn.co/image/ab67616d00001e028ac778cc7d88779f74d33311";

    #[test]
    fn a_picture_comes_only_from_its_own_source_hosts() {
        assert_eq!(cover_url("spotify", IMAGE).as_deref(), Some(IMAGE));
        assert_eq!(
            cover_url("soundcloud", "https://i1.sndcdn.com/artworks-a-large.jpg").as_deref(),
            Some("https://i1.sndcdn.com/artworks-a-t300x300.jpg")
        );
        assert_eq!(large_cover_url("spotify", IMAGE).as_deref(), Some(IMAGE));
        assert_eq!(
            large_cover_url("soundcloud", "https://i1.sndcdn.com/avatars-a-large.jpg").as_deref(),
            Some("https://i1.sndcdn.com/avatars-a-t500x500.jpg")
        );
        assert_eq!(cover_url("soundcloud", IMAGE), None);
        assert_eq!(cover_url("other", IMAGE), None);
        for refused in [
            "http://i.scdn.co/image/ab67616d00001e028ac778cc7d88779f74d33311",
            "https://i.scdn.co.evil.test/image/ab67616d00001e028ac778cc7d88779f74d33311",
            "https://user@i.scdn.co/image/ab67616d00001e028ac778cc7d88779f74d33311",
            "https://i.scdn.co:444/image/ab67616d00001e028ac778cc7d88779f74d33311",
            "https://i.scdn.co/image/AB67616D00001E028AC778CC7D88779F74D33311",
            "https://i.scdn.co/image/ab67616d00001e028ac778cc7d88779f74d3331",
            "https://i.scdn.co/image/ab67616d00001e028ac778cc7d88779f74d33311?x=1",
            "https://i.scdn.co/image/../ab67616d00001e028ac778cc7d88779f74d3",
            "https://mosaic.scdn.co/300/ab67616d00001e028ac778cc7d88779f74d33311",
            "",
        ] {
            assert_eq!(cover_url("spotify", refused), None, "{refused}");
        }
    }

    #[test]
    fn an_address_no_source_allows_is_refused_before_any_request() {
        for refused in ["https://evil.test/a.jpg", "file:///secret", ""] {
            assert_eq!(HttpCovers::new().fetch(refused), Err(ApiError::Decode));
        }
    }
}
