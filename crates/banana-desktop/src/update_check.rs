//! Asks GitHub whether a newer Banana has been released. It reads one small answer from one fixed address and takes only
//! a version number from it: nothing is downloaded, installed or run, and no address from the answer is ever used.

use crate::addons::install::Releases;
use banana_addon::{is_later_version, latest_release_url};
use banana_host::UpdateOutcome;
use serde::Deserialize;
use std::io::Read;

const REPO: &str = "banana-music/banana";
/// A release description with its notes and files. More than this is a strange answer.
const MAX_ANSWER_BYTES: u64 = 256 * 1024;
/// The longest a tag may be.
const MAX_TAG_BYTES: usize = 32;

/// Only what Banana reads of GitHub's description of a release.
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// The version a release tag names: `v` and two to four numbers with dots between them, such as `v1.2.0`.
fn tag_version(tag: &str) -> Option<&str> {
    if tag.len() > MAX_TAG_BYTES {
        return None;
    }
    let version = tag.strip_prefix('v')?;
    let parts: Vec<&str> = version.split('.').collect();
    let numbers = parts.iter().all(|part| {
        !part.is_empty() && part.len() <= 9 && part.bytes().all(|byte| byte.is_ascii_digit())
    });
    ((2..=4).contains(&parts.len()) && numbers).then_some(version)
}

/// The page of the release of `version`, built from the fixed repository. None for anything that is not a version.
pub fn release_page(version: &str) -> Option<String> {
    let tag = format!("v{version}");
    tag_version(&tag)?;
    Some(format!("https://github.com/{REPO}/releases/tag/{tag}"))
}

/// Asks once. Every failure, also a rate limit and an answer that does not read, is [`UpdateOutcome::Failed`].
pub fn check(releases: &dyn Releases, current: &str) -> UpdateOutcome {
    let url = latest_release_url(REPO);
    let Ok(reply) = releases.get(&url, "application/vnd.github+json") else {
        return UpdateOutcome::Failed;
    };
    match reply.status {
        200 => {}
        // GitHub's answer for a repository with no full release.
        404 => return UpdateOutcome::NoRelease,
        _ => return UpdateOutcome::Failed,
    }
    let mut body = Vec::new();
    if reply
        .body
        .take(MAX_ANSWER_BYTES + 1)
        .read_to_end(&mut body)
        .is_err()
        || body.len() as u64 > MAX_ANSWER_BYTES
    {
        return UpdateOutcome::Failed;
    }
    let Ok(release) = serde_json::from_slice::<Release>(&body) else {
        return UpdateOutcome::Failed;
    };
    if release.draft || release.prerelease {
        return UpdateOutcome::NoRelease;
    }
    match tag_version(&release.tag_name) {
        Some(newest) if is_later_version(newest, current) => {
            UpdateOutcome::Newer(newest.to_owned())
        }
        Some(_) => UpdateOutcome::Current,
        None => UpdateOutcome::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::install::Reply;
    use std::io;

    struct Answer(u16, Vec<u8>);

    impl Releases for Answer {
        fn get(&self, url: &str, _accept: &str) -> io::Result<Reply> {
            assert_eq!(
                url,
                "https://api.github.com/repos/banana-music/banana/releases/latest"
            );
            Ok(Reply {
                status: self.0,
                location: None,
                body: Box::new(io::Cursor::new(self.1.clone())),
            })
        }
    }

    struct Offline;

    impl Releases for Offline {
        fn get(&self, _url: &str, _accept: &str) -> io::Result<Reply> {
            Err(io::Error::other("offline"))
        }
    }

    fn asked(status: u16, body: &str) -> UpdateOutcome {
        check(&Answer(status, body.as_bytes().to_vec()), "0.1.0")
    }

    #[test]
    fn only_a_later_full_release_counts() {
        let tagged = |tag: &str| asked(200, &format!(r#"{{"tag_name":"{tag}","html_url":"x"}}"#));
        assert_eq!(tagged("v0.2.0"), UpdateOutcome::Newer("0.2.0".into()));
        assert_eq!(tagged("v0.10.0"), UpdateOutcome::Newer("0.10.0".into()));
        for same_or_older in ["v0.1.0", "v0.1", "v0.0.9"] {
            assert_eq!(tagged(same_or_older), UpdateOutcome::Current);
        }
        for flag in ["draft", "prerelease"] {
            let body = format!(r#"{{"tag_name":"v9.0.0","{flag}":true}}"#);
            assert_eq!(asked(200, &body), UpdateOutcome::NoRelease);
        }
    }

    #[test]
    fn anything_else_is_quiet() {
        assert_eq!(asked(404, "{}"), UpdateOutcome::NoRelease);
        for status in [301, 403, 429, 500] {
            assert_eq!(asked(status, "{}"), UpdateOutcome::Failed);
        }
        for body in [
            "",
            "[]",
            r#"{"tag_name":5}"#,
            r#"{"tag_name":"0.2.0"}"#,
            r#"{"tag_name":"v2"}"#,
            r#"{"tag_name":"v0.2.0-beta.1"}"#,
            r#"{"tag_name":"v0.2.0/../../evil"}"#,
        ] {
            assert_eq!(asked(200, body), UpdateOutcome::Failed, "{body}");
        }
        let large = format!(
            r#"{{"tag_name":"v9.0.0","body":"{}"}}"#,
            "a".repeat(MAX_ANSWER_BYTES as usize)
        );
        assert_eq!(asked(200, &large), UpdateOutcome::Failed);
        assert_eq!(check(&Offline, "0.1.0"), UpdateOutcome::Failed);
    }

    #[test]
    fn the_page_is_built_from_the_fixed_repository() {
        assert_eq!(
            release_page("0.2.0").as_deref(),
            Some("https://github.com/banana-music/banana/releases/tag/v0.2.0")
        );
        assert_eq!(release_page("0.2.0?x=1"), None);
        assert_eq!(release_page("../x"), None);
    }
}
