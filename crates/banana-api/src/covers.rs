//! Pictures that add-ons name by address. Each source has its own picture hosts, and nothing else is ever downloaded.

use crate::{
    ApiError,
    soundcloud::{self, Artwork, ArtworkKind, MAX_ARTWORK_BYTES},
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

/// [`cover_url`] for the wide picture at the top of an artist's page.
pub fn banner_url(source: &str, listed: &str) -> Option<String> {
    match source {
        "soundcloud" => soundcloud::banner_url(listed),
        "spotify" => spotify_image(listed),
        _ => None,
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
        typed_spotify_image(self.0.download(&url)?)
    }
}

/// Spotify sends an artist's wide picture as WebP whatever is asked for, and everything else as JPEG.
fn typed_spotify_image(bytes: Vec<u8>) -> Result<Artwork, ApiError> {
    let webp = bytes.len() as u64 <= MAX_ARTWORK_BYTES
        && bytes.starts_with(b"RIFF")
        && bytes.get(8..12) == Some(b"WEBP");
    if webp {
        return Ok(Artwork {
            kind: ArtworkKind::Webp,
            bytes,
        });
    }
    soundcloud::typed_artwork(bytes)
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
    fn an_artists_wide_picture_comes_from_the_same_hosts_and_is_never_a_track_cover() {
        const VISUAL: &str = "https://i1.sndcdn.com/visuals-000087105617-s6Pn4I";
        for (listed, wide) in [
            ("original.jpg", "t2480x520.jpg"),
            ("original.png", "t2480x520.png"),
            // A form this version does not know is taken as it is.
            ("t1240x260.jpg", "t1240x260.jpg"),
        ] {
            assert_eq!(
                banner_url("soundcloud", &format!("{VISUAL}-{listed}")),
                Some(format!("{VISUAL}-{wide}"))
            );
        }
        for refused in [
            "https://i1.sndcdn.com/artworks-a-original.jpg",
            "https://i1.sndcdn.com/a/visuals-a-original.jpg",
            "http://i1.sndcdn.com/visuals-a-original.jpg",
            "https://i1.sndcdn.com.evil.test/visuals-a-original.jpg",
            "https://i1.sndcdn.com/visuals-a-original.jpg?x=1",
            IMAGE,
            "",
        ] {
            assert_eq!(banner_url("soundcloud", refused), None, "{refused}");
        }
        assert_eq!(banner_url("spotify", IMAGE).as_deref(), Some(IMAGE));
        assert_eq!(
            banner_url("spotify", &format!("{VISUAL}-original.jpg")),
            None
        );
        assert_eq!(banner_url("other", IMAGE), None);
    }

    #[test]
    fn only_a_spotify_picture_may_be_webp_and_its_size_is_still_limited() {
        let webp = |len: usize| {
            let mut bytes = b"RIFF\0\0\0\0WEBPVP8 ".to_vec();
            bytes.resize(len, 0);
            bytes
        };
        let limit = usize::try_from(MAX_ARTWORK_BYTES).unwrap();
        assert_eq!(
            typed_spotify_image(webp(limit)).unwrap().kind,
            ArtworkKind::Webp
        );
        assert_eq!(typed_spotify_image(webp(limit + 1)), Err(ApiError::Decode));
        assert_eq!(soundcloud::typed_artwork(webp(64)), Err(ApiError::Decode));
        for bad in [&b"RIFF\0\0\0\0WAVE"[..], b"RIFF", b""] {
            assert_eq!(typed_spotify_image(bad.to_vec()), Err(ApiError::Decode));
        }
        assert_eq!(
            typed_spotify_image(vec![0xff, 0xd8, 0xff, 0xe0])
                .unwrap()
                .kind,
            ArtworkKind::Jpeg
        );
    }

    #[test]
    fn an_address_no_source_allows_is_refused_before_any_request() {
        for refused in ["https://evil.test/a.jpg", "file:///secret", ""] {
            assert_eq!(HttpCovers::new().fetch(refused), Err(ApiError::Decode));
        }
    }
}
