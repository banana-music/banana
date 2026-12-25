//! The developer token of Apple's own web player, read from music.apple.com the way the Apple helper reads it
//! (`apps/apple-player/lib/webtoken.js`), but here without the helper: no MusicKit, no player, no sign-in and no cookies.
//!
//! Secret rules: the token lives only in [`WebToken`], in memory. It is never logged, never part of an error and never
//! written to disk. `Debug` shows only when it expires.

use banana_core::secret::Secret;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// The web player's own address, also the `Origin` Apple wants with this token.
pub const WEB_PLAYER_ORIGIN: &str = "https://music.apple.com";
/// The page whose scripts carry the token.
pub const PAGE_URL: &str = "https://music.apple.com/us/new";
/// Only this issuer is the Apple Music one; the bundle carries tokens of other services too.
const ISSUER: &str = "AMPWebPlay";
/// A token with less time left is not taken. The same floor the helper keeps.
pub const MIN_REMAINING_SECS: u64 = 2 * 3600;
const MAX_LIFETIME_SECS: u64 = 366 * 86400;
/// Most scripts read from the page, in page order.
pub const MAX_SCRIPTS: usize = 6;
pub const MAX_PAGE_BYTES: u64 = 12 * 1024 * 1024;
pub const MAX_SCRIPT_BYTES: u64 = 24 * 1024 * 1024;

/// The web player's token and when it expires, in seconds since 1970.
pub struct WebToken {
    token: Secret,
    pub expires_at: u64,
}

impl WebToken {
    pub fn expose(&self) -> &str {
        self.token.expose_secret()
    }

    /// Still good for at least [`MIN_REMAINING_SECS`].
    pub fn fresh(&self, now: u64) -> bool {
        self.expires_at >= now.saturating_add(MIN_REMAINING_SECS)
    }
}

impl std::fmt::Debug for WebToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebToken")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// The addresses of the page's own `/assets/` scripts, in page order, at most [`MAX_SCRIPTS`].
pub fn script_urls(html: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for (at, _) in html.match_indices("src=") {
        let rest = &html[at + 4..];
        let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            continue;
        };
        let Some(path) = rest[1..].split(quote).next() else {
            continue;
        };
        let file = path.strip_prefix("/assets/").unwrap_or_default();
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '~' | '.' | '_' | '-');
        // Only a `src` of a <script> tag counts.
        let tag = html[..at].rfind('<').map(|open| &html[open..at]);
        if file.len() > 3
            && file.ends_with(".js")
            && file.chars().all(plain)
            && tag.is_some_and(|tag| tag.starts_with("<script") && !tag.contains('>'))
        {
            let url = format!("{WEB_PLAYER_ORIGIN}{path}");
            if !found.contains(&url) {
                found.push(url);
            }
            if found.len() == MAX_SCRIPTS {
                break;
            }
        }
    }
    found
}

fn json_part(text: &str) -> Option<serde_json::Map<String, serde_json::Value>> {
    let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
    match serde_json::from_slice(&bytes).ok()? {
        serde_json::Value::Object(map) => Some(map),
        _ => None,
    }
}

