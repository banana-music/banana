//! Artwork templates and editorial artwork: only validated https templates on mzstatic.com.

use super::*;

/// A validated artwork URL template, for example `https://is1-ssl.mzstatic.com/image/thumb/x/{w}x{h}bb.jpg`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtworkTemplate(String);

impl ArtworkTemplate {
    /// `https`, no user info and no port, a host under `mzstatic.com`, no control or white space characters, at most
    /// [`MAX_ARTWORK_URL_BYTES`], and only the placeholders `{w}`, `{h}`, `{c}` and `{f}`.
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > MAX_ARTWORK_URL_BYTES
            || text.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return None;
        }
        let rest = text.strip_prefix("https://")?;
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let host = &rest[..authority_end];
        let label_ok = |l: &str| {
            !l.is_empty()
                && l.len() <= 63
                && l.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        };
        let host_ok = host
            .strip_suffix(".mzstatic.com")
            .is_some_and(|prefix| prefix.split('.').all(label_ok));
        if !host_ok {
            return None;
        }
        let mut tail = &rest[authority_end..];
        while let Some(open) = tail.find(['{', '}']) {
            let token = tail[open..].get(..3)?;
            if !matches!(token, "{w}" | "{h}" | "{c}" | "{f}") {
                return None;
            }
            tail = &tail[open + 3..];
        }
        Some(Self(text.to_owned()))
    }

    /// The template as Apple sent it.
    pub fn as_template(&self) -> &str {
        &self.0
    }

    /// A concrete URL for a square image of `edge` pixels (1 to [`MAX_ARTWORK_EDGE`]): `{w}` and `{h}` become the edge, `{c}`
    /// becomes `bb` and `{f}` becomes `jpg`. `None` for an edge out of range or a result over the length limit.
    pub fn resolve(&self, edge: u16) -> Option<String> {
        if edge == 0 || edge > MAX_ARTWORK_EDGE {
            return None;
        }
        let edge = edge.to_string();
        let url = self
            .0
            .replace("{w}", &edge)
            .replace("{h}", &edge)
            .replace("{c}", "bb")
            .replace("{f}", "jpg");
        (url.len() <= MAX_ARTWORK_URL_BYTES).then_some(url)
    }

    /// A concrete URL for editorial artwork at an explicit box and format (`png` for transparent wordmarks, otherwise
    /// jpg). Only templates carrying both `{w}` and `{h}` can be resized safely; a fixed thumbnail is refused instead
    /// of being stretched. A PNG request needs `{f}`, a literal `.png` target, or a `.jpg`/`.jpeg` target: Apple serves
    /// the same rendition as a transparent PNG when the extension is swapped, and that is how its wordmarks arrive
    /// (`.../{w}x{h}bb.jpg`).
    pub fn resolve_editorial(&self, width: u16, height: u16, png: bool) -> Option<String> {
        if width == 0 || height == 0 || width > MAX_ARTWORK_EDGE || height > MAX_ARTWORK_EDGE {
            return None;
        }
        if !self.0.contains("{w}") || !self.0.contains("{h}") {
            return None;
        }
        let template = if png && !self.0.contains("{f}") && !self.0.ends_with(".png") {
            let stem = [".jpg", ".jpeg"].iter().find_map(|ext| {
                let cut = self.0.len().checked_sub(ext.len())?;
                self.0
                    .get(cut..)
                    .filter(|tail| tail.eq_ignore_ascii_case(ext))
                    .map(|_| &self.0[..cut])
            })?;
            format!("{stem}.png")
        } else {
            self.0.clone()
        };
        let width = width.to_string();
        let height = height.to_string();
        let url = template
            .replace("{w}", &width)
            .replace("{h}", &height)
            .replace("{c}", "bb")
            .replace("{f}", if png { "png" } else { "jpg" });
        (url.len() <= MAX_ARTWORK_URL_BYTES).then_some(url)
    }
}

/// Art is cosmetic: a missing or unusable one never costs the item.
pub(super) fn artwork_of(attrs: &Map<String, Value>) -> Option<ArtworkTemplate> {
    attrs
        .get("artwork")
        .and_then(Value::as_object)
        .and_then(|a| a.get("url"))
        .and_then(Value::as_str)
        .and_then(ArtworkTemplate::parse)
}

/// Optional editorial banner and wordmark artwork. Cider's public renderer tries the banner keys in this order.
/// An unrecognised or malformed entry is ignored, never made into a URL.
#[derive(Default)]
pub(super) struct EditorialArtwork {
    pub(super) banner: Option<ArtworkTemplate>,
    pub(super) logo: Option<ArtworkTemplate>,
}

pub(super) fn editorial_url(value: &Value) -> Option<ArtworkTemplate> {
    let obj = value.as_object()?;
    obj.get("url")
        .or_else(|| {
            obj.get("dictionary")
                .and_then(Value::as_object)
                .and_then(|d| d.get("url"))
        })
        .and_then(Value::as_str)
        .and_then(ArtworkTemplate::parse)
}

pub(super) fn editorial_artwork_of(attrs: &Map<String, Value>) -> EditorialArtwork {
    let Some(editorial) = attrs.get("editorialArtwork").and_then(Value::as_object) else {
        return EditorialArtwork::default();
    };
    let banner = [
        "centeredFullscreenBackground",
        "bannerUber",
        "subscriptionHero",
    ]
    .iter()
    .find_map(|key| editorial.get(*key).and_then(editorial_url));
    let logo = editorial
        .get("musicContentColorLogoTrimmed")
        .and_then(editorial_url);
    EditorialArtwork { banner, logo }
}
