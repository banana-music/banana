//! "Listen on Banana" links: `banana-music://song/{id}`. A link can come from any website, so it may only name a song by
//! the site's id. Anything else, however close, is refused: no query, fragment, user, port, extra path, escapes, or
//! other letters in the id.

/// The scheme Windows hands to Banana.
pub const LINK_SCHEME: &str = "banana-music";
/// The site's song ids: 1 to 32 of `a-z0-9`.
const MAX_ID: usize = 32;
/// Longer input is not looked at.
const MAX_LINK: usize = 64;

/// The one thing a link can say: open this song.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SongLink {
    id: String,
}

impl SongLink {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The link in its one accepted form.
    pub fn to_link(&self) -> String {
        format!("{LINK_SCHEME}://song/{}", self.id)
    }
}

/// The song a link names, or `None`. The scheme's case doesn't matter (browsers may change it), and one trailing slash
/// is allowed, because some browsers add it. Everything else must be exact.
pub fn parse_link(text: &str) -> Option<SongLink> {
    if text.len() > MAX_LINK || !text.is_ascii() {
        return None;
    }
    let (scheme, rest) = text.split_once("://")?;
    if !scheme.eq_ignore_ascii_case(LINK_SCHEME) {
        return None;
    }
    let id = rest.strip_prefix("song/")?;
    let id = id.strip_suffix('/').unwrap_or(id);
    let good = (1..=MAX_ID).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    good.then(|| SongLink { id: id.to_owned() })
}