fn is_b64(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

/// The longest run of base64url characters at the start of `bytes`.
fn run(bytes: &[u8]) -> usize {
    bytes.iter().take_while(|b| is_b64(**b)).count()
}

/// The web player's Apple Music token in a script: an ES256 JWT with a key id, issued by [`ISSUER`], with at least
/// [`MIN_REMAINING_SECS`] and at most a year left.
pub fn find_token(text: &str, now: u64) -> Option<WebToken> {
    let bytes = text.as_bytes();
    for (start, _) in text.match_indices("eyJ") {
        if start > 0 && (is_b64(bytes[start - 1]) || bytes[start - 1] == b'.') {
            continue;
        }
        let header_end = start + run(&bytes[start..]);
        if bytes.get(header_end) != Some(&b'.') || !bytes[header_end + 1..].starts_with(b"eyJ") {
            continue;
        }
        let claims_start = header_end + 1;
        let claims_end = claims_start + run(&bytes[claims_start..]);
        if bytes.get(claims_end) != Some(&b'.') {
            continue;
        }
        let signature_end = claims_end + 1 + run(&bytes[claims_end + 1..]);
        let (header, claims, signature) = (
            &text[start..header_end],
            &text[claims_start..claims_end],
            &text[claims_end + 1..signature_end],
        );
        if !(13..=1003).contains(&header.len())
            || !(13..=3003).contains(&claims.len())
            || !(20..=1000).contains(&signature.len())
        {
            continue;
        }
        let (Some(head), Some(body)) = (json_part(header), json_part(claims)) else {
            continue;
        };
        let es256 = head.get("alg").and_then(|v| v.as_str()) == Some("ES256");
        let kid = head
            .get("kid")
            .and_then(|v| v.as_str())
            .is_some_and(|kid| !kid.is_empty());
        let issuer = body.get("iss").and_then(|v| v.as_str()) == Some(ISSUER);
        let Some(exp) = body.get("exp").and_then(serde_json::Value::as_u64) else {
            continue;
        };
        if es256
            && kid
            && issuer
            && exp >= now.saturating_add(MIN_REMAINING_SECS)
            && exp <= now.saturating_add(MAX_LIFETIME_SECS)
        {
            return Some(WebToken {
                token: Secret::new(text[start..signature_end].to_owned()),
                expires_at: exp,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn jwt(header: &str, claims: &str) -> String {
        format!(
            "{}.{}.{}",
            URL_SAFE_NO_PAD.encode(header),
            URL_SAFE_NO_PAD.encode(claims),
            "s".repeat(64)
        )
    }

    #[test]
    fn only_the_web_player_s_scripts_are_read() {
        let html = r#"<link href="/assets/a.css"><script type="module" crossorigin src="/assets/index~1a2B.js"></script>
            <script src='/assets/vendor-3.js'></script><img src="/assets/pic.js"><script src="https://x.test/assets/b.js">
            <script src="/assets/../../evil.js"></script><script src="/assets/index~1a2B.js"></script>"#;
        assert_eq!(
            script_urls(html),
            [
                "https://music.apple.com/assets/index~1a2B.js",
                "https://music.apple.com/assets/vendor-3.js"
            ]
        );
    }

    #[test]
    fn the_token_is_the_web_player_s_es256_one_with_time_left() {
        let good = jwt(
            r#"{"alg":"ES256","kid":"K1","typ":"JWT"}"#,
            &format!(
                r#"{{"iss":"AMPWebPlay","iat":1,"exp":{}}}"#,
                NOW + 30 * 86400
            ),
        );
        let other = jwt(
            r#"{"alg":"ES256","kid":"K2"}"#,
            &format!(r#"{{"iss":"SomethingElse","exp":{}}}"#, NOW + 30 * 86400),
        );
        let old = jwt(
            r#"{"alg":"ES256","kid":"K3"}"#,
            &format!(r#"{{"iss":"AMPWebPlay","exp":{}}}"#, NOW + 60),
        );
        let script = format!(r#"const a="{other}",b="{old}";x.token="{good}";"#);
        let found = find_token(&script, NOW).expect("the web player's token");
        assert_eq!(found.expose(), good);
        assert_eq!(found.expires_at, NOW + 30 * 86400);
        assert!(found.fresh(NOW));
        assert!(
            !format!("{found:?}").contains(&good[..20]),
            "never in Debug"
        );
        assert!(find_token(&format!("{other} {old}"), NOW).is_none());
        let unsigned = jwt(
            r#"{"alg":"none","kid":"K"}"#,
            &format!(r#"{{"iss":"AMPWebPlay","exp":{}}}"#, NOW + 86400 * 3),
        );
        assert!(find_token(&unsigned, NOW).is_none());
    }
}
